use std::sync::Arc;

use chrono::Local;
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::config::parser::{fetch_or_parse_subscription_input, fetch_subscription_url};
use crate::config::synthesizer::sanitize_domain;
use crate::models::{
    AppSettings, BackgroundScanReport, BootstrapPayload, DiagnosticLogsSnapshot,
    ForceTakeoverStatus, GatewayMode, GatewaySnapshot, HealthCheckReport, IpGeoInfo,
    NetworkEnvironmentReport, OpenPortInfo, PersonalRule, ProxyOverview, RescueReport,
    SubscriptionItem, TerminateGroupResult, WidgetsUninstallResult,
};
use crate::refresh_tray_menu;
use crate::state::AppState;
use crate::windows::{autostart, netmon::LocalNetMonitor, procman, rescue, security};

fn map_err(err: anyhow::Error) -> String {
    err.to_string()
}

#[tauri::command]
pub async fn diagnostic_logs_read(
    state: State<'_, Arc<AppState>>,
) -> Result<DiagnosticLogsSnapshot, String> {
    let dir = state.paths.data_dir.clone();
    tokio::task::spawn_blocking(move || crate::storage::logs::read_recent_summary(&dir, 120, 60))
        .await
        .map_err(|e| format!("读取诊断日志失败：{e}"))
}

#[tauri::command]
pub async fn export_diagnostic_log(window: tauri::WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let dir = state.paths.data_dir.clone();
    tokio::task::spawn_blocking(move || {
        let selected = window.dialog().file().set_parent(&window)
            .set_title("导出诊断日志")
            .set_file_name(format!("WinGate-诊断日志-{}.txt", Local::now().format("%Y%m%d-%H%M%S")))
            .add_filter("文本文件", &["txt"]).blocking_save_file();
        let Some(selected) = selected else { return Ok(None); };
        let dest = selected.into_path().map_err(|e| e.to_string())?;
        crate::storage::logs::export(&dir, &dest).map_err(|e| format!("{e:#}"))?;
        Ok(Some(dest.display().to_string()))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_app_routes(window: tauri::WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<Option<String>, String> {
    use crate::storage::backup::RoutingBackup;
    use tauri_plugin_dialog::DialogExt;
    let backup = RoutingBackup::from_settings(&state.settings.lock().unwrap());
    tokio::task::spawn_blocking(move || {
        let selected = window.dialog().file().set_parent(&window).set_title("备份软件分流")
            .set_file_name(format!("WinGate-软件分流-{}.json", Local::now().format("%Y%m%d-%H%M%S")))
            .add_filter("软件分流备份", &["json"]).blocking_save_file();
        let Some(selected) = selected else { return Ok(None); };
        let path = selected.into_path().map_err(|e| e.to_string())?;
        backup.save(&path).map_err(map_err)?;
        Ok(Some(path.display().to_string()))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn restore_app_routes(app: AppHandle, window: tauri::WebviewWindow, state: State<'_, Arc<AppState>>) -> Result<Option<AppSettings>, String> {
    use crate::storage::backup::RoutingBackup;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    let backup = tokio::task::spawn_blocking(move || -> Result<Option<RoutingBackup>, String> {
        let selected = window.dialog().file().set_parent(&window).set_title("选择软件分流备份")
            .add_filter("软件分流备份", &["json"]).blocking_pick_file();
        let Some(selected) = selected else { return Ok(None); };
        let path = selected.into_path().map_err(|e| e.to_string())?;
        let backup = RoutingBackup::load(&path).map_err(|e| format!("{e:#}"))?;
        let confirmed = window.dialog().message(format!("用 {} 中的软件组线路、软件和目录规则恢复分流设置？运行中的分流会随之更新。", path.display()))
            .title("恢复软件分流").parent(&window).buttons(MessageDialogButtons::OkCancel).blocking_show();
        Ok(confirmed.then_some(backup))
    }).await.map_err(|e| e.to_string())??;
    let Some(backup) = backup else { return Ok(None); };
    let _guard = state.op_lock.lock().await;
    let mut settings = state.settings.lock().unwrap().clone();
    backup.apply(&mut settings);
    update_settings_locked(&app, &state, settings).await.map(Some)
}

#[tauri::command]
pub async fn rule_file_status(state: State<'_, Arc<AppState>>, check_online: bool) -> Result<Vec<crate::storage::rule_files::RuleFile>, String> {
    use crate::storage::rule_files;
    let release = if check_online {
        Some(rule_files::latest_release().await.map_err(|e| format!("GitHub 检查失败：{e:#}"))?)
    } else { None };
    let runtime = state.paths.runtime_dir.clone();
    let bundled = state.paths.resources_dir.clone();
    tokio::task::spawn_blocking(move || rule_files::inspect(&runtime, &bundled, release.as_ref()))
        .await.map_err(|e| e.to_string())?.map_err(map_err)
}

/// 启动/恢复主窗口时一次性拉取全部应用状态（放到阻塞线程池，避免卡住主窗口）
#[tauri::command]
pub async fn app_bootstrap(state: State<'_, Arc<AppState>>) -> Result<BootstrapPayload, String> {
    if *state.enabled.lock().unwrap() {
        let _ = state.sync_live_proxies_from_core().await;
    }
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || st.bootstrap_payload())
        .await
        .map_err(|_| "加载状态失败".to_string())?
        .map_err(map_err)
}

/// 彻底退出软件：保存历史流量记录并结束全部相关进程
#[tauri::command]
pub async fn app_quit_all(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    crate::trigger_clean_exit(app, state.inner().clone());
    Ok(())
}

/// 订阅加速开关
#[tauri::command]
pub async fn gateway_toggle(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<GatewaySnapshot, String> {
    if enabled {
        state.start_gateway().await.map_err(map_err)?;
    } else {
        state.stop_gateway().await.map_err(map_err)?;
    }
    refresh_tray_menu(&app, &state);
    Ok(state.gateway_snapshot())
}

#[tauri::command]
pub async fn direct_toggle(
    app: AppHandle, state: State<'_, Arc<AppState>>, enabled: bool, restore_previous: bool,
) -> Result<BootstrapPayload, String> {
    let result = state.toggle_direct(enabled, restore_previous).await;
    let action = if enabled { "开启一键直连" } else { "关闭一键直连" };
    match &result {
        Ok(()) => state.append_log(&format!("{action}成功")),
        Err(e) => state.append_log(&format!("{action}失败：{e}")),
    }
    refresh_tray_menu(&app, &state);
    result.map_err(|err| format!("{err:#}"))?;
    state.bootstrap_payload().map_err(map_err)
}

/// 切换订阅工作模式（智能分流 / 全部加速 / 暂停直连）
#[tauri::command]
pub async fn gateway_set_mode(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    mode: String,
) -> Result<GatewaySnapshot, String> {
    let parsed = GatewayMode::from_str_lossy(&mode);
    state.set_gateway_mode(parsed).await.map_err(map_err)?;
    refresh_tray_menu(&app, &state);
    Ok(state.gateway_snapshot())
}

/// 导入新订阅或扫码节点
#[tauri::command]
pub async fn subscription_import(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
    url: String,
) -> Result<BootstrapPayload, String> {
    let proxy_port = if *state.enabled.lock().unwrap() {
        Some(state.active_mixed_port())
    } else {
        None
    };

    let (fetched, stored_url) = fetch_or_parse_subscription_input(&url, proxy_port)
        .await
        .map_err(map_err)?;

    let clean_name = if name.trim().is_empty() {
        fetched
            .suggested_name
            .unwrap_or_else(|| "我的订阅线路".to_string())
    } else {
        name.trim().to_string()
    };

    {
        let _guard = state.op_lock.lock().await;
        state
            .rebuild_and_apply_config(Some(&fetched.normalized_yaml))
            .await
            .map_err(map_err)?;
    }

    let id = Uuid::new_v4().to_string();
    let raw_path = state.paths.raw_subscription_path(&id);
    std::fs::write(&raw_path, &fetched.normalized_yaml)
        .map_err(|_| "保存原始订阅文件失败，请检查磁盘空间".to_string())?;

    let is_remote = stored_url.starts_with("http://") || stored_url.starts_with("https://");
    let item = SubscriptionItem {
        id,
        name: clean_name,
        url: stored_url,
        updated_at: Local::now().timestamp(),
        auto_update: is_remote,
        upload_bytes: fetched.user_info.upload,
        download_bytes: fetched.user_info.download,
        total_bytes: fetched.user_info.total,
        expire_timestamp: fetched.user_info.expire,
        node_count: fetched.node_count,
        is_active: true,
        last_error: None,
    };
    state.db.upsert_subscription(&item).map_err(map_err)?;
    refresh_tray_menu(&app, &state);
    state.bootstrap_payload().map_err(map_err)
}

/// 刷新指定订阅
#[tauri::command]
pub async fn subscription_refresh(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<BootstrapPayload, String> {
    let subs = state.db.list_subscriptions().map_err(map_err)?;
    let mut target = subs
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "未找到对应的订阅记录".to_string())?;

    if !target.url.starts_with("http://") && !target.url.starts_with("https://") {
        return Err("这条配置是通过二维码/单节点直接导入的本地线路，无需远程更新".to_string());
    }

    let proxy_port = if *state.enabled.lock().unwrap() {
        Some(state.active_mixed_port())
    } else {
        None
    };

    let fetched = match fetch_subscription_url(&target.url, proxy_port).await {
        Ok(f) => f,
        Err(err) => {
            let msg = format!("更新失败，已保留原可用线路：{}", err);
            let _ = state.db.set_subscription_error(&target.id, Some(&msg));
            return Err(msg);
        }
    };

    if target.is_active {
        let _guard = state.op_lock.lock().await;
        if let Err(err) = state
            .rebuild_and_apply_config(Some(&fetched.normalized_yaml))
            .await
        {
            let msg = err.to_string();
            let _ = state.db.set_subscription_error(&target.id, Some(&msg));
            return Err(msg);
        }
    }

    let raw_path = state.paths.raw_subscription_path(&target.id);
    std::fs::write(&raw_path, &fetched.normalized_yaml)
        .map_err(|_| "更新本地订阅文件失败，已保留旧配置".to_string())?;

    target.updated_at = Local::now().timestamp();
    target.upload_bytes = fetched.user_info.upload;
    target.download_bytes = fetched.user_info.download;
    target.total_bytes = fetched.user_info.total;
    target.expire_timestamp = fetched.user_info.expire;
    target.node_count = fetched.node_count;
    target.last_error = None;
    state.db.upsert_subscription(&target).map_err(map_err)?;

    state.bootstrap_payload().map_err(map_err)
}

/// 切换当前使用的订阅
#[tauri::command]
pub async fn subscription_select(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<BootstrapPayload, String> {
    let target = state.db.list_subscriptions().map_err(map_err)?
        .into_iter().find(|sub| sub.id == id)
        .ok_or_else(|| "未找到对应的订阅记录".to_string())?;
    let raw_path = state.paths.raw_subscription_path(&target.id);
    if !raw_path.exists() {
        return Err("该订阅的本地文件已缺失，请点击刷新重新获取".to_string());
    }
    let raw_yaml =
        std::fs::read_to_string(&raw_path).map_err(|_| "读取订阅文件失败".to_string())?;

    {
        let _guard = state.op_lock.lock().await;
        state
            .rebuild_and_apply_config(Some(&raw_yaml))
            .await
            .map_err(map_err)?;
    }
    state.db.set_active_subscription(&id).map_err(map_err)?;
    state.bootstrap_payload().map_err(map_err)
}

/// 删除订阅记录与对应只读文件
#[tauri::command]
pub async fn subscription_delete(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<BootstrapPayload, String> {
    let subs = state.db.list_subscriptions().map_err(map_err)?;
    let target = subs.into_iter().find(|sub| sub.id == id)
        .ok_or_else(|| "未找到对应的订阅记录".to_string())?;

    state.db.delete_subscription(&target.id).map_err(map_err)?;
    let _ = std::fs::remove_file(state.paths.raw_subscription_path(&target.id));

    if target.is_active {
        let remaining = state.db.list_subscriptions().map_err(map_err)?;
        if let Some(next) = remaining.first() {
            state
                .db
                .set_active_subscription(&next.id)
                .map_err(map_err)?;
            let _guard = state.op_lock.lock().await;
            let _ = state.rebuild_and_apply_config(None).await;
        } else {
            state.clear_subscription_gateway().await.map_err(map_err)?;
        }
    }
    state.bootstrap_payload().map_err(map_err)
}

#[tauri::command]
pub async fn subscription_set_auto_update(
    state: State<'_, Arc<AppState>>,
    id: String,
    auto_update: bool,
) -> Result<Vec<SubscriptionItem>, String> {
    state
        .db
        .set_subscription_auto_update(&id, auto_update)
        .map_err(map_err)?;
    state.db.list_subscriptions().map_err(map_err)
}

#[tauri::command]
pub async fn proxy_test_all(state: State<'_, Arc<AppState>>) -> Result<ProxyOverview, String> {
    if !*state.enabled.lock().unwrap() {
        return Err("请先开启订阅加速后再测速".to_string());
    }
    let node_names: Vec<String> = state
        .proxies
        .lock()
        .unwrap()
        .nodes
        .iter()
        .map(|n| n.name.clone())
        .collect();

    if node_names.is_empty() {
        return Err("当前订阅下暂无可测速的线路".to_string());
    }

    let api = state.api_client();
    let results = api.test_all_delays(node_names).await;

    {
        let mut overview = state.proxies.lock().unwrap();
        for node in &mut overview.nodes {
            if let Some(delay_opt) = results.get(&node.name) {
                node.tested = true;
                node.latency_ms = *delay_opt;
                node.alive = delay_opt.is_some();
            }
        }
        overview.selected_latency_ms = overview
            .nodes
            .iter()
            .find(|n| n.name == overview.selected_node)
            .and_then(|n| n.latency_ms);
    }

    Ok(state.proxies.lock().unwrap().clone())
}

#[tauri::command]
pub async fn proxy_test_one(
    state: State<'_, Arc<AppState>>,
    node: String,
) -> Result<ProxyOverview, String> {
    if !*state.enabled.lock().unwrap() {
        return Err("请先开启订阅加速后再测速".to_string());
    }
    let api = state.api_client();
    let delay = api.test_node_delay(&node, 3500).await;
    {
        let mut overview = state.proxies.lock().unwrap();
        if let Some(item) = overview.nodes.iter_mut().find(|n| n.name == node) {
            item.tested = true;
            item.latency_ms = delay;
            item.alive = delay.is_some();
        }
        if overview.selected_node == node {
            overview.selected_latency_ms = delay;
        }
    }
    Ok(state.proxies.lock().unwrap().clone())
}

#[tauri::command]
pub async fn proxy_select(
    state: State<'_, Arc<AppState>>,
    group: String,
    node: String,
) -> Result<ProxyOverview, String> {
    let target_group = if group.trim().is_empty() {
        state.proxies.lock().unwrap().primary_group.clone()
    } else {
        group
    };

    let sub_live = *state.enabled.lock().unwrap() && {
        let ft = state.force_takeover.lock().unwrap();
        !ft.enabled || ft.target_kind == "wingate_sub"
    };
    if sub_live {
        let api = state.api_client();
        api.select_proxy(&target_group, &node)
            .await
            .map_err(map_err)?;
        let _ = state.sync_live_proxies_from_core().await;
    } else {
        let mut overview = state.proxies.lock().unwrap();
        if target_group == overview.primary_group {
            overview.selected_node = node.clone();
        }
        for s in &mut overview.scenes {
            if s.group_name == target_group {
                s.selected = node.clone();
            }
        }
    }
    Ok(state.proxies.lock().unwrap().clone())
}

#[tauri::command]
pub async fn proxy_auto_fastest(state: State<'_, Arc<AppState>>) -> Result<ProxyOverview, String> {
    if !*state.enabled.lock().unwrap() {
        state.start_gateway().await.map_err(map_err)?;
    }

    let overview = proxy_test_all(state.clone()).await?;
    let fastest = overview
        .nodes
        .iter()
        .filter_map(|n| n.latency_ms.map(|ms| (n.name.clone(), ms)))
        .min_by_key(|(_, ms)| *ms);

    let Some((best_name, best_ms)) = fastest else {
        return Err("当前所有线路均测速超时，请更新订阅后重试".to_string());
    };

    let primary = overview.primary_group.clone();
    let api = state.api_client();
    api.select_proxy(&primary, &best_name)
        .await
        .map_err(map_err)?;

    {
        let mut guard = state.proxies.lock().unwrap();
        guard.selected_node = best_name.clone();
        guard.selected_latency_ms = Some(best_ms);
        for s in &mut guard.scenes {
            if s.group_name == primary {
                s.selected = best_name.clone();
            }
        }
    }

    Ok(state.proxies.lock().unwrap().clone())
}

#[tauri::command]
pub async fn rule_quick_fix(
    state: State<'_, Arc<AppState>>,
    domain: String,
    action: String,
) -> Result<Vec<PersonalRule>, String> {
    let clean = sanitize_domain(&domain);
    if clean.is_empty() || !clean.contains('.') {
        return Err("请输入有效的网站域名，例如 example.com".to_string());
    }

    match action.as_str() {
        "remove" => {
            state
                .db
                .delete_personal_rule_by_domain(&clean)
                .map_err(map_err)?;
        }
        "direct" | "proxy" => {
            let rule = PersonalRule {
                id: Uuid::new_v4().to_string(),
                domain: clean,
                action,
                created_at: Local::now().timestamp(),
            };
            state.db.upsert_personal_rule(&rule).map_err(map_err)?;
        }
        _ => return Err("不支持的操作类型".to_string()),
    }

    if state
        .read_active_raw_subscription()
        .map_err(map_err)?
        .is_some()
    {
        let _guard = state.op_lock.lock().await;
        state
            .rebuild_and_apply_config(None)
            .await
            .map_err(map_err)?;
    }

    state.db.list_personal_rules().map_err(map_err)
}

#[tauri::command]
pub async fn network_rescue_all(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<RescueReport, String> {
    let report = state.run_network_rescue().await;
    refresh_tray_menu(&app, &state);
    Ok(report)
}

#[tauri::command]
pub async fn network_health_check(
    state: State<'_, Arc<AppState>>,
) -> Result<HealthCheckReport, String> {
    let running = *state.enabled.lock().unwrap();
    let port = state.active_mixed_port();
    Ok(rescue::run_connectivity_health_check(running, port).await)
}

#[tauri::command]
pub async fn network_env_inspect(
    ip_only: Option<bool>,
    state: State<'_, Arc<AppState>>,
) -> Result<NetworkEnvironmentReport, String> {
    let running = *state.enabled.lock().unwrap();
    let mixed_port = state.active_mixed_port();
    let mut ports = state.telemetry.lock().unwrap().open_ports.clone();
    if ports.is_empty() {
        ports = tokio::task::spawn_blocking(LocalNetMonitor::scan_listen_ports_fast)
            .await
            .unwrap_or_default();
    }
    let started = std::time::Instant::now();
    let probe_gateway = running && !state.group_routing_active() && state.app_proxy_entry().is_none_or(|(entry, _)| {
        crate::windows::sysproxy::read_system_proxy().ok().is_some_and(|proxy|
            proxy.enabled && crate::windows::sysproxy::local_proxy_port(&proxy.server) == Some(entry))
    });
    let report = security::inspect_network_environment(probe_gateway, mixed_port, &ports, ip_only.unwrap_or(false)).await;
    if !ip_only.unwrap_or(false) { state.append_log(&format!(
        "网络检测完成: 耗时 {}ms 实际出口={} 国内出口={}",
        started.elapsed().as_millis(),
        report.effective_ip.ip,
        report.domestic_ip.ip
    )); }

    let ext_label = if report.effective_ip.reachable {
        let loc = if !report.effective_ip.city.is_empty() {
            format!(
                "{} {} {}",
                report.effective_ip.flag, report.effective_ip.country, report.effective_ip.city
            )
        } else {
            format!("{} {}", report.effective_ip.flag, report.effective_ip.country)
        };
        loc.trim().to_string()
    } else {
        String::new()
    };
    let dom_label = if report.domestic_ip.reachable {
        let loc = if !report.domestic_ip.city.is_empty() {
            format!("{} {}", report.domestic_ip.flag, report.domestic_ip.city)
        } else {
            format!("{} {}", report.domestic_ip.flag, report.domestic_ip.country)
        };
        loc.trim().to_string()
    } else {
        String::new()
    };
    *state.cached_exit_labels.lock().unwrap() = (ext_label, dom_label);

    Ok(report)
}

#[tauri::command]
pub async fn ip_geo_lookup(
    state: State<'_, Arc<AppState>>,
    ips: Vec<String>,
) -> Result<Vec<IpGeoInfo>, String> {
    let running = *state.enabled.lock().unwrap();
    let mixed_port = state.active_mixed_port();
    // 直接复用内存中已加载的离线归属库，不再每次从磁盘重读 7MB 文件
    Ok(security::lookup_ips_geo(ips, running, mixed_port, state.offline_geo.clone()).await)
}

/// 前端兜底拉取最新实时监控快照（事件推送丢失时保证界面仍持续刷新）
#[tauri::command]
pub fn telemetry_snapshot(state: State<'_, Arc<AppState>>) -> crate::models::TelemetrySnapshot {
    state.telemetry.lock().unwrap().clone()
}

#[tauri::command]
pub async fn force_takeover_status(
    state: State<'_, Arc<AppState>>,
) -> Result<ForceTakeoverStatus, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || st.force_takeover_snapshot())
        .await
        .map_err(|_| "获取状态失败".to_string())
}

#[tauri::command]
pub fn open_edge_ip_check() -> Result<(), String> {
    // Explorer opens a tab using the signed-in desktop user's normal Edge session.
    let windows = std::env::var_os("SystemRoot").ok_or("无法定位 Windows")?;
    std::process::Command::new(std::path::PathBuf::from(windows).join("explorer.exe"))
        .arg("microsoft-edge:https://ippure.com/")
        .spawn().map_err(|e| format!("无法打开 Edge：{e}"))?;
    Ok(())
}

#[tauri::command]
pub async fn apply_app_routes(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<BootstrapPayload, String> {
    state.apply_app_routes().await.inspect_err(|e| state.append_log(&format!("应用软件直连名单失败：{e}"))).map_err(map_err)?;
    state.append_log("已应用软件直连名单");
    refresh_tray_menu(&app, &state);
    state.bootstrap_payload().map_err(map_err)
}

#[tauri::command]
pub async fn set_home_tun(app: AppHandle, state: State<'_, Arc<AppState>>, enabled: bool) -> Result<BootstrapPayload, String> {
    if let Err(err) = state.set_home_tun(enabled).await {
        state.append_log(&format!("[ERROR] 切换独立 TUN 模式失败：{err}"));
        return Err(map_err(err));
    }
    state.append_log(if enabled { "已开启独立 TUN 模式（WinGate 订阅接管）" } else { "已关闭独立 TUN 模式" });
    refresh_tray_menu(&app, &state);
    state.bootstrap_payload().map_err(map_err)
}

#[tauri::command]
pub async fn force_takeover_toggle(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
    target_kind: Option<String>,
    target_port: Option<u16>,
    target_protocol: Option<String>,
) -> Result<BootstrapPayload, String> {
    let res = state
        .toggle_force_takeover(enabled, target_kind, target_port, target_protocol)
        .await;
    if let Err(ref err) = res {
        state.append_log(&format!("[ERROR] 切换代理接管失败：{err}"));
    } else {
        state.append_log(if enabled {
            "已开启代理接管"
        } else {
            "已关闭代理接管"
        });
    }
    res.map_err(map_err)?;
    refresh_tray_menu(&app, &state);
    state.bootstrap_payload().map_err(map_err)
}

#[tauri::command]
pub async fn apply_proxy_routes(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    target_port: Option<u16>,
) -> Result<BootstrapPayload, String> {
    let res = state.apply_proxy_routes(target_port).await;
    if let Err(ref err) = res {
        state.append_log(&format!("[ERROR] 开启强制代理分流失败：{err}"));
    } else {
        state.append_log("已开启指定软件强制走代理分流");
    }
    res.map_err(map_err)?;
    refresh_tray_menu(&app, &state);
    state.bootstrap_payload().map_err(map_err)
}

#[tauri::command]
pub async fn pick_route_executable(window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    tokio::task::spawn_blocking(move || {
        let choice = window.dialog().file().set_parent(&window).set_title("选择要分流的软件")
            .add_filter("Windows 程序", &["exe"]).blocking_pick_file();
        let Some(choice) = choice else { return Ok(None); };
        let path = choice.into_path().map_err(|e| e.to_string())?;
        let name = path.file_name().and_then(|v| v.to_str()).ok_or("无法读取程序文件名")?;
        Ok(Some(name.to_string()))
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn ports_list(state: State<'_, Arc<AppState>>) -> Result<Vec<OpenPortInfo>, String> {
    let ports = tokio::task::spawn_blocking(LocalNetMonitor::scan_open_ports_once)
        .await
        .unwrap_or_default();
    state.telemetry.lock().unwrap().open_ports = ports.clone();
    Ok(ports)
}

#[tauri::command]
pub async fn crash_banner_dismiss(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.clear_sentinel();
    Ok(())
}

#[tauri::command]
pub async fn settings_update(app: AppHandle, state: State<'_, Arc<AppState>>, settings: AppSettings) -> Result<AppSettings, String> {
    let _guard = state.op_lock.lock().await;
    update_settings_locked(&app, &state, settings).await.inspect_err(|err| {
        state.append_log(&format!("[ERROR] 更新设置失败：{err}"));
    })
}

async fn update_settings_locked(app: &AppHandle, state: &Arc<AppState>, mut settings: AppSettings) -> Result<AppSettings, String> {
    let prev = state.settings.lock().unwrap().clone();

    let mut cleaned_custom = Vec::new();
    let mut seen_custom = std::collections::HashSet::new();
    for raw in &settings.custom_direct_processes {
        let clean = crate::config::synthesizer::sanitize_process_name(raw);
        if clean.is_empty() { return Err("请输入有效的 .exe 文件名，或从电脑中选择程序".into()); }
        if seen_custom.insert(clean.to_lowercase()) {
            cleaned_custom.push(clean);
        }
    }
    settings.custom_direct_processes = cleaned_custom;

    let mut cleaned_paths = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    for raw in &settings.custom_direct_path_rules {
        let clean = crate::config::synthesizer::sanitize_path_rule(raw);
        if !clean.is_empty() && seen_paths.insert(clean.to_lowercase()) {
            cleaned_paths.push(clean);
        }
    }
    settings.custom_direct_path_rules = cleaned_paths;

    if settings.auto_start != prev.auto_start {
        let target_auto = settings.auto_start;
        tokio::task::spawn_blocking(move || autostart::set_auto_start(target_auto))
            .await
            .map_err(|_| "设置开机自启动失败".to_string())?
            .map_err(map_err)?;
    }

    let need_reload = settings.family_routes != prev.family_routes
        || settings.mixed_port != prev.mixed_port
        || settings.direct_app_whitelist_enabled != prev.direct_app_whitelist_enabled
        || settings.bypass_wechat != prev.bypass_wechat
        || settings.bypass_edge != prev.bypass_edge
        || settings.bypass_qq != prev.bypass_qq
        || settings.bypass_workbuddy != prev.bypass_workbuddy
        || settings.custom_direct_processes != prev.custom_direct_processes
        || settings.custom_direct_path_rules != prev.custom_direct_path_rules;

    let was_enabled = *state.enabled.lock().unwrap();
    if let Err(err) = state.save_policy_settings(&settings, need_reload).await {
        if settings.auto_start != prev.auto_start {
            autostart::set_auto_start(prev.auto_start).map_err(map_err)?;
        }
        return Err(err.to_string());
    }
    if was_enabled != *state.enabled.lock().unwrap() {
        use tauri::Emitter;
        refresh_tray_menu(app, state);
        let _ = app.emit("wingate://state-changed", state.gateway_snapshot());
    }
    Ok(settings)
}

/// 实时扫描本机全部后台软件、延伸服务（如 WPS/办公助手/小组件）与内存占用
#[tauri::command]
pub async fn background_processes_scan(
    state: State<'_, Arc<AppState>>,
) -> Result<BackgroundScanReport, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let (apps, paths) = st.current_direct_apps_and_paths();
        let tel = st.telemetry.lock().unwrap().clone();
        procman::scan_background_processes(&apps, &paths, &tel)
    })
    .await
    .map_err(|_| "扫描后台进程失败".to_string())
}

/// 一键安全退出指定进程组并执行两轮动态复检（严禁误杀系统核心、WinGate 及代理核心）
#[tauri::command]
pub async fn background_processes_terminate(
    state: State<'_, Arc<AppState>>,
    identities: Vec<(u32, String)>,
    exe_names: Vec<String>,
) -> Result<TerminateGroupResult, String> {
    let st = state.inner().clone();
    let result = tokio::task::spawn_blocking(move || {
        let (apps, paths) = st.current_direct_apps_and_paths();
        let tel = st.telemetry.lock().unwrap().clone();
        let res = procman::terminate_processes_and_verify(identities, exe_names, &apps, &paths, &tel);
        st.append_log(&format!("后台管理退出复检：{}", res.summary));
        res
    })
    .await
    .map_err(|_| "退出进程执行失败".to_string())?;
    Ok(result)
}

/// 整组一键切换是否走本地宽带网络（自动覆盖主程序、子进程与衍生目录并实时重载）
#[tauri::command]
pub async fn background_group_set_direct(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    exe_names: Vec<String>,
    path_rules: Vec<String>,
    enabled: bool,
) -> Result<BootstrapPayload, String> {
    use tauri::Emitter;
    state
        .set_background_group_direct(exe_names, path_rules, enabled)
        .await
        .map_err(map_err)?;
    refresh_tray_menu(&app, &state);
    let _ = app.emit("wingate://state-changed", state.gateway_snapshot());
    state.bootstrap_payload().map_err(map_err)
}

/// 一键彻底卸载微软小组件（Windows Web Experience Pack 等）并返回更新后的扫描报告
#[tauri::command]
pub async fn background_widgets_uninstall(
    state: State<'_, Arc<AppState>>,
) -> Result<WidgetsUninstallResult, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let (apps, paths) = st.current_direct_apps_and_paths();
        let tel = st.telemetry.lock().unwrap().clone();
        let res = procman::uninstall_windows_widgets(&apps, &paths, &tel);
        st.append_log(&format!("卸载微软小组件：{}", res.summary));
        res
    })
    .await
    .map_err(|_| "卸载微软小组件执行失败".to_string())
}
