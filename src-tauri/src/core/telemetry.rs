use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use chrono::Local;
use futures_util::StreamExt;
use serde::Deserialize;
use tauri::{AppHandle, Emitter};
use tokio_tungstenite::connect_async;

use crate::models::{AppRouteCounts, CoreStatus, RecentDomainHit, SpeedSample};
use crate::state::AppState;
use crate::windows::netmon::{ChannelContext, LocalNetMonitor};
use crate::windows::sysproxy;

#[derive(Debug, Deserialize)]
struct TrafficTick {
    #[serde(default)]
    up: u64,
    #[serde(default)]
    down: u64,
}

/// 加速核心（mihomo）实时统计，由异步任务写入、采样线程读取
#[derive(Debug, Clone, Default)]
struct CoreStats {
    up_bps: u64,
    down_bps: u64,
    proxy_bps: u64,
    direct_bps: u64,
    connections: usize,
    domain_hits: Vec<RecentDomainHit>,
    app_routes: BTreeMap<String, AppRouteCounts>,
    routes_checked: i64,
    updated_at: i64,
}

fn record_app_route(routes: &mut BTreeMap<String, AppRouteCounts>, c: &crate::core::mihomo::RawConnectionItem) {
    let process_rule = c.rule.eq_ignore_ascii_case("ProcessName");
    let name = [&c.metadata.process, &c.metadata.process_path].into_iter()
        .find(|v| !v.is_empty()).map(String::as_str)
        .or_else(|| process_rule.then_some(c.rule_payload.as_str())).unwrap_or("");
    let exe = name.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase();
    if !exe.ends_with(".exe") || c.chains.is_empty() { return; }
    let counts = routes.entry(exe).or_default();
    if c.chains.iter().any(|v| v == "本地宽带") { counts.broadband += 1; }
    else if c.chains.iter().any(|v| v.eq_ignore_ascii_case("DIRECT")) { counts.direct += 1; }
    else if !c.chains.iter().any(|v| v.to_ascii_uppercase().starts_with("REJECT")) { counts.proxy += 1; }
}

/// 将常见域名映射为普通人一眼看懂的中文/常见服务名称
pub fn friendly_service_name(domain: &str) -> String {
    let d = domain.to_lowercase();
    let table: &[(&str, &str)] = &[
        ("weixin.qq.com", "微信"),
        ("wx.qq.com", "微信"),
        ("wechat.com", "微信"),
        ("youtube.com", "YouTube"),
        ("googlevideo.com", "YouTube 视频"),
        ("ytimg.com", "YouTube"),
        ("google.com", "Google"),
        ("gstatic.com", "Google 服务"),
        ("netflix.com", "Netflix"),
        ("nflxvideo.net", "Netflix 视频"),
        ("disneyplus.com", "Disney+"),
        ("openai.com", "ChatGPT / OpenAI"),
        ("chatgpt.com", "ChatGPT"),
        ("claude.ai", "Claude"),
        ("anthropic.com", "Claude"),
        ("github.com", "GitHub"),
        ("githubusercontent.com", "GitHub"),
        ("bilibili.com", "哔哩哔哩"),
        ("bilivideo.com", "哔哩哔哩"),
        ("douyin.com", "抖音"),
        ("weibo.com", "微博"),
        ("baidu.com", "百度"),
        ("qq.com", "腾讯 / QQ"),
        ("taobao.com", "淘宝"),
        ("jd.com", "京东"),
        ("zhihu.com", "知乎"),
        ("xiaohongshu.com", "小红书"),
        ("steampowered.com", "Steam"),
        ("steamcontent.com", "Steam 游戏下载"),
        ("nintendo.net", "Nintendo Switch"),
        ("playstation.net", "PlayStation"),
        ("xboxlive.com", "Xbox"),
        ("apple.com", "Apple 服务"),
        ("icloud.com", "iCloud"),
        ("microsoft.com", "Microsoft"),
        ("twitter.com", "X (Twitter)"),
        ("x.com", "X (Twitter)"),
        ("instagram.com", "Instagram"),
        ("telegram.org", "Telegram"),
        ("discord.com", "Discord"),
        ("spotify.com", "Spotify"),
        ("twitch.tv", "Twitch"),
    ];

    for &(suffix, label) in table {
        if d == suffix || d.ends_with(&format!(".{}", suffix)) {
            return label.to_string();
        }
    }
    let parts: Vec<&str> = d.split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        domain.to_string()
    }
}

/// 启动后台遥测：
/// - 本机流量采样运行在独立系统线程（不依赖异步运行时，绝不会被其他任务饿死）
/// - 启动 100ms 出第一帧，约 1.6 秒出真实网速；窗口可见每 2 秒刷新，收进托盘每 3 秒轻量记录
/// - 每约 10 秒或满 256KB 写入 SQLite，随时退出都不丢历史
pub fn spawn_telemetry_worker(app: AppHandle, state: Arc<AppState>) {
    let core_stats = Arc::new(StdMutex::new(CoreStats::default()));

    spawn_core_ws_task(state.clone(), core_stats.clone());
    spawn_core_guard_task(state.clone(), core_stats.clone());
    spawn_dns_cache_task(state.clone());

    let thread_state = state.clone();
    let thread_app = app.clone();
    let thread_stats = core_stats.clone();
    let spawn_result = std::thread::Builder::new()
        .name("wingate-telemetry".into())
        .spawn(move || run_sampling_loop(thread_app, thread_state, thread_stats));
    if let Err(err) = spawn_result {
        state.append_log(&format!("启动流量采样线程失败: {}", err));
    }

    spawn_subscription_updater(state);
}

/// 通道 1：WebSocket 订阅 mihomo /traffic（仅在加速/接管开启时连接）
fn spawn_core_ws_task(state: Arc<AppState>, stats: Arc<StdMutex<CoreStats>>) {
    tauri::async_runtime::spawn(async move {
        loop {
            if state.is_explicit_exit() {
                break;
            }
            let (is_running, ws_url) = {
                let enabled = *state.enabled.lock().unwrap();
                let url = state.mihomo.lock().unwrap().ws_traffic_url();
                (enabled, url)
            };
            if !is_running {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                continue;
            }
            match connect_async(&ws_url).await {
                Ok((mut ws_stream, _)) => {
                    while let Some(msg) = ws_stream.next().await {
                        if !*state.enabled.lock().unwrap() {
                            break;
                        }
                        if let Ok(tokio_tungstenite::tungstenite::Message::Text(text)) = msg {
                            if let Ok(tick) = serde_json::from_str::<TrafficTick>(&text) {
                                let mut g = stats.lock().unwrap();
                                g.up_bps = tick.up;
                                g.down_bps = tick.down;
                                g.updated_at = Local::now().timestamp();
                            }
                        }
                    }
                }
                Err(_) => {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    });
}

/// 通道 1.2：加速核心健康守护 + 连接分流统计（未开启加速时完全休眠）
fn spawn_core_guard_task(state: Arc<AppState>, stats: Arc<StdMutex<CoreStats>>) {
    tauri::async_runtime::spawn(async move {
        let mut prev_conn_bytes: HashMap<String, (u64, u64)> = HashMap::new();
        let mut consecutive_crashes: u8 = 0;
        let mut next_entry_check = Instant::now();
        loop {
            if state.is_explicit_exit() {
                break;
            }
            let enabled = *state.enabled.lock().unwrap();
            if !enabled {
                prev_conn_bytes.clear();
                consecutive_crashes = 0;
                {
                    let mut g = stats.lock().unwrap();
                    *g = CoreStats::default();
                }
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            }

            let alive = state.mihomo.lock().unwrap().is_alive();
            if !alive {
                consecutive_crashes = consecutive_crashes.saturating_add(1);
                if consecutive_crashes <= 3 {
                    if let Err(e) = state.try_restart_core_locked().await {
                        state.append_log(&format!("加速核心重启失败: {}", e));
                    }
                } else {
                    *state.status.lock().unwrap() = CoreStatus::Error;
                    *state.last_error.lock().unwrap() =
                        Some("核心服务异常中断，请前往「设置」点击一键恢复网络".into());
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            consecutive_crashes = 0;
            if Instant::now() >= next_entry_check {
                let delay = match state.repair_app_entry_if_replaced() {
                    Ok(()) => 10,
                    Err(err) => {
                        state.append_log(&format!("恢复直连名单入口失败：{err}"));
                        60
                    }
                };
                next_entry_check = Instant::now() + Duration::from_secs(delay);
            }

            let window_open = state.window_visible.load(Ordering::Relaxed);
            if window_open {
                let now = Local::now().timestamp();
                let api = state.api_client();
                let fetched = tokio::time::timeout(Duration::from_millis(1500), api.get_connections())
                    .await
                    .ok()
                    .and_then(|r| r.ok());
                if let Some(conn_resp) = fetched {
                    let conns = conn_resp.connections.unwrap_or_default();
                    let conn_count = conns.len();
                    let mut current_map: HashMap<String, (u64, u64)> =
                        HashMap::with_capacity(conns.len());
                    let mut raw_proxy_delta: u64 = 0;
                    let mut raw_direct_delta: u64 = 0;
                    let mut hits: Vec<RecentDomainHit> = Vec::new();

                    let mut app_routes = BTreeMap::new();
                    for c in conns {
                        record_app_route(&mut app_routes, &c);
                        let prev = prev_conn_bytes.get(&c.id).copied().unwrap_or((0, 0));
                        let delta = c.upload.saturating_sub(prev.0) + c.download.saturating_sub(prev.1);
                        current_map.insert(c.id.clone(), (c.upload, c.download));

                        let is_direct = c.chains.iter().any(|ch| {
                            ch == "本地宽带" || ch.eq_ignore_ascii_case("DIRECT") || ch.eq_ignore_ascii_case("REJECT")
                        });
                        if is_direct {
                            raw_direct_delta = raw_direct_delta.saturating_add(delta);
                        } else {
                            raw_proxy_delta = raw_proxy_delta.saturating_add(delta);
                        }

                        let host = c.metadata.host.trim();
                        if !host.is_empty() && !host.starts_with("127.") {
                            if let Ok(dest_ip) =
                                c.metadata.destination_ip.trim().parse::<std::net::Ipv4Addr>()
                            {
                                state.dns_cache.insert(dest_ip, host.to_lowercase());
                            }
                            let node_name = if is_direct {
                                "本地直连".to_string()
                            } else {
                                c.chains
                                    .first()
                                    .cloned()
                                    .unwrap_or_else(|| "代理线路".to_string())
                            };
                            hits.push(RecentDomainHit {
                                domain: host.to_lowercase(),
                                friendly_name: friendly_service_name(host),
                                route_kind: if is_direct { "direct".into() } else { "proxy".into() },
                                node_name,
                                last_seen: now,
                                slow_or_failed: c.download == 0 && c.upload > 0,
                            });
                        }
                    }
                    prev_conn_bytes = current_map;

                    let mut g = stats.lock().unwrap();
                    let total = g.down_bps.saturating_add(g.up_bps);
                    let raw_sum = raw_proxy_delta.saturating_add(raw_direct_delta);
                    if total > 0 && raw_sum > 0 {
                        g.proxy_bps =
                            ((total as u128 * raw_proxy_delta as u128) / raw_sum as u128) as u64;
                        g.direct_bps = total.saturating_sub(g.proxy_bps);
                    } else {
                        g.proxy_bps = total;
                        g.direct_bps = 0;
                    }
                    g.connections = conn_count;
                    g.domain_hits = hits;
                    g.app_routes = app_routes;
                    g.routes_checked = now;
                }
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

/// 通道 1.5：仅在主窗口可见时每 30 秒刷新一次 Windows DNS 缓存表（托盘时不起子进程）
fn spawn_dns_cache_task(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        loop {
            if state.is_explicit_exit() {
                break;
            }
            let window_open = state.window_visible.load(Ordering::Relaxed);
            let monitor_on = *state.enabled.lock().unwrap()
                || state.settings.lock().unwrap().monitor_local_when_paused;
            if window_open && monitor_on {
                let cache = state.dns_cache.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    cache.refresh_from_windows_cache();
                })
                .await;
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
}

/// 通道 2：本机流量采样主循环（独立系统线程）
fn run_sampling_loop(app: AppHandle, state: Arc<AppState>, core_stats: Arc<StdMutex<CoreStats>>) {
    let mut monitor = LocalNetMonitor::new();
    let mut tick_counter: u64 = 0;
    let mut cached_ext_proxy_port: Option<u16> = None;
    let mut entry_lost = false;
    let mut cached_ext_tun: Option<String> = None;
    let mut was_visible = state.window_visible.load(Ordering::Relaxed);

    std::thread::sleep(Duration::from_millis(100));

    loop {
        if state.is_explicit_exit() {
            break;
        }
        tick_counter = tick_counter.wrapping_add(1);
        let tick_started = Instant::now();
        let now = Local::now().timestamp();
        let window_open = state.window_visible.load(Ordering::Relaxed);

        let enabled = *state.enabled.lock().unwrap();
        let monitor_local = state.settings.lock().unwrap().monitor_local_when_paused;
        let mixed_port = state.active_mixed_port();
        let active_node_name = state.proxies.lock().unwrap().selected_node.clone();

        // 窗口刚重新打开时立即刷新一次外部代理检测
        let just_opened = window_open && !was_visible;
        was_visible = window_open;

        // 每 5 轮（约 10 秒）检测一次系统代理与外部接管网卡
        if window_open {
            let app_entry = state.app_proxy_entry();
            let system = sysproxy::read_system_proxy().ok();
            let system_port = system.filter(|p| p.enabled).and_then(|p| sysproxy::local_proxy_port(&p.server));
            entry_lost = app_entry.is_some_and(|(entry, _)| system_port != Some(entry));
            cached_ext_proxy_port = system_port.filter(|p| !enabled || *p != mixed_port)
                .or_else(|| app_entry.map(|(_, upstream)| upstream));
            if tick_counter == 1 || tick_counter % 5 == 0 || just_opened {
                cached_ext_tun = LocalNetMonitor::detect_conflict_tun_adapter();
            }
        }

        let core = if enabled {
            let g = core_stats.lock().unwrap().clone();
            if now - g.updated_at <= 4 {
                g
            } else {
                CoreStats {
                    proxy_bps: g.proxy_bps,
                    direct_bps: g.direct_bps,
                    connections: g.connections,
                    domain_hits: g.domain_hits,
                    app_routes: g.app_routes,
                    routes_checked: g.routes_checked,
                    ..Default::default()
                }
            }
        } else {
            CoreStats::default()
        };

        // 1. 本机流量采集（窗口可见全量 / 托盘仅读网卡计数器）
        let local_sample = if enabled || monitor_local {
            if window_open {
                let (ext_loc, dom_loc) = state.cached_exit_labels.lock().unwrap().clone();
                let ctx = ChannelContext {
                    wingate_enabled: enabled,
                    wingate_port: mixed_port,
                    wingate_node_name: active_node_name,
                    external_proxy_port: cached_ext_proxy_port,
                    external_tun_adapter: cached_ext_tun.clone(),
                    external_exit_location: ext_loc,
                    domestic_exit_location: dom_loc,
                    active_adapter_name: String::new(),
                };
                let sample = {
                    let geo = match state.offline_geo.read() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    monitor.sample(&ctx, &geo, &state.dns_cache)
                };
                Some(sample)
            } else {
                Some(monitor.sample_adapters_only())
            }
        } else {
            None
        };

        // 2. 汇总实时速率与本周期新增字节
        let proxy_bps = core.proxy_bps;
        let (
            down_bps,
            up_bps,
            delta_down_bytes,
            delta_up_bytes,
            direct_bps,
            active_connections,
            active_adapter_name,
            adapters,
            top_processes,
            channels,
            live_flows,
            open_ports,
        ) = if let Some(ls) = local_sample {
            let final_down = if enabled { ls.total_down_bps.max(core.down_bps) } else { ls.total_down_bps };
            let final_up = if enabled { ls.total_up_bps.max(core.up_bps) } else { ls.total_up_bps };
            let total_all = final_down.saturating_add(final_up);
            let final_direct = if enabled {
                total_all.saturating_sub(proxy_bps).max(core.direct_bps)
            } else {
                total_all
            };
            (
                final_down,
                final_up,
                ls.delta_down_bytes,
                ls.delta_up_bytes,
                final_direct,
                ls.active_connections.max(core.connections),
                ls.active_adapter_name,
                ls.adapters,
                ls.processes,
                ls.channels,
                ls.live_flows,
                ls.open_ports,
            )
        } else {
            (
                core.down_bps,
                core.up_bps,
                core.down_bps.saturating_mul(2),
                core.up_bps.saturating_mul(2),
                core.direct_bps,
                core.connections,
                String::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
        };

        if tick_counter <= 2 {
            state.append_log(&format!(
                "采样第 {} 帧: 耗时 {}ms 网卡={} 下载={}B/s 上传={}B/s 联网软件={} 开放端口={} 窗口可见={}",
                tick_counter,
                tick_started.elapsed().as_millis(),
                active_adapter_name,
                down_bps,
                up_bps,
                top_processes.len(),
                open_ports.len(),
                window_open
            ));
        }

        // 3. 累加待落盘字节；每 5 轮（约 10 秒）或满 256KB 写入 SQLite
        let pending_sum = {
            let mut pending = state.pending_traffic_flush.lock().unwrap();
            pending.0 = pending.0.saturating_add(delta_up_bytes);
            pending.1 = pending.1.saturating_add(delta_down_bytes);
            pending.0.saturating_add(pending.1)
        };
        let mut db_split: Option<(u64, u64)> = None;
        let mut refreshed_daily = None;
        if pending_sum >= 262_144 || (tick_counter % 5 == 0 && pending_sum > 0) {
            db_split = state.flush_pending_traffic_to_db();
            refreshed_daily = state.db.get_recent_daily_traffic(7).ok();
        } else if tick_counter == 1 || tick_counter % 30 == 0 {
            refreshed_daily = state.db.get_recent_daily_traffic(7).ok();
        }

        let snapshot = {
            let mut tel = state.telemetry.lock().unwrap();
            tel.down_bps = down_bps;
            tel.up_bps = up_bps;
            tel.proxy_bps = proxy_bps;
            tel.direct_bps = direct_bps;
            if !active_adapter_name.is_empty() {
                tel.active_adapter_name = active_adapter_name;
            }
            tel.monitoring_local = enabled || monitor_local;
            if !adapters.is_empty() {
                tel.adapters = adapters;
            }

            if window_open {
                tel.active_connections = active_connections;
                tel.top_processes = top_processes;
                tel.channels = channels;
                let mut routes = if now - core.routes_checked <= 5 { core.app_routes.clone() } else { BTreeMap::new() };
                if enabled || monitor_local {
                    for (name, count) in &monitor.external_app_connections {
                        routes.entry(name.clone()).or_default().proxy += count;
                    }
                }
                tel.app_routes = routes;
                tel.app_entry_lost = entry_lost;
                tel.live_flows = live_flows;
                tel.open_ports = open_ports;
            }

            if let Some((persisted_up, persisted_down)) = db_split {
                tel.today_up_bytes = persisted_up;
                tel.today_down_bytes = persisted_down;
            } else {
                tel.today_up_bytes = tel.today_up_bytes.saturating_add(delta_up_bytes);
                tel.today_down_bytes = tel.today_down_bytes.saturating_add(delta_down_bytes);
            }
            tel.today_total_bytes = tel.today_up_bytes.saturating_add(tel.today_down_bytes);

            let today_up_val = tel.today_up_bytes;
            let today_down_val = tel.today_down_bytes;
            let today_total_val = tel.today_total_bytes;

            if let Some(mut daily) = refreshed_daily {
                if let Some(last) = daily.last_mut() {
                    last.upload_bytes = last.upload_bytes.max(today_up_val);
                    last.download_bytes = last.download_bytes.max(today_down_val);
                    last.total_bytes = last.upload_bytes.saturating_add(last.download_bytes);
                }
                tel.daily_history = daily;
            } else if let Some(last) = tel.daily_history.last_mut() {
                last.upload_bytes = today_up_val;
                last.download_bytes = today_down_val;
                last.total_bytes = today_total_val;
            }

            tel.history.push(SpeedSample {
                timestamp: now,
                proxy_bps,
                direct_bps,
                down_bps,
                up_bps,
            });
            if tel.history.len() > 60 {
                let overflow = tel.history.len() - 60;
                tel.history.drain(0..overflow);
            }

            if !core.domain_hits.is_empty() {
                let mut map: HashMap<String, RecentDomainHit> = tel
                    .recent_domains
                    .drain(..)
                    .filter(|h| now - h.last_seen <= 300)
                    .map(|h| (h.domain.clone(), h))
                    .collect();
                for hit in core.domain_hits {
                    map.insert(hit.domain.clone(), hit);
                }
                let mut list: Vec<RecentDomainHit> = map.into_values().collect();
                list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
                list.truncate(24);
                tel.recent_domains = list;
            }

            if window_open {
                Some(tel.clone())
            } else {
                None
            }
        };

        if let Some(snap) = snapshot {
            let _ = app.emit("wingate://telemetry", &snap);
        }

        // 第 1 帧后 1.5 秒立刻出真实网速；之后窗口可见 2 秒 / 托盘 3 秒
        let interval = if tick_counter == 1 {
            Duration::from_millis(1500)
        } else if window_open {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(3)
        };
        // 分段睡眠：窗口重新打开或退出时最多 250ms 内响应
        let deadline = Instant::now() + interval;
        while Instant::now() < deadline {
            if state.is_explicit_exit() {
                return;
            }
            if !window_open && state.window_visible.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// 通道 3：每天自动更新订阅调度任务
fn spawn_subscription_updater(sub_state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(90)).await;
        loop {
            if sub_state.is_explicit_exit() {
                break;
            }
            if let Ok(subs) = sub_state.db.list_subscriptions() {
                let now = Local::now().timestamp();
                let proxy_port = if *sub_state.enabled.lock().unwrap() {
                    Some(sub_state.settings.lock().unwrap().mixed_port)
                } else {
                    None
                };

                for mut sub in subs {
                    if !sub.auto_update
                        || (!sub.url.starts_with("http://") && !sub.url.starts_with("https://"))
                        || now - sub.updated_at < 86_400
                    {
                        continue;
                    }
                    if let Ok(fetched) =
                        crate::config::parser::fetch_subscription_url(&sub.url, proxy_port).await
                    {
                        let ok = if sub.is_active {
                            let _guard = sub_state.op_lock.lock().await;
                            sub_state
                                .rebuild_and_apply_config(Some(&fetched.normalized_yaml))
                                .await
                                .is_ok()
                        } else {
                            true
                        };
                        if ok {
                            let raw_path = sub_state.paths.raw_subscription_path(&sub.id);
                            if std::fs::write(&raw_path, &fetched.normalized_yaml).is_ok() {
                                sub.updated_at = Local::now().timestamp();
                                sub.upload_bytes = fetched.user_info.upload;
                                sub.download_bytes = fetched.user_info.download;
                                sub.total_bytes = fetched.user_info.total;
                                sub.expire_timestamp = fetched.user_info.expire;
                                sub.node_count = fetched.node_count;
                                sub.last_error = None;
                                let _ = sub_state.db.upsert_subscription(&sub);
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(1800)).await;
        }
    });
}

#[cfg(test)]
mod route_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn edge_routes_count_physical_proxy_and_unattributed_connections_separately() {
        let mut counts = BTreeMap::new();
        for connection in [
            json!({"rule":"ProcessName","rulePayload":"msedge.exe","chains":["本地宽带"]}),
            json!({"metadata":{"processPath":r"C:\Program Files\Edge\MsEdge.exe"},"chains":["上游代理"]}),
            json!({"metadata":{"process":"msedge.exe"},"chains":["DIRECT"]}),
            json!({"metadata":{},"chains":["本地宽带"]}),
        ] {
            record_app_route(&mut counts, &serde_json::from_value(connection).unwrap());
        }
        let edge = &counts["msedge.exe"];
        assert_eq!((edge.broadband, edge.proxy, edge.direct), (1, 1, 1));
        assert_eq!(counts.len(), 1);
    }
}
