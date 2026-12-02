use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use chrono::Local;
use futures_util::StreamExt;
use serde::Deserialize;
use tauri::{AppHandle, Emitter};
use tokio_tungstenite::connect_async;

use crate::models::{AppRouteCounts, RecentDomainHit, RouteAppSummary, SpeedSample};
use crate::state::AppState;
use crate::windows::netmon::{
    friendly_process_name, is_proxy_relay_daemon, ChannelContext, LocalNetMonitor,
};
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
    proxy_down_bps: u64,
    proxy_up_bps: u64,
    direct_down_bps: u64,
    direct_up_bps: u64,
    connections: usize,
    domain_hits: Vec<RecentDomainHit>,
    app_routes: BTreeMap<String, AppRouteCounts>,
    routes_checked: i64,
    updated_at: i64,
}

fn record_app_route(routes: &mut BTreeMap<String, AppRouteCounts>, c: &crate::core::mihomo::RawConnectionItem) {
    let exe = c.process_name();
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
    spawn_core_guard_task(app.clone(), state.clone(), core_stats.clone());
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
fn spawn_core_guard_task(app: AppHandle, state: Arc<AppState>, stats: Arc<StdMutex<CoreStats>>) {
    tauri::async_runtime::spawn(async move {
        let mut prev_conn_bytes: HashMap<String, (u64, u64)> = HashMap::new();
        let mut next_entry_check = Instant::now();
        loop {
            if state.is_explicit_exit() {
                break;
            }
            let enabled = *state.enabled.lock().unwrap();
            if !enabled {
                prev_conn_bytes.clear();
                {
                    let mut g = stats.lock().unwrap();
                    *g = CoreStats::default();
                }
                tokio::time::sleep(Duration::from_millis(1500)).await;
                continue;
            }

            let alive = state.mihomo.lock().unwrap().is_alive();
            if !alive {
                if state.recover_crashed_core(sysproxy::restore_on_stop).await {
                    crate::refresh_tray_menu(&app, &state);
                    let _ = app.emit("wingate://state-changed", state.gateway_snapshot());
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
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
                    let mut raw_proxy_down: u64 = 0;
                    let mut raw_proxy_up: u64 = 0;
                    let mut raw_direct_down: u64 = 0;
                    let mut raw_direct_up: u64 = 0;
                    let mut hits: Vec<RecentDomainHit> = Vec::new();

                    let mut app_routes = BTreeMap::new();
                    for c in conns {
                        record_app_route(&mut app_routes, &c);
                        let prev = prev_conn_bytes.get(&c.id).copied().unwrap_or((0, 0));
                        let d_up = c.upload.saturating_sub(prev.0);
                        let d_down = c.download.saturating_sub(prev.1);
                        current_map.insert(c.id.clone(), (c.upload, c.download));

                        let is_direct = c.chains.iter().any(|ch| {
                            ch == "本地宽带" || ch.eq_ignore_ascii_case("DIRECT") || ch.eq_ignore_ascii_case("REJECT")
                        });
                        if is_direct {
                            raw_direct_up = raw_direct_up.saturating_add(d_up);
                            raw_direct_down = raw_direct_down.saturating_add(d_down);
                        } else {
                            raw_proxy_up = raw_proxy_up.saturating_add(d_up);
                            raw_proxy_down = raw_proxy_down.saturating_add(d_down);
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
                    let down_sum = raw_proxy_down.saturating_add(raw_direct_down);
                    if g.down_bps > 0 && down_sum > 0 {
                        g.proxy_down_bps =
                            ((g.down_bps as u128 * raw_proxy_down as u128) / down_sum as u128) as u64;
                        g.direct_down_bps = g.down_bps.saturating_sub(g.proxy_down_bps);
                    } else {
                        g.proxy_down_bps = g.down_bps;
                        g.direct_down_bps = 0;
                    }
                    let up_sum = raw_proxy_up.saturating_add(raw_direct_up);
                    if g.up_bps > 0 && up_sum > 0 {
                        g.proxy_up_bps =
                            ((g.up_bps as u128 * raw_proxy_up as u128) / up_sum as u128) as u64;
                        g.direct_up_bps = g.up_bps.saturating_sub(g.proxy_up_bps);
                    } else {
                        g.proxy_up_bps = g.up_bps;
                        g.direct_up_bps = 0;
                    }
                    g.proxy_bps = g.proxy_down_bps.saturating_add(g.proxy_up_bps);
                    g.direct_bps = g.direct_down_bps.saturating_add(g.direct_up_bps);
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
    let mut cached_ext_tun_ips: Vec<std::net::Ipv4Addr> = Vec::new();
    let mut cached_wingate_tun_active = false;
    let mut cached_system_proxy_enabled = false;
    let mut cached_system_proxy_server = String::new();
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

        // 每 2 轮（约 4 秒）刷新一次外部虚拟网卡与 WinGate 虚拟网卡状态，确保切换 TUN 后秒级感知
        if window_open {
            let app_entry = state.app_proxy_entry();
            let system = sysproxy::read_system_proxy().ok();
            cached_system_proxy_enabled = system.as_ref().is_some_and(|p| p.enabled);
            cached_system_proxy_server = system
                .as_ref()
                .map(|p| p.server.trim().to_string())
                .unwrap_or_default();
            let system_port = system
                .filter(|p| p.enabled)
                .and_then(|p| sysproxy::local_proxy_port(&p.server));
            entry_lost = app_entry.is_some_and(|(entry, _)| system_port != Some(entry));
            let takeover_port = {
                let ft = state.force_takeover.lock().unwrap();
                if ft.enabled && ft.target_kind != "wingate_sub" && ft.target_port >= 1024 {
                    Some(ft.target_port)
                } else {
                    None
                }
            };
            cached_ext_proxy_port = system_port
                .filter(|p| !enabled || *p != mixed_port)
                .or_else(|| app_entry.map(|(_, upstream)| upstream))
                .or(takeover_port);
            if tick_counter == 1 || tick_counter % 2 == 0 || just_opened {
                let (tun_name, tun_ips) = LocalNetMonitor::detect_conflict_tun_ipv4s();
                cached_ext_tun = tun_name;
                cached_ext_tun_ips = tun_ips;
                cached_wingate_tun_active = LocalNetMonitor::detect_wingate_tun_active();
            }
        }

        let core = if enabled {
            let g = core_stats.lock().unwrap().clone();
            if now - g.updated_at <= 4 {
                g
            } else {
                CoreStats {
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
                let (direct_apps_set, direct_path_prefixes) = {
                    let s = state.settings.lock().unwrap().clone();
                    let apps = s
                        .active_direct_apps()
                        .into_iter()
                        .map(|n| n.to_lowercase())
                        .collect();
                    let paths = if s.direct_app_whitelist_enabled {
                        s.custom_direct_path_rules
                            .iter()
                            .map(|p| p.trim().to_lowercase().replace('/', "\\"))
                            .filter(|p| !p.is_empty())
                            .collect()
                    } else {
                        Vec::new()
                    };
                    (apps, paths)
                };
                let wingate_direct_exes_live = core
                    .app_routes
                    .iter()
                    .filter(|(_, rc)| (rc.broadband + rc.direct) > 0 && rc.proxy == 0)
                    .map(|(k, _)| k.clone())
                    .collect();
                let ctx = ChannelContext {
                    wingate_enabled: enabled,
                    wingate_port: mixed_port,
                    wingate_node_name: active_node_name,
                    external_proxy_port: cached_ext_proxy_port,
                    external_tun_adapter: cached_ext_tun.clone(),
                    external_tun_ips: cached_ext_tun_ips.clone(),
                    external_exit_location: ext_loc,
                    domestic_exit_location: dom_loc,
                    active_adapter_name: String::new(),
                    direct_apps: direct_apps_set,
                    direct_path_prefixes,
                    wingate_direct_exes_live,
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

        // 2. 汇总实时速率与本周期新增字节，严格拆分「走代理」与「走本地直连」
        let (
            down_bps,
            up_bps,
            delta_down_bytes,
            delta_up_bytes,
            proxy_down_bps,
            proxy_up_bps,
            direct_down_bps,
            direct_up_bps,
            proxy_bps,
            direct_bps,
            active_connections,
            active_adapter_name,
            adapters,
            top_processes,
            channels,
            live_flows,
            open_ports,
            mut proxy_apps,
            mut direct_apps,
        ) = if let Some(ls) = local_sample {
            let final_down = if enabled { ls.total_down_bps.max(core.down_bps) } else { ls.total_down_bps };
            let final_up = if enabled { ls.total_up_bps.max(core.up_bps) } else { ls.total_up_bps };

            let (mut p_down, mut p_up) = if cached_ext_tun.is_some() {
                let mut pd = ls.ext_tun_down_bps.max(core.proxy_down_bps).min(final_down);
                let mut pu = ls.ext_tun_up_bps.max(core.proxy_up_bps).min(final_up);
                if enabled && core.direct_down_bps > 0 && final_down.saturating_sub(pd) < core.direct_down_bps {
                    pd = final_down.saturating_sub(core.direct_down_bps.min(final_down));
                }
                if enabled && core.direct_up_bps > 0 && final_up.saturating_sub(pu) < core.direct_up_bps {
                    pu = final_up.saturating_sub(core.direct_up_bps.min(final_up));
                }
                (pd, pu)
            } else if enabled {
                (core.proxy_down_bps.min(final_down), core.proxy_up_bps.min(final_up))
            } else {
                let ext_chan = ls.channels.iter().find(|c| c.channel_id == "external_proxy");
                (
                    ext_chan.map(|c| c.down_bps).unwrap_or(0).min(final_down),
                    ext_chan.map(|c| c.up_bps).unwrap_or(0).min(final_up),
                )
            };
            p_down = p_down.min(final_down);
            p_up = p_up.min(final_up);
            let d_down = final_down.saturating_sub(p_down);
            let d_up = final_up.saturating_sub(p_up);

            (
                final_down,
                final_up,
                ls.delta_down_bytes,
                ls.delta_up_bytes,
                p_down,
                p_up,
                d_down,
                d_up,
                p_down.saturating_add(p_up),
                d_down.saturating_add(d_up),
                ls.active_connections.max(core.connections),
                ls.active_adapter_name,
                ls.adapters,
                ls.processes,
                ls.channels,
                ls.live_flows,
                ls.open_ports,
                ls.proxy_apps,
                ls.direct_apps,
            )
        } else {
            (
                core.down_bps,
                core.up_bps,
                core.down_bps.saturating_mul(2),
                core.up_bps.saturating_mul(2),
                core.proxy_down_bps,
                core.proxy_up_bps,
                core.direct_down_bps,
                core.direct_up_bps,
                core.proxy_bps,
                core.direct_bps,
                core.connections,
                String::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
        };

        // 补充 WinGate 虚拟网卡模式下仅在 mihomo /connections 中可见的软件记录
        if window_open && enabled && now - core.routes_checked <= 5 {
            for (exe_lower, rc) in &core.app_routes {
                if is_proxy_relay_daemon(exe_lower) {
                    continue;
                }
                let direct_cnt = rc.broadband + rc.direct;
                if direct_cnt > 0 && !direct_apps.iter().any(|a| a.name.eq_ignore_ascii_case(exe_lower)) {
                    direct_apps.push(RouteAppSummary {
                        name: exe_lower.clone(),
                        display_name: friendly_process_name(exe_lower),
                        down_bps: 0,
                        up_bps: 0,
                        connections: direct_cnt,
                        via_label: if active_adapter_name.is_empty() {
                            "本地宽带".into()
                        } else {
                            format!("本地宽带 {}", active_adapter_name)
                        },
                    });
                }
                if rc.proxy > 0 && !proxy_apps.iter().any(|a| a.name.eq_ignore_ascii_case(exe_lower)) {
                    proxy_apps.push(RouteAppSummary {
                        name: exe_lower.clone(),
                        display_name: friendly_process_name(exe_lower),
                        down_bps: 0,
                        up_bps: 0,
                        connections: rc.proxy,
                        via_label: "代理线路".into(),
                    });
                }
            }
        }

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
            refreshed_daily = state.db.get_recent_daily_traffic(30).ok();
        } else if tick_counter == 1 || tick_counter % 30 == 0 {
            refreshed_daily = state.db.get_recent_daily_traffic(30).ok();
        }

        let snapshot = {
            let mut tel = state.telemetry.lock().unwrap();
            tel.down_bps = down_bps;
            tel.up_bps = up_bps;
            tel.proxy_bps = proxy_bps;
            tel.direct_bps = direct_bps;
            tel.proxy_down_bps = proxy_down_bps;
            tel.proxy_up_bps = proxy_up_bps;
            tel.direct_down_bps = direct_down_bps;
            tel.direct_up_bps = direct_up_bps;
            if !active_adapter_name.is_empty() {
                tel.active_adapter_name = active_adapter_name;
            }
            tel.monitoring_local = enabled || monitor_local;
            if !adapters.is_empty() {
                tel.adapters = adapters;
            }

            if window_open {
                let detected_ports = LocalNetMonitor::detect_local_proxy_ports(&open_ports, mixed_port);
                let conflict_tun_owner = cached_ext_tun
                    .as_deref()
                    .map(|tun| LocalNetMonitor::describe_tun_owner(tun, &detected_ports));
                let (upstream_proxy_port, upstream_proxy_label) =
                    LocalNetMonitor::resolve_upstream_proxy_info(
                        &detected_ports,
                        cached_ext_proxy_port,
                    );

                let mut routes = if now - core.routes_checked <= 5 {
                    core.app_routes.clone()
                } else {
                    BTreeMap::new()
                };
                if enabled || monitor_local {
                    for (name, count) in &monitor.external_app_connections {
                        routes.entry(name.clone()).or_default().proxy += count;
                    }
                    for (name, count) in &monitor.external_tun_app_connections {
                        routes.entry(name.clone()).or_default().bypassed_by_tun += count;
                    }
                    // 补充真实物理宽带与外部代理活跃连接数，防止未开核心时界面一直显示「等待新连接」
                    for app in &direct_apps {
                        let key = app.name.to_lowercase();
                        let entry = routes.entry(key).or_default();
                        if entry.broadband + entry.direct == 0 {
                            entry.broadband = app.connections;
                        }
                    }
                    for app in &proxy_apps {
                        let key = app.name.to_lowercase();
                        let entry = routes.entry(key).or_default();
                        if entry.proxy == 0 {
                            entry.proxy = app.connections;
                        }
                    }
                }

                tel.active_connections = active_connections;
                tel.top_processes = top_processes;
                tel.channels = channels;
                tel.proxy_apps = proxy_apps;
                tel.direct_apps = direct_apps;
                tel.app_routes = routes;
                tel.app_entry_lost = entry_lost;
                tel.conflict_tun_name = cached_ext_tun.clone();
                tel.conflict_tun_owner = conflict_tun_owner;
                tel.wingate_tun_active = cached_wingate_tun_active;
                tel.upstream_proxy_port = upstream_proxy_port;
                tel.upstream_proxy_label = upstream_proxy_label;
                tel.system_proxy_enabled = cached_system_proxy_enabled;
                tel.system_proxy_server = cached_system_proxy_server.clone();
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
