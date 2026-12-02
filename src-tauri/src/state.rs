use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Local;

use crate::config::synthesizer::{
    collect_direct_whitelist_processes, ensure_geo_files, sanitize_path_rule,
    sanitize_process_name, synthesize_force_port_takeover_yaml, synthesize_runtime_yaml,
    validate_and_commit_runtime_config, ForcePortTakeoverParams, SynthesisParams,
    AUTO_FASTEST_GROUP,
};
use crate::core::mihomo::{pick_free_loopback_port, MihomoApiClient, MihomoController};
use crate::models::{
    AppSettings, BootstrapPayload, CoreStatus, ForceTakeoverStatus, GatewayMode, GatewaySnapshot,
    ProxyOverview, RescueReport, RescueStepResult, SpeedSample, TelemetrySnapshot,
};
use crate::storage::db::Database;
use crate::storage::logs::write_log_line;
use crate::windows::geo::{DnsCacheIndex, OfflineGeoReader};
use crate::windows::netmon::LocalNetMonitor;
use crate::windows::{autostart, procman, rescue, sysproxy};

/// 运行目录与便携数据路径解析
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub subscriptions_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub resources_dir: PathBuf,
    pub mihomo_bin: PathBuf,
    pub sentinel_file: PathBuf,
}

impl AppPaths {
    pub fn resolve(resource_dir_hint: Option<PathBuf>) -> Result<Self> {
        let mut candidates = Vec::new();
        if let Some(hint) = resource_dir_hint {
            candidates.push(hint.join("resources"));
            candidates.push(hint);
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                candidates.push(exe_dir.join("resources"));
            }
        }
        let manifest_res = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        candidates.push(manifest_res.clone());

        let resources_dir = candidates
            .into_iter()
            .find(|p| p.join("mihomo.exe").exists())
            .unwrap_or(manifest_res);

        let data_dir = if let Ok(exe) = std::env::current_exe() {
            let exe_str = exe.to_string_lossy().to_lowercase();
            if exe_str.contains("\\target\\debug\\") || exe_str.contains("\\target\\release\\") {
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .map(|p| p.join("data"))
                    .unwrap_or_else(|| PathBuf::from("data"))
            } else {
                exe.parent()
                    .map(|p| p.join("data"))
                    .unwrap_or_else(|| PathBuf::from("data"))
            }
        } else {
            PathBuf::from("data")
        };

        let subscriptions_dir = data_dir.join("subscriptions");
        let runtime_dir = data_dir.join("runtime");
        let sentinel_file = data_dir.join(".running_session");

        std::fs::create_dir_all(&subscriptions_dir)?;
        std::fs::create_dir_all(&runtime_dir)?;

        let mihomo_bin = resources_dir.join("mihomo.exe");

        Ok(Self {
            data_dir,
            subscriptions_dir,
            runtime_dir,
            resources_dir,
            mihomo_bin,
            sentinel_file,
        })
    }

    pub fn raw_subscription_path(&self, id: &str) -> PathBuf {
        self.subscriptions_dir.join(format!("{}.yaml", id))
    }

    pub fn runtime_yaml_path(&self) -> PathBuf {
        self.runtime_dir.join("runtime.yaml")
    }
}

/// 正在运行的外部代理端口强制接管上下文（用于白名单实时热重载，无需中断接管）
#[derive(Debug, Clone)]
struct ActiveExternalTakeoverContext {
    group_windows_proxy: bool,
    list_owned: bool,
    use_system_proxy: bool,
    target_port: u16,
    target_protocol: String,
    owner_process_name: Option<String>,
    physical_interface: Option<String>,
    mixed_port: u16,
    dns_port: u16,
}

// An absent key is a saved list from before auto-resume existed. An empty key is an explicit stop.
fn app_resume_port(saved: Option<&str>, current: Option<u16>) -> Option<u16> {
    let current = current?;
    match saved {
        None => Some(current),
        Some(port) if port.parse::<u16>().ok() == Some(current) => Some(current),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ExternalMode { Automatic, SystemProxy, AppList }

impl AppSettings {
    pub fn active_direct_apps(&self) -> Vec<String> {
        let is_proxy = |family: crate::models::AppFamily| {
            self.family_routes.get(&family) == Some(&crate::models::FamilyRoute::Proxy)
        };
        let bypass_wechat = self.bypass_wechat && !is_proxy(crate::models::AppFamily::Wechat);
        let bypass_qq = self.bypass_qq && !is_proxy(crate::models::AppFamily::Qq);
        let bypass_edge = self.bypass_edge && !is_proxy(crate::models::AppFamily::Edge);
        let bypass_workbuddy =
            self.bypass_workbuddy && !is_proxy(crate::models::AppFamily::Workbuddy);
        let mut custom = Vec::new();
        for p in &self.custom_direct_processes {
            let lower = p.to_lowercase();
            let overridden_to_proxy = self.family_routes.iter().any(|(fam, route)| {
                *route == crate::models::FamilyRoute::Proxy
                    && fam
                        .process_names()
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&lower))
            });
            if !overridden_to_proxy {
                custom.push(p.clone());
            }
        }
        collect_direct_whitelist_processes(
            self.direct_app_whitelist_enabled,
            bypass_wechat,
            bypass_qq,
            bypass_edge,
            bypass_workbuddy,
            &custom,
        )
    }
}

const RESUME_APP_ROUTES: &str = "resume_app_routes";
const DIRECT_BACKUP_KEY: &str = "direct_connection_backup";
const DIRECT_ONLY: u32 = 1; // WinINet PROXY_TYPE_DIRECT

#[derive(serde::Serialize, serde::Deserialize)]
struct DirectBackup {
    flags: u32,
    gateway_running: bool,
    takeover: Option<(String, u16, String)>,
    #[serde(default)]
    use_system_proxy: bool,
    #[serde(default)]
    list_owned: bool,
    previous_system_proxy: Option<sysproxy::SystemProxyState>,
}

/// 全局应用控制平面状态
pub struct AppState {
    pub paths: AppPaths,
    pub db: Database,
    pub is_admin: bool,
    pub mihomo: Mutex<MihomoController>,
    pub settings: Mutex<AppSettings>,
    pub status: Mutex<CoreStatus>,
    pub enabled: Mutex<bool>,
    pub mode: Mutex<GatewayMode>,
    pub core_version: Mutex<String>,
    pub last_error: Mutex<Option<String>>,
    recovery_notice: Mutex<Option<String>>,
    restart_attempts: std::sync::atomic::AtomicU8,
    pub unclean_exit_detected: AtomicBool,
    pub explicit_exit: AtomicBool,
    pub exit_pending: AtomicBool,
    /// 主窗口当前是否可见（关闭到托盘时为 false，后台改为极轻量采样）
    pub window_visible: AtomicBool,
    pub proxies: Mutex<ProxyOverview>,
    pub telemetry: Mutex<TelemetrySnapshot>,
    /// 内存中尚未刷盘的今日新增流量 (upload_bytes, download_bytes)，退出前强制刷盘保留完整历史
    pub pending_traffic_flush: Mutex<(u64, u64)>,
    pub offline_geo: Arc<RwLock<OfflineGeoReader>>,
    pub dns_cache: DnsCacheIndex,
    pub cached_exit_labels: Mutex<(String, String)>,
    pub force_takeover: Mutex<ForceTakeoverStatus>,
    active_external_takeover: Mutex<Option<ActiveExternalTakeoverContext>>,
    saved_sysproxy_before_takeover: Mutex<Option<sysproxy::SystemProxyState>>,
    home_tun_previous_mode: Mutex<Option<GatewayMode>>,
    pub op_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    pub fn append_log(&self, msg: &str) {
        write_log_line(&self.paths.data_dir, msg);
    }

    /// 离线 IP 归属查询（仅同步短暂持读锁，绝不跨 await）
    pub fn lookup_offline_ip(&self, ip: std::net::IpAddr) -> (String, String, String) {
        match self.offline_geo.read() {
            Ok(g) => g.lookup(ip),
            Err(_) => (String::new(), "未知".into(), "🌐".into()),
        }
    }

    /// 极速初始化（避免在 UI 主线程执行 schtasks、大文件加载或端口扫描，确保窗口秒开不卡顿）
    pub fn initialize(resource_dir_hint: Option<PathBuf>) -> Result<Self> {
        Self::initialize_at(AppPaths::resolve(resource_dir_hint)?)
    }

    fn initialize_at(paths: AppPaths) -> Result<Self> {
        ensure_geo_files(&paths.resources_dir, &paths.runtime_dir)?;

        let db = Database::open(&paths.data_dir.join("wingate.db"))?;
        let is_admin = autostart::is_process_elevated();
        write_log_line(
            &paths.data_dir,
            &format!("启动 WinGate: is_admin={} data_dir={}", is_admin, paths.data_dir.display()),
        );
        let settings = db.load_settings()?;

        let saved_mode = db
            .get_meta_value("gateway_mode")?
            .map(|s| GatewayMode::from_str_lossy(&s))
            .unwrap_or(GatewayMode::Smart);

        let unclean = paths.sentinel_file.exists();
        if unclean {
            log::warn!("检测到上次运行未正常退出");
        }

        let (today_up, today_down) = db.get_today_traffic_split().unwrap_or((0, 0));
        let daily_history = db.get_recent_daily_traffic(30).unwrap_or_default();
        let now = Local::now().timestamp();
        let history = (0..60)
            .map(|i| SpeedSample {
                timestamp: now - (59 - i),
                proxy_bps: 0,
                direct_bps: 0,
                down_bps: 0,
                up_bps: 0,
            })
            .collect();

        let telemetry = TelemetrySnapshot {
            today_total_bytes: today_up.saturating_add(today_down),
            today_up_bytes: today_up,
            today_down_bytes: today_down,
            monitoring_local: settings.monitor_local_when_paused,
            history,
            daily_history,
            ..Default::default()
        };

        let state = Self {
            paths,
            db,
            is_admin,
            mihomo: Mutex::new(MihomoController::new()),
            settings: Mutex::new(settings),
            status: Mutex::new(CoreStatus::Paused),
            enabled: Mutex::new(false),
            mode: Mutex::new(saved_mode),
            core_version: Mutex::new(String::new()),
            last_error: Mutex::new(None),
            recovery_notice: Mutex::new(None),
            restart_attempts: std::sync::atomic::AtomicU8::new(0),
            unclean_exit_detected: AtomicBool::new(unclean),
            explicit_exit: AtomicBool::new(false),
            exit_pending: AtomicBool::new(false),
            window_visible: AtomicBool::new(true),
            proxies: Mutex::new(ProxyOverview::default()),
            telemetry: Mutex::new(telemetry),
            pending_traffic_flush: Mutex::new((0, 0)),
            offline_geo: Arc::new(RwLock::new(OfflineGeoReader::empty())),
            dns_cache: DnsCacheIndex::new(),
            cached_exit_labels: Mutex::new((String::new(), String::new())),
            force_takeover: Mutex::new(ForceTakeoverStatus::default()),
            active_external_takeover: Mutex::new(None),
            saved_sysproxy_before_takeover: Mutex::new(None),
            home_tun_previous_mode: Mutex::new(None),
            op_lock: tokio::sync::Mutex::new(()),
        };

        let _ = state.preload_active_subscription_preview();
        Ok(state)
    }

    /// 在后台线程加载离线 IP 归属库与同步默认开机自启动/托盘偏好（绝不卡住窗口启动）
    pub fn run_background_init(&self) {
        let runtime_mmdb = self.paths.runtime_dir.join("country.mmdb");
        let resource_mmdb = self.paths.resources_dir.join("country.mmdb");
        let loaded =
            OfflineGeoReader::load_from_paths(&[runtime_mmdb.as_path(), resource_mmdb.as_path()]);
        if let Ok(mut guard) = self.offline_geo.write() {
            *guard = loaded;
        }

        // 首次升级或新安装时，默认开启“开机自启动（静默放进托盘）”与“关闭窗口收进托盘”
        let initialized_flag = self
            .db
            .get_meta_value("v2_tray_autostart_initialized")
            .ok()
            .flatten();
        if initialized_flag.is_none() {
            let mut updated = self.settings.lock().unwrap().clone();
            updated.auto_start = true;
            updated.minimize_to_tray = true;
            let _ = autostart::set_auto_start(true);
            let _ = self.db.save_settings(&updated);
            let _ = self.db.set_meta_value("v2_tray_autostart_initialized", "1");
            *self.settings.lock().unwrap() = updated;
        } else {
            // 与系统真实开机启动状态同步
            let real_auto = autostart::is_auto_start_enabled();
            let mut s = self.settings.lock().unwrap();
            s.auto_start = real_auto;
        }
    }

    pub fn active_mixed_port(&self) -> u16 {
        let active = self.active_external_takeover.lock().unwrap().as_ref().map(|ctx| ctx.mixed_port);
        active.unwrap_or_else(|| self.settings.lock().unwrap().mixed_port)
    }

    pub fn api_client(&self) -> MihomoApiClient {
        let ctrl = self.mihomo.lock().unwrap();
        MihomoApiClient::new(ctrl.base_url(), ctrl.secret.clone(), ctrl.http_client())
    }

    pub fn is_explicit_exit(&self) -> bool {
        self.explicit_exit.load(Ordering::SeqCst)
    }

    pub fn mark_explicit_exit(&self) {
        self.explicit_exit.store(true, Ordering::SeqCst);
    }

    fn write_sentinel(&self) {
        self.restart_attempts.store(0, Ordering::Relaxed);
        *self.recovery_notice.lock().unwrap() = None;
        let _ = std::fs::write(&self.paths.sentinel_file, Local::now().to_rfc3339());
    }

    pub fn clear_sentinel(&self) {
        let _ = std::fs::remove_file(&self.paths.sentinel_file);
        self.unclean_exit_detected.store(false, Ordering::SeqCst);
    }

    /// 立即将内存中未落盘的今日流量写入 SQLite 并合并 WAL 日志，保证历史记录零丢失
    pub fn flush_pending_traffic_to_db(&self) -> Option<(u64, u64)> {
        let (up, down) = {
            let mut pending = self.pending_traffic_flush.lock().unwrap();
            let pair = *pending;
            *pending = (0, 0);
            pair
        };
        if up > 0 || down > 0 {
            let _ = self.db.add_today_traffic("LOCAL", up, down);
        }
        self.db.get_today_traffic_split().ok()
    }

    pub fn shutdown_all_processes_and_save_history(&self) -> Result<()> {
        let _guard = self.op_lock.blocking_lock();
        self.stop_gateway_inner(true)?;
        self.mark_explicit_exit();
        LocalNetMonitor::terminate_wingate_mihomo_processes(&self.paths.mihomo_bin);
        let _ = self.flush_pending_traffic_to_db();
        self.db.checkpoint_wal();
        Ok(())
    }

    pub fn preload_active_subscription_preview(&self) -> Result<()> {
        let subs = self.db.list_subscriptions()?;
        let Some(active) = subs.into_iter().find(|s| s.is_active) else {
            return Ok(());
        };
        let raw_path = self.paths.raw_subscription_path(&active.id);
        if !raw_path.exists() {
            return Ok(());
        }
        let raw_yaml = std::fs::read_to_string(&raw_path)?;
        let params = self.build_synthesis_params()?;
        let has_geosite = self.paths.runtime_dir.join("geosite.dat").exists();
        let (_rendered, meta) = synthesize_runtime_yaml(Some(&raw_yaml), &params, has_geosite)?;
        let selected_node = meta
            .scenes
            .first()
            .map(|s| s.selected.clone())
            .or_else(|| meta.nodes.first().map(|n| n.name.clone()))
            .unwrap_or_default();

        let mut p = self.proxies.lock().unwrap();
        p.primary_group = meta.primary_group;
        p.selected_node = selected_node;
        p.scenes = meta.scenes;
        p.nodes = meta.nodes;
        Ok(())
    }

    /// 合并用户手动保存的目录白名单与正在运行同家族程序的专属衍生目录规则
    pub fn active_direct_path_rules(&self, settings: &AppSettings) -> Vec<String> {
        if !settings.direct_app_whitelist_enabled {
            return Vec::new();
        }
        let mut dirs = settings.custom_direct_path_rules.clone();
        let active_apps = settings.active_direct_apps();
        if !active_apps.is_empty() {
            dirs.extend(procman::discover_running_family_path_rules(&active_apps));
        }
        procman::compact_safe_path_rules(dirs)
    }

    /// 汇总实际生效的家族级路由策略：
    /// - 勾选强制走代理的家族始终保留
    /// - 若开启总开关，同时补全 Edge/微信/QQ/WorkBuddy 等内置家族的路径匹配规则（已被显式设为 Proxy 的除外）
    pub fn effective_family_routes(&self, settings: &AppSettings) -> crate::models::FamilyRoutes {
        use crate::models::{AppFamily, FamilyRoute, FamilyRoutes};
        let mut routes = FamilyRoutes::new();
        for (family, route) in &settings.family_routes {
            if *route == FamilyRoute::Proxy || settings.direct_app_whitelist_enabled {
                routes.insert(family.clone(), *route);
            }
        }
        if settings.direct_app_whitelist_enabled {
            if settings.bypass_edge {
                routes.entry(AppFamily::Edge).or_insert(FamilyRoute::Direct);
            }
            if settings.bypass_wechat {
                routes.entry(AppFamily::Wechat).or_insert(FamilyRoute::Direct);
            }
            if settings.bypass_qq {
                routes.entry(AppFamily::Qq).or_insert(FamilyRoute::Direct);
            }
            if settings.bypass_workbuddy {
                routes.entry(AppFamily::Workbuddy).or_insert(FamilyRoute::Direct);
            }
        }
        routes
    }

    /// 供后台扫描命令与退出命令读取当前有效白名单（进程名 + 目录规则）
    pub fn current_direct_apps_and_paths(&self) -> (Vec<String>, Vec<String>) {
        let settings = self.settings.lock().unwrap().clone();
        (settings.active_direct_apps(), self.active_direct_path_rules(&settings))
    }

    pub fn build_synthesis_params(&self) -> Result<SynthesisParams> {
        let settings = self.settings.lock().unwrap().clone();
        let mode = *self.mode.lock().unwrap();
        let (controller_port, controller_secret) = {
            let ctrl = self.mihomo.lock().unwrap();
            (ctrl.controller_port, ctrl.secret.clone())
        };
        let personal_rules = self.db.list_personal_rules()?;

        let force_tun = {
            let ft = self.force_takeover.lock().unwrap();
            ft.enabled && ft.target_kind == "wingate_sub"
        };
        let physical_interface = if force_tun {
            let iface = LocalNetMonitor::detect_primary_physical_adapter();
            if iface.is_empty() {
                None
            } else {
                Some(iface)
            }
        } else {
            None
        };

        let direct_whitelist_processes = settings.active_direct_apps();
        let direct_whitelist_path_rules = self.active_direct_path_rules(&settings);

        Ok(SynthesisParams {
            family_routes: self.effective_family_routes(&settings),
            mixed_port: settings.mixed_port,
            mode,
            controller_port,
            controller_secret,
            personal_rules,
            force_tun,
            physical_interface,
            dns_port: pick_free_loopback_port(1053),
            direct_whitelist_processes,
            direct_whitelist_path_rules,
            bypass_wechat_dns: settings.direct_app_whitelist_enabled && settings.bypass_wechat,
            bypass_qq_dns: settings.direct_app_whitelist_enabled && settings.bypass_qq,
        })
    }

    pub fn read_active_raw_subscription(&self) -> Result<Option<(String, String)>> {
        let subs = self.db.list_subscriptions()?;
        if let Some(active) = subs.into_iter().find(|s| s.is_active) {
            let path = self.paths.raw_subscription_path(&active.id);
            if path.exists() {
                let raw = std::fs::read_to_string(&path)
                    .with_context(|| "读取已保存的订阅配置失败")?;
                return Ok(Some((active.id, raw)));
            }
        }
        Ok(None)
    }

    pub async fn rebuild_and_apply_config(
        &self,
        override_raw_yaml: Option<&str>,
    ) -> Result<()> {
        ensure_geo_files(&self.paths.resources_dir, &self.paths.runtime_dir)?;
        let has_geosite = self.paths.runtime_dir.join("geosite.dat").exists();

        let owned_raw;
        let raw_opt = if let Some(raw) = override_raw_yaml {
            Some(raw)
        } else if let Some((_id, content)) = self.read_active_raw_subscription()? {
            owned_raw = content;
            Some(owned_raw.as_str())
        } else {
            None
        };

        let params = self.build_synthesis_params()?;
        let (rendered_yaml, meta) = synthesize_runtime_yaml(raw_opt, &params, has_geosite)?;

        // Importing a subscription must not replace a running external-port session.
        if self.active_external_takeover.lock().unwrap().is_some() {
            return crate::config::synthesizer::validate_runtime_candidate(
                &self.paths.mihomo_bin, &self.paths.runtime_dir, &rendered_yaml, None,
            );
        }

        let committed_path = validate_and_commit_runtime_config(
            &self.paths.mihomo_bin,
            &self.paths.runtime_dir,
            &rendered_yaml,
        )?;

        {
            let mut proxies = self.proxies.lock().unwrap();
            let old_latencies: std::collections::HashMap<String, (Option<u32>, bool, bool)> =
                proxies
                    .nodes
                    .iter()
                    .map(|n| (n.name.clone(), (n.latency_ms, n.tested, n.alive)))
                    .collect();

            let mut merged_nodes = meta.nodes;
            for node in &mut merged_nodes {
                if let Some(&(lat, tested, alive)) = old_latencies.get(&node.name) {
                    node.latency_ms = lat;
                    node.tested = tested;
                    node.alive = alive;
                }
            }
            proxies.primary_group = meta.primary_group;
            proxies.scenes = meta.scenes;
            proxies.nodes = merged_nodes;
            if proxies.selected_node.is_empty() {
                proxies.selected_node = proxies
                    .scenes
                    .first()
                    .map(|s| s.selected.clone())
                    .unwrap_or_default();
            }
        }

        let is_running = *self.enabled.lock().unwrap() && self.mihomo.lock().unwrap().is_alive();
        if is_running {
            let api = self.api_client();
            api.reload_config(&committed_path, true).await?;
            let _ = self.sync_live_proxies_from_core().await;
        }
        Ok(())
    }

    pub async fn start_gateway(&self) -> Result<()> {
        let _guard = self.op_lock.lock().await;

        self.ensure_proxy_allowed()?;
        self.start_gateway_locked().await
    }

    async fn start_gateway_locked(&self) -> Result<()> {
        if *self.enabled.lock().unwrap() {
            anyhow::ensure!(!self.force_takeover.lock().unwrap().enabled,
                "请先关闭首页正在运行的代理，再启动订阅系统代理");
            return Ok(());
        }
        let mut previous_proxy = sysproxy::read_system_proxy()?;
        previous_proxy.flags = Some(sysproxy::connection_flags(None)?);
        let active_sub = self.read_active_raw_subscription()?;
        if active_sub.is_none() {
            return Err(anyhow!("尚未添加订阅线路，请先在「我的线路」中导入订阅"));
        }

        {
            let mut mode = self.mode.lock().unwrap();
            if *mode == GatewayMode::Direct {
                *mode = GatewayMode::Smart;
                let _ = self.db.set_meta_value("gateway_mode", "smart");
            }
        }
        *self.status.lock().unwrap() = CoreStatus::Starting;
        *self.last_error.lock().unwrap() = None;

        if let Err(err) = self.rebuild_and_apply_config(None).await {
            *self.status.lock().unwrap() = CoreStatus::Error;
            *self.last_error.lock().unwrap() = Some(err.to_string());
            return Err(err);
        }

        let runtime_yaml = self.paths.runtime_yaml_path();
        {
            let mut ctrl = self.mihomo.lock().unwrap();
            if let Err(err) =
                ctrl.spawn_process(&self.paths.mihomo_bin, &self.paths.runtime_dir, &runtime_yaml)
            {
                *self.status.lock().unwrap() = CoreStatus::Error;
                *self.last_error.lock().unwrap() = Some(err.to_string());
                return Err(err);
            }
        }

        let api = self.api_client();
        match api.wait_until_ready(Duration::from_secs(5)).await {
            Ok(ver) => {
                *self.core_version.lock().unwrap() = ver;
            }
            Err(err) => {
                self.mihomo.lock().unwrap().stop_process();
                *self.status.lock().unwrap() = CoreStatus::Error;
                *self.last_error.lock().unwrap() = Some(err.to_string());
                return Err(err);
            }
        }

        let mixed_port = self.settings.lock().unwrap().mixed_port;
        if let Err(err) = sysproxy::enable_system_proxy(mixed_port) {
            sysproxy::restore_on_stop(Some(previous_proxy.clone()), mixed_port, false)?;
            self.mihomo.lock().unwrap().stop_process();
            *self.status.lock().unwrap() = CoreStatus::Error;
            *self.last_error.lock().unwrap() = Some(format!("开启系统加速通道失败：{}", err));
            return Err(anyhow!("开启系统加速通道失败，请稍后重试"));
        }

        self.saved_sysproxy_before_takeover.lock().unwrap().get_or_insert(previous_proxy);
        self.write_sentinel();
        *self.enabled.lock().unwrap() = true;
        *self.status.lock().unwrap() = CoreStatus::Running;
        self.apply_preferred_selected_node(&api).await;
        let _ = self.sync_live_proxies_from_core().await;
        Ok(())
    }

    async fn wait_for_core_start(&self, needs_tun: bool, timeout: Duration) -> Result<String> {
        let version = self.api_client().wait_until_ready(timeout).await?;
        if needs_tun {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
            loop {
                anyhow::ensure!(self.mihomo.lock().unwrap().is_alive(), "代理核心在虚拟网卡启动期间退出");
                if LocalNetMonitor::detect_wingate_tun_active() { break; }
                anyhow::ensure!(tokio::time::Instant::now() < deadline,
                    "WinGateTakeover 虚拟网卡未就绪，请检查管理员权限，并确认其他软件的 TUN 已关闭");
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
        Ok(version)
    }

    async fn restart_core(&self) -> Result<()> {
        let runtime_yaml = self.paths.runtime_yaml_path();
        anyhow::ensure!(runtime_yaml.is_file(), "缺少代理运行配置");
        {
            let mut ctrl = self.mihomo.lock().unwrap();
            ctrl.spawn_process(&self.paths.mihomo_bin, &self.paths.runtime_dir, &runtime_yaml)?;
        }
        let takeover = self.force_takeover.lock().unwrap().enabled;
        let needs_tun = takeover && !self.active_external_takeover.lock().unwrap().as_ref().is_some_and(|ctx| ctx.use_system_proxy);
        if let Err(error) = self.wait_for_core_start(needs_tun, Duration::from_secs(4)).await {
            self.mihomo.lock().unwrap().stop_process();
            return Err(error);
        }
        *self.status.lock().unwrap() = CoreStatus::Running;
        *self.last_error.lock().unwrap() = None;
        Ok(())
    }

    /// Recheck under the same lock used by manual switching and shutdown.
    pub async fn recover_crashed_core(&self, restore: impl FnOnce(Option<sysproxy::SystemProxyState>, u16, bool) -> Result<sysproxy::ExitRoute>) -> bool {
        let _guard = self.op_lock.lock().await;
        if self.exit_pending.load(Ordering::SeqCst) || !*self.enabled.lock().unwrap() || self.mihomo.lock().unwrap().is_alive() {
            return false;
        }
        let attempts = self.restart_attempts.load(Ordering::Relaxed);
        let message = if attempts < 3 {
            let attempt = attempts + 1;
            self.restart_attempts.store(attempt, Ordering::Relaxed);
            match self.restart_core().await {
                Ok(()) => {
                    self.restart_attempts.store(0, Ordering::Relaxed);
                    Some("后台代理已自动重启，可以继续使用当前线路。".to_owned())
                }
                Err(e) => {
                    self.append_log(&format!("后台代理第 {attempt} 次重启失败：{e}"));
                    if attempt < 3 {
                        *self.status.lock().unwrap() = CoreStatus::Starting;
                        Some(format!("后台代理已中断，正在重试（已尝试 {attempt}/3 次）。"))
                    } else { None }
                }
            }
        } else { None };
        let message = match message {
            Some(message) => message,
            None => {
                let saved = self.saved_sysproxy_before_takeover.lock().unwrap().clone();
                let was_takeover = self.force_takeover.lock().unwrap().enabled;
                let tun = was_takeover && !self.group_routing_active() && self.app_proxy_entry().is_none();
                match restore(saved, self.active_mixed_port(), tun) {
                    Ok(route) => {
                        self.finish_stop(was_takeover);
                        if let Err(e) = self.db.set_meta_value(RESUME_APP_ROUTES, "") {
                            self.append_log(&format!("清除开机自动恢复名单标记失败：{e}"));
                        }
                        match route {
                            sysproxy::ExitRoute::Previous => "后台代理连续三次重启失败，WinGate 已暂停，Windows 已恢复原来的代理设置。",
                            sysproxy::ExitRoute::Direct => "后台代理连续三次重启失败，WinGate 已暂停，Windows 已切回直连。",
                            sysproxy::ExitRoute::Unchanged => "后台代理连续三次重启失败，WinGate 已暂停，已保留 Windows 当前使用的网络设置。",
                        }.into()
                    }
                    Err(e) => {
                        *self.status.lock().unwrap() = CoreStatus::Error;
                        format!("后台代理已中断，恢复 Windows 网络设置失败，将自动重试。{e}")
                    }
                }
            }
        };
        let mut notice = self.recovery_notice.lock().unwrap();
        if notice.as_ref() == Some(&message) { return false; }
        self.append_log(&message);
        *notice = Some(message);
        true
    }

    pub async fn stop_gateway(&self) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
        self.stop_gateway_inner(true)?;
        Ok(())
    }

    pub async fn clear_subscription_gateway(&self) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        if *self.enabled.lock().unwrap() && self.active_external_takeover.lock().unwrap().is_none() {
            self.stop_gateway_inner(true)?;
        }
        *self.proxies.lock().unwrap() = ProxyOverview::default();
        Ok(())
    }

    fn stop_gateway_inner(&self, restore_proxy: bool) -> Result<()> {
        let was_enabled = *self.enabled.lock().unwrap();
        let was_takeover = self.force_takeover.lock().unwrap().enabled;
        if restore_proxy && (was_enabled || was_takeover) {
            let previous = self.saved_sysproxy_before_takeover.lock().unwrap().clone();
            let managed_tun = was_takeover && !self.group_routing_active() && self.app_proxy_entry().is_none();
            sysproxy::restore_on_stop(previous, self.active_mixed_port(), managed_tun)?;
        }
        self.finish_stop(was_takeover);
        Ok(())
    }

    fn finish_stop(&self, was_takeover: bool) {
        self.home_tun_previous_mode.lock().unwrap().take();
        self.mihomo.lock().unwrap().stop_process();
        *self.recovery_notice.lock().unwrap() = None;
        *self.enabled.lock().unwrap() = false;
        *self.status.lock().unwrap() = CoreStatus::Paused;
        *self.active_external_takeover.lock().unwrap() = None;
        *self.saved_sysproxy_before_takeover.lock().unwrap() = None;
        {
            let mut ft = self.force_takeover.lock().unwrap();
            ft.enabled = false;
            ft.target_label = "未开启".into();
        }
        if was_takeover { let _ = rescue::flush_system_dns(); }
        self.clear_sentinel();
    }

    async fn probe_local_proxy_port(port: u16, requested_proto: &str) -> Result<String> {
        let protocols: &[&str] = match requested_proto.to_ascii_lowercase().as_str() {
            "auto" => &["socks5", "http"],
            "socks5" => &["socks5"],
            "http" => &["http"],
            _ => anyhow::bail!("不支持的本机代理协议：{requested_proto}"),
        };
        for &protocol in protocols {
            let scheme = if protocol == "socks5" { "socks5h" } else { "http" };
            let proxy = reqwest::Proxy::all(format!("{scheme}://127.0.0.1:{port}"))?;
            let client = reqwest::Client::builder()
                .no_proxy()
                .proxy(proxy)
                .connect_timeout(Duration::from_secs(3))
                .timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            // A completed HTTPS handshake through this port proves forwarding. A local
            // web server returning 200 to CONNECT alone cannot satisfy this check.
            let first = client.head("https://www.baidu.com/favicon.ico").send();
            let second = client.head("https://www.cloudflare.com/cdn-cgi/trace").send();
            tokio::pin!(first, second);
            let forwarded = tokio::select! {
                result = &mut first => result.is_ok() || second.await.is_ok(),
                result = &mut second => result.is_ok() || first.await.is_ok(),
            };
            if forwarded { return Ok(protocol.to_owned()); }
        }
        anyhow::bail!("端口 {port} 未能通过代理转发 HTTPS 请求，请检查代理协议、上游网络或选择其他端口")

    }

    /// 极速刷新强制接管状态（使用 < 1ms 的纯 LISTEN 扫描，零卡顿）
    pub fn force_takeover_snapshot(&self) -> ForceTakeoverStatus {
        let mixed_port = self.settings.lock().unwrap().mixed_port;
        let mut ports = self.telemetry.lock().unwrap().open_ports.clone();
        if ports.is_empty() {
            ports = LocalNetMonitor::scan_listen_ports_fast();
        }
        let detected_ports = LocalNetMonitor::detect_local_proxy_ports(&ports, mixed_port);
        let conflict_adapter = LocalNetMonitor::detect_conflict_tun_adapter();
        let conflict_adapter_owner = conflict_adapter
            .as_deref()
            .map(|tun| LocalNetMonitor::describe_tun_owner(tun, &detected_ports));
        let wingate_tun_active = LocalNetMonitor::detect_wingate_tun_active();
        let cached_iface = self.telemetry.lock().unwrap().active_adapter_name.clone();
        let physical_interface = if !cached_iface.is_empty() {
            cached_iface
        } else {
            LocalNetMonitor::detect_primary_physical_adapter()
        };

        let mut ft = self.force_takeover.lock().unwrap();
        ft.detected_ports = detected_ports.clone();
        ft.conflict_adapter = conflict_adapter;
        ft.conflict_adapter_owner = conflict_adapter_owner;
        ft.wingate_tun_active = wingate_tun_active;
        if !physical_interface.is_empty() {
            ft.physical_interface = physical_interface;
        }
        if !ft.enabled {
            if let Some(first) = detected_ports.first() {
                if ft.target_port == 10808 && !detected_ports.iter().any(|p| p.port == 10808) {
                    ft.target_port = first.port;
                }
            }
        }
        ft.clone()
    }

    async fn apply_preferred_selected_node(&self, api: &MihomoApiClient) {
        let (group, preferred) = {
            let overview = self.proxies.lock().unwrap();
            if overview.primary_group.is_empty()
                || overview.selected_node.is_empty()
                || !overview.nodes.iter().any(|n| n.name == overview.selected_node)
            {
                return;
            }
            (overview.primary_group.clone(), overview.selected_node.clone())
        };
        let _ = api.select_proxy(&group, &preferred).await;
    }

    /// 一键开启或关闭「独立 TUN 模式」
    pub async fn set_home_tun(&self, enabled: bool) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        self.ensure_proxy_allowed()?;
        let ft = self.force_takeover.lock().unwrap().clone();
        let upgrading_list_core = enabled && ft.enabled && ft.target_kind != "wingate_sub" && self.list_owns_core();
        if ft.enabled && ft.target_kind != "wingate_sub" && !upgrading_list_core {
            anyhow::bail!("请先关闭首页正在使用的外部端口分流");
        }
        if !upgrading_list_core && enabled == ft.enabled {
            return Ok(());
        }
        if !enabled {
            let previous = *self.home_tun_previous_mode.lock().unwrap();
            self.stop_gateway_inner(true)?;
            if let Some(mode) = previous {
                *self.mode.lock().unwrap() = mode;
                self.db.set_meta_value("gateway_mode", mode.as_str())?;
                self.start_gateway_locked().await?;
            }
            return Ok(());
        }
        anyhow::ensure!(self.is_admin, "开启 TUN 需要管理员权限");
        anyhow::ensure!(LocalNetMonitor::detect_conflict_tun_adapter().is_none(), "请先关闭 v2rayN 或其他软件的 TUN");
        anyhow::ensure!(self.read_active_raw_subscription()?.is_some(), "请先在我的线路中选定订阅");

        if upgrading_list_core {
            let prev_ctx = self.active_external_takeover.lock().unwrap().clone();
            self.stop_gateway_inner(true)?;
            let result = self
                .start_takeover_locked(Some("wingate_sub".into()), None, None, ExternalMode::Automatic)
                .await;
            if let Err(error) = result {
                if let Some(ctx) = prev_ctx {
                    let _ = self
                        .start_takeover_locked(
                            Some("external_port".into()),
                            Some(ctx.target_port),
                            Some(ctx.target_protocol),
                            ExternalMode::AppList,
                        )
                        .await;
                }
                return Err(error);
            }
            self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
            *self.home_tun_previous_mode.lock().unwrap() = None;
            return Ok(());
        }

        let previous = if *self.enabled.lock().unwrap() { Some(*self.mode.lock().unwrap()) } else { None };
        if previous.is_some() { self.stop_gateway_inner(true)?; }
        self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
        let result = self.start_takeover_locked(Some("wingate_sub".into()), None, None, ExternalMode::Automatic).await;
        if let Err(error) = result {
            if previous.is_some() {
                self.start_gateway_locked().await.context("TUN 启动失败，恢复订阅系统代理也失败")?;
            }
            return Err(error);
        }
        *self.home_tun_previous_mode.lock().unwrap() = previous;
        Ok(())
    }

    pub async fn toggle_force_takeover(
        &self,
        enabled: bool,
        target_kind: Option<String>,
        target_port: Option<u16>,
        target_protocol: Option<String>,
    ) -> Result<ForceTakeoverStatus> {
        let _guard = self.op_lock.lock().await;

        if !enabled {
            self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
            self.stop_gateway_inner(true)?;
            return Ok(self.force_takeover_snapshot());
        }

        self.ensure_proxy_allowed()?;
        if target_kind.as_deref() == Some("app_groups") && *self.enabled.lock().unwrap() {
            // 若当前仅是由直连白名单临时借用的系统代理入口，允许平滑升级为 WinGate 自建虚拟网卡分流
            if self.list_owns_core() {
                let prev_ctx = self.active_external_takeover.lock().unwrap().clone();
                if let Some(ctx) = prev_ctx {
                    self.stop_gateway_inner(true)?;
                    let port = target_port.unwrap_or(ctx.target_port);
                    let res = self
                        .start_takeover_locked(
                            Some("app_groups".into()),
                            Some(port),
                            target_protocol.clone(),
                            ExternalMode::Automatic,
                        )
                        .await;
                    if let Err(err) = res {
                        let _ = self
                            .start_takeover_locked(
                                Some("external_port".into()),
                                Some(ctx.target_port),
                                Some(ctx.target_protocol),
                                ExternalMode::AppList,
                            )
                            .await;
                        return Err(err);
                    }
                    self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
                    return Ok(self.force_takeover_snapshot());
                }
            }
            anyhow::bail!("请先关闭当前 WinGate 代理，再开启按软件组分流");
        }
        anyhow::ensure!(!*self.enabled.lock().unwrap(),
            "WinGate 已在运行。请先关闭当前代理，再切换代理来源。");
        self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
        self.start_takeover_locked(target_kind, target_port, target_protocol, ExternalMode::Automatic).await
    }

    pub fn app_proxy_entry(&self) -> Option<(u16, u16)> {
        self.active_external_takeover.lock().unwrap().as_ref().filter(|ctx| ctx.use_system_proxy || ctx.group_windows_proxy)
            .map(|ctx| (ctx.mixed_port, ctx.target_port))
    }

    pub fn group_routing_active(&self) -> bool {
        let ft = self.force_takeover.lock().unwrap();
        ft.enabled && ft.target_kind == "app_groups"
    }

    fn list_owns_core(&self) -> bool {
        self.active_external_takeover.lock().unwrap().as_ref().is_some_and(|ctx| ctx.list_owned)
    }

    /// 检查是否存在需要保持「本地直连白名单」运行的规则（排除默认强制走代理的 family_routes 避免误阻止停核）
    fn has_direct_rules(&self, settings: &AppSettings) -> bool {
        let has_direct_family = settings.direct_app_whitelist_enabled
            && settings
                .family_routes
                .values()
                .any(|route| *route == crate::models::FamilyRoute::Direct);
        !settings.active_direct_apps().is_empty()
            || !self.active_direct_path_rules(settings).is_empty()
            || has_direct_family
    }

    // Called with op_lock held; persist first so a database failure can't tear down a working session.
    pub async fn save_policy_settings(&self, settings: &AppSettings, reload: bool) -> Result<()> {
        self.db.save_settings(settings)?;
        let previous = std::mem::replace(&mut *self.settings.lock().unwrap(), settings.clone());
        if !reload { return Ok(()); }
        let names = |s: &AppSettings| s.active_direct_apps().into_iter().map(|n| n.to_lowercase()).collect::<std::collections::HashSet<_>>();
        let mut changed = (previous.mixed_port == settings.mixed_port
            && previous.custom_direct_path_rules == settings.custom_direct_path_rules)
            .then(|| names(&previous).symmetric_difference(&names(settings)).cloned().collect::<std::collections::HashSet<_>>());
        let mut patterns = Vec::new();
        {
            if let Some(names) = &mut changed {
                let prev_eff = self.effective_family_routes(&previous);
                let next_eff = self.effective_family_routes(settings);
                let families: std::collections::BTreeSet<_> = prev_eff.keys().chain(next_eff.keys()).collect();
                for family in families {
                    if prev_eff.get(family) != next_eff.get(family) {
                        names.extend(family.process_names().iter().map(|name| name.to_lowercase()));
                        patterns.extend(family.path_patterns());
                    }
                }
            }
        }
        let result = if self.list_owns_core() && !self.has_direct_rules(settings) {
            self.stop_gateway_inner(true)
        } else {
            self.apply_runtime_policy_change(changed.as_ref(), &patterns).await
        };
        if let Err(err) = result {
            self.append_log(&format!("切换分流设置失败：{err}"));
            *self.settings.lock().unwrap() = previous.clone();
            self.db.save_settings(&previous).context("写回原设置失败")?;
            self.apply_runtime_policy_change(changed.as_ref(), &patterns).await.context("恢复原分流规则失败")?;
            return Err(err);
        }
        self.append_log(&format!("分流设置已更新：Edge 直连规则={}，生效名单中的程序数={}，目录规则数={}，WinGate 代理运行={}",
            settings.direct_app_whitelist_enabled && settings.bypass_edge,
            settings.active_direct_apps().len(),
            settings.custom_direct_path_rules.len(),
            *self.enabled.lock().unwrap()));
        Ok(())
    }

    fn detect_upstream_proxy_port_fallback(&self) -> Result<u16> {
        let proxy = sysproxy::read_system_proxy()?;
        if let Some(p) = proxy.enabled.then(|| sysproxy::local_proxy_port(&proxy.server)).flatten() {
            return Ok(p);
        }
        let own_mixed = self.settings.lock().unwrap().mixed_port;
        if let Some(saved) = self.db.get_meta_value(RESUME_APP_ROUTES)? {
            if let Ok(p) = saved.trim().parse::<u16>() {
                if p >= 1024 && p != own_mixed && sysproxy::loopback_listening(p) {
                    return Ok(p);
                }
            }
        }
        let ft_port = self.force_takeover.lock().unwrap().target_port;
        if ft_port >= 1024 && ft_port != own_mixed && sysproxy::loopback_listening(ft_port) {
            return Ok(ft_port);
        }
        let fast_ports = LocalNetMonitor::scan_listen_ports_fast();
        let candidates = LocalNetMonitor::detect_local_proxy_ports(&fast_ports, own_mixed);
        if candidates.len() == 1
            || (!candidates.is_empty()
                && candidates.iter().all(|c| {
                    matches!(
                        c.process_name.to_lowercase().as_str(),
                        "v2rayn.exe" | "xray.exe" | "v2ray.exe" | "sing-box.exe"
                    )
                }))
        {
            return Ok(candidates[0].port);
        }
        anyhow::bail!("未检测到唯一的本机系统代理，请在「电脑代理」选择来源并开启")
    }

    async fn apply_app_routes_locked(&self) -> Result<()> {
        self.ensure_proxy_allowed()?;
        let has_rules = {
            let s = self.settings.lock().unwrap();
            self.has_direct_rules(&s)
        };
        anyhow::ensure!(has_rules, "请先选择要走本地网络的软件");
        if let Some((entry, _)) = self.app_proxy_entry() {
            let current = sysproxy::read_system_proxy()?;
            if !current.enabled || sysproxy::local_proxy_port(&current.server) != Some(entry)
                || sysproxy::connection_flags(None)? & 15 != 3 {
                sysproxy::claim_app_proxy(entry)?;
            }
        } else if !*self.enabled.lock().unwrap() {
            let port = self.detect_upstream_proxy_port_fallback()?;
            self.start_takeover_locked(Some("external_port".into()), Some(port), Some("auto".into()), ExternalMode::AppList).await?;
        }
        if let Some(context) = self.active_external_takeover.lock().unwrap().as_ref().filter(|ctx| ctx.list_owned) {
            self.db.set_meta_value(RESUME_APP_ROUTES, &context.target_port.to_string())?;
        }
        Ok(())
    }

    pub async fn apply_proxy_routes(&self, target_port: Option<u16>) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        self.ensure_proxy_allowed()?;
        let running = *self.enabled.lock().unwrap();
        let context = self.active_external_takeover.lock().unwrap().clone();
        let conflict = LocalNetMonitor::detect_conflict_tun_adapter();
        if let Some(tun_name) = conflict {
            let mixed_port = self.settings.lock().unwrap().mixed_port;
            let ports = LocalNetMonitor::scan_listen_ports_fast();
            let detected = LocalNetMonitor::detect_local_proxy_ports(&ports, mixed_port);
            let owner = LocalNetMonitor::describe_tun_owner(&tun_name, &detected);
            anyhow::bail!(
                "检测到 {owner} 正在开启，当前软件已由原软件接管走代理；如需改由 WinGate 自建虚拟网卡按软件分流，请先在 v2rayN 关闭 TUN（保留本机端口），再点击开启。"
            );
        }
        if running && context.is_none() {
            let ft = self.force_takeover.lock().unwrap();
            if ft.enabled && ft.target_kind == "wingate_sub" {
                anyhow::ensure!(LocalNetMonitor::detect_wingate_tun_active(), "独立代理的虚拟网卡未就绪");
                return Ok(());
            }
        }
        if running {
            let Some(ctx) = context else {
                anyhow::bail!("当前正在使用「我的线路」订阅代理，请先暂停订阅代理再开启按端口分流");
            };
            if !ctx.use_system_proxy { return Ok(()); }

            // 仅依赖系统代理的列表模式无法拦截不走系统代理的桌面软件；升级前先释放系统代理入口再建立 WinGate 虚拟网卡
            if !self.is_admin { anyhow::bail!("请以管理员身份启动 WinGate，以便建立自建虚拟网卡并接入忽略系统代理的软件"); }
            let port = target_port.filter(|&p| p >= 1024).unwrap_or(ctx.target_port);
            self.stop_gateway_inner(true)?;
            let start = self.start_takeover_locked(Some("app_groups".into()), Some(port),
                Some(ctx.target_protocol.clone()), ExternalMode::Automatic).await;
            if let Err(err) = start {
                let mode = if ctx.list_owned { ExternalMode::AppList } else { ExternalMode::SystemProxy };
                self.start_takeover_locked(Some("external_port".into()), Some(ctx.target_port),
                    Some(ctx.target_protocol), mode).await.context("启动分流失败，恢复原代理入口也失败")?;
                return Err(err);
            }
        } else {
            let port = match target_port.filter(|&p| p >= 1024) {
                Some(p) => p,
                None => self.detect_upstream_proxy_port_fallback()?,
            };
            self.start_takeover_locked(Some("app_groups".into()), Some(port), Some("auto".into()), ExternalMode::Automatic).await?;
        }
        self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
        Ok(())
    }

    pub async fn apply_app_routes(&self) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        self.apply_app_routes_locked().await
    }

    /// 供左侧「后台管理」整组一键设置/取消本地网络直连，自动同步预设/自定义进程名及衍生目录规则
    pub async fn set_background_group_direct(
        &self,
        exe_names: Vec<String>,
        path_rules: Vec<String>,
        enabled: bool,
    ) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        let mut next = self.settings.lock().unwrap().clone();
        if enabled && !next.direct_app_whitelist_enabled {
            next.bypass_edge = false;
            next.bypass_wechat = false;
            next.bypass_qq = false;
            next.bypass_workbuddy = false;
            next.custom_direct_path_rules.clear();
            for name in next.custom_direct_processes.drain(..) {
                if !next.paused_direct_processes.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
                    next.paused_direct_processes.push(name);
                }
            }
            next.direct_app_whitelist_enabled = true;
        }

        let is_edge_exe = |lower: &str| {
            crate::config::synthesizer::EDGE_DIRECT_PROCESSES
                .iter()
                .any(|p| p.eq_ignore_ascii_case(lower))
        };
        let is_wechat_exe = |lower: &str| {
            crate::config::synthesizer::WECHAT_DIRECT_PROCESSES
                .iter()
                .any(|p| p.eq_ignore_ascii_case(lower))
        };
        let is_qq_exe = |lower: &str| {
            crate::config::synthesizer::QQ_DIRECT_PROCESSES
                .iter()
                .any(|p| p.eq_ignore_ascii_case(lower))
        };
        let is_workbuddy_exe = |lower: &str| {
            crate::config::synthesizer::WORKBUDDY_DIRECT_PROCESSES
                .iter()
                .any(|p| p.eq_ignore_ascii_case(lower))
        };
        let is_doubao_exe = |lower: &str| {
            crate::config::synthesizer::DOUBAO_DIRECT_PROCESSES
                .iter()
                .any(|p| p.eq_ignore_ascii_case(lower))
        };
        let is_doubaowork_exe = |lower: &str| {
            crate::config::synthesizer::DOUBAOWORK_DIRECT_PROCESSES
                .iter()
                .any(|p| p.eq_ignore_ascii_case(lower))
        };
        let is_qoder_exe = |lower: &str| {
            crate::config::synthesizer::QODER_DIRECT_PROCESSES
                .iter()
                .any(|p| p.eq_ignore_ascii_case(lower))
        };

        for raw in &exe_names {
            let clean = sanitize_process_name(raw);
            if clean.is_empty() {
                continue;
            }
            let lower = clean.to_lowercase();
            if is_edge_exe(&lower) {
                next.bypass_edge = enabled;
                if enabled {
                    next.family_routes.remove(&crate::models::AppFamily::Edge);
                }
                continue;
            }
            if is_wechat_exe(&lower) {
                next.bypass_wechat = enabled;
                if enabled {
                    next.family_routes.remove(&crate::models::AppFamily::Wechat);
                }
                continue;
            }
            if is_qq_exe(&lower) {
                next.bypass_qq = enabled;
                if enabled {
                    next.family_routes.remove(&crate::models::AppFamily::Qq);
                }
                continue;
            }
            if is_workbuddy_exe(&lower) {
                next.bypass_workbuddy = enabled;
                if enabled {
                    next.family_routes.remove(&crate::models::AppFamily::Workbuddy);
                }
                continue;
            }
            if is_doubao_exe(&lower) {
                if enabled {
                    next.family_routes.insert(crate::models::AppFamily::Doubao, crate::models::FamilyRoute::Direct);
                } else {
                    next.family_routes.remove(&crate::models::AppFamily::Doubao);
                }
                continue;
            }
            if is_doubaowork_exe(&lower) {
                if enabled {
                    next.family_routes.insert(crate::models::AppFamily::Doubaowork, crate::models::FamilyRoute::Direct);
                } else {
                    next.family_routes.remove(&crate::models::AppFamily::Doubaowork);
                }
                continue;
            }
            if is_qoder_exe(&lower) {
                if enabled {
                    next.family_routes.insert(crate::models::AppFamily::Qoder, crate::models::FamilyRoute::Direct);
                } else {
                    next.family_routes.remove(&crate::models::AppFamily::Qoder);
                }
                continue;
            }
            if enabled {
                next.paused_direct_processes.retain(|p| !p.eq_ignore_ascii_case(&clean));
                if !next.custom_direct_processes.iter().any(|p| p.eq_ignore_ascii_case(&clean)) {
                    next.custom_direct_processes.push(clean);
                }
            } else {
                next.custom_direct_processes.retain(|p| !p.eq_ignore_ascii_case(&clean));
                if !next.paused_direct_processes.iter().any(|p| p.eq_ignore_ascii_case(&clean)) {
                    next.paused_direct_processes.push(clean);
                }
            }
        }

        for raw_dir in &path_rules {
            let clean_dir = sanitize_path_rule(raw_dir);
            if clean_dir.is_empty() {
                continue;
            }
            if enabled {
                if !next.custom_direct_path_rules.iter().any(|p| p.eq_ignore_ascii_case(&clean_dir)) {
                    next.custom_direct_path_rules.push(clean_dir);
                }
            } else {
                next.custom_direct_path_rules.retain(|p| !p.eq_ignore_ascii_case(&clean_dir));
            }
        }

        self.save_policy_settings(&next, true).await?;

        if enabled && self.direct_backup()?.is_none() {
            if let Err(err) = self.apply_app_routes_locked().await {
                self.append_log(&format!("已将后台程序组保存为本地直连（分流核心暂未激活）：{err}"));
            }
        }
        Ok(())
    }

    pub fn repair_app_entry_if_replaced(&self) -> Result<()> {
        let Ok(_guard) = self.op_lock.try_lock() else { return Ok(()); };
        if self.is_explicit_exit() || !*self.enabled.lock().unwrap()
            || (!self.group_routing_active() && !self.settings.lock().unwrap().direct_app_whitelist_enabled) { return Ok(()); }
        let Some((entry, upstream)) = self.app_proxy_entry() else { return Ok(()); };
        let proxy = sysproxy::read_system_proxy()?;
        // Only recover the exact upstream this session attached to; a new VPN or proxy needs a fresh choice.
        if proxy.enabled && sysproxy::local_proxy_port(&proxy.server) == Some(upstream) {
            if self.group_routing_active() {
                let bypass = self.saved_sysproxy_before_takeover.lock().unwrap().as_ref().map(|p| p.override_list.clone()).unwrap_or_default();
                sysproxy::claim_app_proxy_with_bypass(entry, &bypass)?;
            } else { sysproxy::claim_app_proxy(entry)?; }
            self.append_log("原代理重新占用了 Windows 入口，已恢复直连名单分流");
        }
        Ok(())
    }

    pub async fn resume_app_routes(&self) -> Result<bool> {
        let _guard = self.op_lock.lock().await;
        if self.exit_pending.load(Ordering::SeqCst) { return Ok(false); }
        let previous = self.db.get_meta_value(RESUME_APP_ROUTES)?;
        if *self.enabled.lock().unwrap() || self.direct_backup()?.is_some() { return Ok(false); }
        let settings = self.settings.lock().unwrap().clone();
        if !self.has_direct_rules(&settings) {
            return Ok(false);
        }
        // A fresh install has preset defaults too. Only migrate a list already saved on disk.
        if previous.is_none() && self.db.get_meta_value("bypass_edge")?.is_none() { return Ok(false); }
        let proxy = sysproxy::read_system_proxy()?;
        let current = proxy.enabled.then(|| sysproxy::local_proxy_port(&proxy.server)).flatten();
        let port = match app_resume_port(previous.as_deref(), current) {
            Some(p) => p,
            None if current.is_none() => match previous.as_deref().and_then(|s| s.parse::<u16>().ok()) {
                Some(p) if p >= 1024 && sysproxy::loopback_listening(p) => p,
                _ => return Ok(false),
            },
            None => return Ok(false),
        };
        self.start_takeover_locked(Some("external_port".into()), Some(port), Some("auto".into()), ExternalMode::AppList).await?;
        self.db.set_meta_value(RESUME_APP_ROUTES, &port.to_string())?;
        self.append_log(&format!("已恢复软件直连名单：Windows 入口 {}，原代理端口 {port}", self.active_mixed_port()));
        Ok(true)
    }

    async fn start_takeover_locked(
        &self, target_kind: Option<String>, target_port: Option<u16>, target_protocol: Option<String>, external_mode: ExternalMode,
    ) -> Result<ForceTakeoverStatus> {
        let kind = target_kind.unwrap_or_else(|| self.force_takeover.lock().unwrap().target_kind.clone());
        anyhow::ensure!(matches!(kind.as_str(), "app_groups" | "external_port" | "wingate_sub"), "未知的代理来源");
        let grouped = kind == "app_groups";
        let conflict = LocalNetMonitor::detect_conflict_tun_adapter();
        let use_system_proxy = kind == "external_port" && (external_mode != ExternalMode::Automatic || conflict.is_some());
        if !use_system_proxy && !self.is_admin {
            return Err(anyhow!(
                "当前未获得管理员权限，无法创建全局接管网卡；请退出后右键「以管理员身份运行」WinGate"
            ));
        }

        if let Some(conflict) = conflict.filter(|_| !use_system_proxy) {
            return Err(anyhow!(
                "检测到其他软件已开启虚拟接管（{}）。请先在原软件里关闭它的接管模式（保留代理端口即可），再点此开启。",
                conflict
            ));
        }

        ensure_geo_files(&self.paths.resources_dir, &self.paths.runtime_dir)?;
        if !use_system_proxy && !self.paths.runtime_dir.join("wintun.dll").exists() {
            return Err(anyhow!("缺少虚拟网卡组件，请确认 resources 文件夹完整"));
        }

        let port = target_port.unwrap_or_else(|| self.force_takeover.lock().unwrap().target_port);
        let req_proto = target_protocol
            .unwrap_or_else(|| self.force_takeover.lock().unwrap().target_protocol.clone());

        let physical_iface = LocalNetMonitor::detect_primary_physical_adapter();
        anyhow::ensure!(!use_system_proxy || !physical_iface.is_empty(), "未检测到可用的本地宽带网卡");
        let mut original_proxy = sysproxy::read_system_proxy()?;
        let flags = sysproxy::connection_flags(None)?;
        original_proxy.flags = Some(flags);
        if *self.enabled.lock().unwrap()
            && original_proxy.server == sysproxy::format_local_proxy_server(self.settings.lock().unwrap().mixed_port)
        {
            original_proxy.enabled = false;
            original_proxy.server.clear();
            original_proxy.flags = Some(flags & !2);
        }
        let group_windows_proxy = grouped && (original_proxy.enabled || external_mode == ExternalMode::SystemProxy);
        if grouped && original_proxy.enabled {
            anyhow::ensure!(sysproxy::local_proxy_port(&original_proxy.server) == Some(port),
                "Windows 正在使用其他代理。请选择当前 v2rayN 的本机端口，或先关闭 Windows 手动代理。");
        }
        let iface_opt = if physical_iface.is_empty() {
            None
        } else {
            Some(physical_iface.clone())
        };

        let (ctrl_port, ctrl_secret) = {
            let ctrl = self.mihomo.lock().unwrap();
            (ctrl.controller_port, ctrl.secret.clone())
        };
        let mixed_port = self.settings.lock().unwrap().mixed_port;

        *self.status.lock().unwrap() = CoreStatus::Starting;
        *self.last_error.lock().unwrap() = None;

        if kind == "wingate_sub" {
            if self.read_active_raw_subscription()?.is_none() {
                *self.status.lock().unwrap() = CoreStatus::Paused;
                return Err(anyhow!("尚未导入订阅，请改用「本机代理端口」或先在「我的线路」添加订阅"));
            }
            {
                let mut ft = self.force_takeover.lock().unwrap();
                ft.enabled = true;
                ft.target_kind = "wingate_sub".into();
                ft.physical_interface = physical_iface.clone();
            }
            let start = async {
                self.rebuild_and_apply_config(None).await?;
                self.mihomo.lock().unwrap().spawn_process(
                    &self.paths.mihomo_bin, &self.paths.runtime_dir, &self.paths.runtime_yaml_path(),
                )?;
                self.wait_for_core_start(true, Duration::from_secs(6)).await
            }.await;
            match start {
                Ok(version) => *self.core_version.lock().unwrap() = version,
                Err(err) => {
                    self.mihomo.lock().unwrap().stop_process();
                    self.force_takeover.lock().unwrap().enabled = false;
                    *self.status.lock().unwrap() = CoreStatus::Error;
                    *self.last_error.lock().unwrap() = Some(err.to_string());
                    return Err(err);
                }
            }
            *self.active_external_takeover.lock().unwrap() = None;
            self.apply_preferred_selected_node(&self.api_client()).await;
            let _ = self.sync_live_proxies_from_core().await;
            let active_node = self.proxies.lock().unwrap().selected_node.clone();
            {
                let mut ft = self.force_takeover.lock().unwrap();
                ft.target_label = format!(
                    "全部走订阅线路（{}）",
                    if active_node.is_empty() {
                        "当前线路"
                    } else {
                        &active_node
                    }
                );
            }
        } else {
            if port < 1024 {
                *self.status.lock().unwrap() = CoreStatus::Paused;
                return Err(anyhow!("请输入有效的代理端口号（1024–65535）"));
            }
            if port == mixed_port && !use_system_proxy && !grouped {
                *self.status.lock().unwrap() = CoreStatus::Paused;
                return Err(anyhow!(
                    "目标端口不能与本软件自身端口 {} 相同，请填写其他代理软件的端口（如 10808）",
                    mixed_port
                ));
            }

            let detected_proto = Self::probe_local_proxy_port(port, &req_proto)
                .await
                .map_err(|e| {
                    *self.status.lock().unwrap() = CoreStatus::Paused;
                    e
                })?;

            let mut ports = self.telemetry.lock().unwrap().open_ports.clone();
            if ports.is_empty() {
                ports = LocalNetMonitor::scan_listen_ports_fast();
            }
            let owner_entry = ports
                .iter()
                .find(|p| p.protocol == "TCP" && p.port == port);
            let owner_exe = owner_entry.map(|p| p.process_name.clone());
            let owner_display = owner_entry
                .map(|p| p.display_name.clone())
                .unwrap_or_else(|| "本地代理".into());

            let safe_mixed = pick_free_loopback_port(if mixed_port == port {
                17897
            } else {
                mixed_port
            });
            let dns_port = pick_free_loopback_port(1053);

            let settings = self.settings.lock().unwrap().clone();
            let direct_whitelist = settings.active_direct_apps();
            let direct_path_rules = self.active_direct_path_rules(&settings);

            let yaml = synthesize_force_port_takeover_yaml(&ForcePortTakeoverParams {
                grouped,
                family_routes: self.effective_family_routes(&settings),
                use_system_proxy,
                target_port: port,
                target_protocol: detected_proto.clone(),
                owner_process_name: owner_exe.clone(),
                physical_interface: iface_opt.clone(),
                mixed_port: safe_mixed,
                controller_port: ctrl_port,
                controller_secret: ctrl_secret,
                dns_port,
                direct_whitelist_processes: direct_whitelist,
                direct_whitelist_path_rules: direct_path_rules,
                bypass_wechat_dns: settings.direct_app_whitelist_enabled && settings.bypass_wechat,
                bypass_qq_dns: settings.direct_app_whitelist_enabled && settings.bypass_qq,
            })?;

            let runtime_yaml = validate_and_commit_runtime_config(
                &self.paths.mihomo_bin,
                &self.paths.runtime_dir,
                &yaml,
            )
            .map_err(|e| {
                *self.status.lock().unwrap() = CoreStatus::Error;
                *self.last_error.lock().unwrap() = Some(e.to_string());
                e
            })?;

            self.mihomo.lock().unwrap().spawn_process(
                &self.paths.mihomo_bin,
                &self.paths.runtime_dir,
                &runtime_yaml,
            )?;

            match self.wait_for_core_start(!use_system_proxy, Duration::from_secs(6)).await {
                Ok(ver) => {
                    *self.core_version.lock().unwrap() = ver;
                }
                Err(err) => {
                    self.mihomo.lock().unwrap().stop_process();
                    *self.status.lock().unwrap() = CoreStatus::Error;
                    *self.last_error.lock().unwrap() = Some(err.to_string());
                    return Err(err);
                }
            }

            *self.active_external_takeover.lock().unwrap() = Some(ActiveExternalTakeoverContext {
                group_windows_proxy,
                list_owned: external_mode == ExternalMode::AppList,
                use_system_proxy,
                target_port: port,
                target_protocol: detected_proto.clone(),
                owner_process_name: owner_exe,
                physical_interface: iface_opt,
                mixed_port: safe_mixed,
                dns_port,
            });

            {
                let mut ft = self.force_takeover.lock().unwrap();
                ft.enabled = true;
                ft.target_kind = kind.clone();
                ft.target_port = port;
                ft.target_protocol = detected_proto.clone();
                ft.physical_interface = physical_iface;
                ft.target_label = if grouped {
                    format!("软件组分流 · {owner_display}（端口 {port}）")
                } else if use_system_proxy {
                    format!("系统代理分流 · {owner_display}（端口 {port}）")
                } else { format!("转发至 {owner_display}（端口 {port}）") };
            }
        }

        // 外部 TUN 保持运行。让遵循系统代理的软件先经过 WinGate，名单按物理网卡直出。
        let bypass = original_proxy.override_list.clone();
        *self.saved_sysproxy_before_takeover.lock().unwrap() = Some(original_proxy);
        let proxy_change = if group_windows_proxy {
            sysproxy::claim_app_proxy_with_bypass(self.active_mixed_port(), &bypass)
        } else if grouped {
            Ok(()) // Direct sockets enter through TUN; a machine without a manual proxy needs no WinINet changes.
        } else if use_system_proxy {
            let entry = self.active_external_takeover.lock().unwrap().as_ref().unwrap().mixed_port;
            sysproxy::claim_app_proxy(entry)
        } else {
            sysproxy::connection_flags(Some(DIRECT_ONLY)).map(|_| ())
        };
        if let Err(err) = proxy_change {
            self.stop_gateway_inner(true)?;
            return Err(err.context("切换 Windows 代理入口失败"));
        }

        if kind == "wingate_sub" {
            *self.mode.lock().unwrap() = GatewayMode::Global;
            let _ = self.db.set_meta_value("gateway_mode", "global");
        }
        let _ = rescue::flush_system_dns();
        self.write_sentinel();
        *self.enabled.lock().unwrap() = true;
        *self.status.lock().unwrap() = CoreStatus::Running;
        Ok(self.force_takeover_snapshot())
    }

    /// 运行中修改白名单或端口时实时热重载
    // 调用方在保存设置、重载与回滚期间持有 op_lock。
    async fn apply_runtime_policy_change(&self, changed: Option<&std::collections::HashSet<String>>, patterns: &[String]) -> Result<()> {

        let is_running = *self.enabled.lock().unwrap() && self.mihomo.lock().unwrap().is_alive();
        let ext_ctx = {
            let ft = self.force_takeover.lock().unwrap();
            if ft.enabled && matches!(ft.target_kind.as_str(), "external_port" | "app_groups") {
                self.active_external_takeover.lock().unwrap().clone()
            } else {
                None
            }
        };

        if is_running {
            if let Some(ctx) = ext_ctx {
                let (ctrl_port, ctrl_secret) = {
                    let ctrl = self.mihomo.lock().unwrap();
                    (ctrl.controller_port, ctrl.secret.clone())
                };
                let settings = self.settings.lock().unwrap().clone();
                let direct_whitelist = settings.active_direct_apps();
                let direct_path_rules = self.active_direct_path_rules(&settings);
                let yaml = synthesize_force_port_takeover_yaml(&ForcePortTakeoverParams {
                    grouped: self.group_routing_active(),
                    family_routes: self.effective_family_routes(&settings),
                    use_system_proxy: ctx.use_system_proxy,
                    target_port: ctx.target_port,
                    target_protocol: ctx.target_protocol,
                    owner_process_name: ctx.owner_process_name,
                    physical_interface: ctx.physical_interface,
                    mixed_port: ctx.mixed_port,
                    controller_port: ctrl_port,
                    controller_secret: ctrl_secret,
                    dns_port: ctx.dns_port,
                    direct_whitelist_processes: direct_whitelist,
                    direct_whitelist_path_rules: direct_path_rules,
                    bypass_wechat_dns: settings.direct_app_whitelist_enabled
                        && settings.bypass_wechat,
                    bypass_qq_dns: settings.direct_app_whitelist_enabled && settings.bypass_qq,
                })?;

                let runtime_yaml = validate_and_commit_runtime_config(
                    &self.paths.mihomo_bin,
                    &self.paths.runtime_dir,
                    &yaml,
                )?;
                let api = self.api_client();
                let grouped = self.group_routing_active();
                if grouped {
                    api.reload_config(&runtime_yaml, false).await?;
                } else if api.reload_config(&runtime_yaml, true).await.is_err() {
                    self.mihomo.lock().unwrap().spawn_process(
                        &self.paths.mihomo_bin,
                        &self.paths.runtime_dir,
                        &runtime_yaml,
                    )?;
                    self.wait_for_core_start(!ctx.use_system_proxy, Duration::from_secs(5)).await?;
                }
                api.reconnect_changed_apps(changed, patterns).await?;
                if !grouped { let _ = rescue::flush_system_dns(); }
                return Ok(());
            }

            if self.read_active_raw_subscription()?.is_some() {
                self.rebuild_and_apply_config(None).await?;
                let api = self.api_client();
                api.reconnect_changed_apps(changed, patterns).await?;
                if self.force_takeover.lock().unwrap().enabled {
                    let _ = rescue::flush_system_dns();
                }
            }
        } else if self.read_active_raw_subscription()?.is_some() {
            let _ = self.rebuild_and_apply_config(None).await;
        }
        Ok(())
    }

    fn direct_backup(&self) -> Result<Option<DirectBackup>> {
        self.db.get_meta_value(DIRECT_BACKUP_KEY)?
            .filter(|s| !s.is_empty()).map(|s| serde_json::from_str(&s))
            .transpose().context("读取直连前的设置失败")
    }

    fn ensure_proxy_allowed(&self) -> Result<()> {
        anyhow::ensure!(!self.exit_pending.load(Ordering::SeqCst), "WinGate 正在退出");
        anyhow::ensure!(self.direct_backup()?.is_none(), "请先在网络总览关闭「一键直连」");
        Ok(())
    }

    pub async fn toggle_direct(&self, enabled: bool, restore_previous: bool) -> Result<()> {
        self.set_direct_with(enabled, restore_previous, sysproxy::connection_flags).await
    }

    async fn set_direct_with(
        &self, enabled: bool, restore_previous: bool, flags: impl Fn(Option<u32>) -> Result<u32>,
    ) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        let saved = self.direct_backup()?;
        if enabled {
            if saved.is_none() {
                let original_flags = flags(None)?;
                let gateway_running = *self.enabled.lock().unwrap();
                let takeover = {
                    let ft = self.force_takeover.lock().unwrap();
                    ft.enabled.then(|| (ft.target_kind.clone(), ft.target_port, ft.target_protocol.clone()))
                };
                let backup = DirectBackup {
                    flags: original_flags, gateway_running, takeover,
                    use_system_proxy: self.app_proxy_entry().is_some(),
                    list_owned: self.list_owns_core(),
                    previous_system_proxy: self.saved_sysproxy_before_takeover.lock().unwrap().clone(),
                };
                self.db.set_meta_value(DIRECT_BACKUP_KEY, &serde_json::to_string(&backup)?)?;
            }
            if let Err(err) = flags(Some(DIRECT_ONLY)) {
                if saved.is_none() { self.db.set_meta_value(DIRECT_BACKUP_KEY, "")?; }
                return Err(err);
            }
            self.stop_gateway_inner(false)?;
            return Ok(());
        }

        let Some(backup) = saved else { return Ok(()); };
        if !restore_previous {
            return self.db.set_meta_value(DIRECT_BACKUP_KEY, "");
        }
        let restore = async {
            if let Some((kind, port, protocol)) = backup.takeover {
                let keep_backup = {
                    let s = self.settings.lock().unwrap().clone();
                    self.has_direct_rules(&s) || (kind == "app_groups" && !s.family_routes.is_empty())
                };
                if backup.list_owned && !keep_backup {
                    if let Some(prev) = backup.previous_system_proxy {
                        let target = sysproxy::usable_exit_proxy(prev, self.active_mixed_port(), sysproxy::loopback_listening);
                        sysproxy::restore_system_proxy(&target)?;
                    }
                    return self.db.set_meta_value(DIRECT_BACKUP_KEY, "");
                }
                let external_mode = if backup.list_owned { ExternalMode::AppList }
                    else if backup.use_system_proxy { ExternalMode::SystemProxy } else { ExternalMode::Automatic };
                self.start_takeover_locked(Some(kind), Some(port), Some(protocol), external_mode).await?;
                *self.saved_sysproxy_before_takeover.lock().unwrap() = backup.previous_system_proxy;
            } else if backup.gateway_running {
                self.start_gateway_locked().await?;
            }
            flags(Some(backup.flags))?;
            self.db.set_meta_value(DIRECT_BACKUP_KEY, "")?;
            Ok::<_, anyhow::Error>(())
        }.await;
        if let Err(err) = restore {
            self.stop_gateway_inner(false)?;
            flags(Some(DIRECT_ONLY))?;
            return Err(err.context("原代理未能恢复，已保留直连，可稍后重试"));
        }
        Ok(())
    }

    pub async fn set_gateway_mode(&self, mode: GatewayMode) -> Result<()> {
        match mode {
            GatewayMode::Direct => {
                *self.mode.lock().unwrap() = GatewayMode::Direct;
                let _ = self.db.set_meta_value("gateway_mode", "direct");
                self.stop_gateway().await?;
                Ok(())
            }
            GatewayMode::Smart | GatewayMode::Global => {
                *self.mode.lock().unwrap() = mode;
                let _ = self.db.set_meta_value("gateway_mode", mode.as_str());

                let currently_enabled = *self.enabled.lock().unwrap();
                let in_external_takeover = {
                    let ft = self.force_takeover.lock().unwrap();
                    ft.enabled && matches!(ft.target_kind.as_str(), "external_port" | "app_groups")
                };
                if currently_enabled && !in_external_takeover {
                    let _guard = self.op_lock.lock().await;
                    self.rebuild_and_apply_config(None).await?;
                    let api = self.api_client();
                    api.close_all_connections().await;
                } else if !currently_enabled && self.read_active_raw_subscription()?.is_some() {
                    self.start_gateway().await?;
                }
                Ok(())
            }
        }
    }

    pub async fn sync_live_proxies_from_core(&self) -> Result<()> {
        let api = self.api_client();
        let raw = api.get_proxies().await?;
        let mut overview = self.proxies.lock().unwrap();

        for node in &mut overview.nodes {
            if let Some(info) = raw.proxies.get(&node.name) {
                if let Some(alive) = info.alive {
                    node.alive = alive;
                }
                if let Some(last) = info.history.last() {
                    node.tested = true;
                    node.latency_ms = if last.delay > 0 { Some(last.delay) } else { None };
                }
            }
        }

        for scene in &mut overview.scenes {
            if let Some(info) = raw.proxies.get(&scene.group_name) {
                if let Some(now) = &info.now {
                    scene.selected = now.clone();
                }
                if let Some(all) = &info.all {
                    scene.options = all.clone();
                }
            }
        }

        if let Some(primary) = raw.proxies.get(&overview.primary_group) {
            if let Some(now) = &primary.now {
                let resolved = if now == AUTO_FASTEST_GROUP {
                    raw.proxies
                        .get(AUTO_FASTEST_GROUP)
                        .and_then(|g| g.now.clone())
                        .unwrap_or_else(|| now.clone())
                } else {
                    now.clone()
                };
                overview.selected_node = resolved.clone();
                overview.selected_latency_ms = overview
                    .nodes
                    .iter()
                    .find(|n| n.name == resolved)
                    .and_then(|n| n.latency_ms);
            }
        }

        Ok(())
    }

    pub async fn run_network_rescue(&self) -> RescueReport {
        let _guard = self.op_lock.lock().await;
        *self.recovery_notice.lock().unwrap() = None;
        let _ = self.db.set_meta_value(RESUME_APP_ROUTES, "");
        let mut steps = Vec::new();

        *self.enabled.lock().unwrap() = false;
        *self.status.lock().unwrap() = CoreStatus::Paused;
        *self.last_error.lock().unwrap() = None;
        *self.active_external_takeover.lock().unwrap() = None;
        *self.saved_sysproxy_before_takeover.lock().unwrap() = None;
        let had_takeover = {
            let mut ft = self.force_takeover.lock().unwrap();
            let prev = ft.enabled;
            ft.enabled = false;
            ft.target_label = "未开启".into();
            prev
        };
        self.mihomo.lock().unwrap().stop_process();
        LocalNetMonitor::terminate_wingate_mihomo_processes(&self.paths.mihomo_bin);
        steps.push(RescueStepResult {
            label: "停止加速与接管进程".into(),
            ok: true,
            detail: "已安全结束相关核心进程并释放占用端口".into(),
        });

        steps.push(RescueStepResult {
            label: "关闭接管虚拟网卡".into(),
            ok: true,
            detail: if had_takeover {
                "已关闭接管虚拟网卡并恢复默认路由".into()
            } else {
                "未发现残留接管网卡".into()
            },
        });

        match sysproxy::clear_system_proxy() {
            Ok(()) => steps.push(RescueStepResult {
                label: "恢复 Windows 默认网络设置".into(),
                ok: true,
                detail: "已关闭系统代理并通知浏览器生效".into(),
            }),
            Err(_) => steps.push(RescueStepResult {
                label: "恢复 Windows 默认网络设置".into(),
                ok: false,
                detail: "权限受限，请右键以管理员身份运行后重试".into(),
            }),
        }

        steps.push(rescue::flush_system_dns());
        self.clear_sentinel();

        let all_ok = steps.iter().all(|s| s.ok);
        RescueReport {
            success: all_ok,
            summary: if all_ok {
                "已恢复 Windows 默认网络，请刷新网页试试".into()
            } else {
                "已完成大部分恢复步骤，若仍打不开网页请检查 Wi-Fi 或路由器".into()
            },
            steps,
        }
    }

    pub fn gateway_snapshot(&self) -> GatewaySnapshot {
        let settings = self.settings.lock().unwrap().clone();
        let status = *self.status.lock().unwrap();
        let enabled = *self.enabled.lock().unwrap();
        let mode = *self.mode.lock().unwrap();
        let core_version = self.core_version.lock().unwrap().clone();
        let last_error = self.last_error.lock().unwrap().clone();
        let proxies = self.proxies.lock().unwrap().clone();
        let active_subscription_id = self
            .db
            .list_subscriptions()
            .ok()
            .and_then(|list| list.into_iter().find(|s| s.is_active).map(|s| s.id));

        GatewaySnapshot {
            recovery_notice: self.recovery_notice.lock().unwrap().clone(),
            status,
            enabled,
            mode,
            direct_mode: self.direct_backup().ok().flatten().is_some(),
            active_subscription_id,
            active_node_name: proxies.selected_node,
            active_node_latency_ms: proxies.selected_latency_ms,
            mixed_port: settings.mixed_port,
            core_version,
            last_error,
            unclean_exit_detected: self.unclean_exit_detected.load(Ordering::SeqCst),
            is_admin: self.is_admin,
        }
    }

    pub fn bootstrap_payload(&self) -> Result<BootstrapPayload> {
        // 先收集接管与实时来源状态，确保界面首帧即可显示代理来源与虚拟网卡状态
        let force_takeover = self.force_takeover_snapshot();
        let settings = self.settings.lock().unwrap().clone();
        let proxies = self.proxies.lock().unwrap().clone();
        let mut telemetry = self.telemetry.lock().unwrap().clone();
        if telemetry.conflict_tun_name.is_none() {
            telemetry.conflict_tun_name = force_takeover.conflict_adapter.clone();
        }
        if telemetry.conflict_tun_owner.is_none() {
            telemetry.conflict_tun_owner = force_takeover.conflict_adapter_owner.clone();
        }
        if !telemetry.wingate_tun_active {
            telemetry.wingate_tun_active = force_takeover.wingate_tun_active;
        }
        if telemetry.upstream_proxy_label.is_none() {
            let preferred = if force_takeover.enabled && force_takeover.target_kind != "wingate_sub" {
                Some(force_takeover.target_port)
            } else {
                None
            };
            let (port, label) = LocalNetMonitor::resolve_upstream_proxy_info(
                &force_takeover.detected_ports,
                preferred,
            );
            telemetry.upstream_proxy_port = port;
            telemetry.upstream_proxy_label = label;
        }
        Ok(BootstrapPayload {
            gateway: self.gateway_snapshot(),
            settings,
            subscriptions: self.db.list_subscriptions()?,
            proxies,
            rules: self.db.list_personal_rules()?,
            telemetry,
            force_takeover,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_paths() -> AppPaths {
        let data_dir = std::env::temp_dir().join(format!("wingate_test_{}", uuid::Uuid::new_v4()));
        AppPaths {
            runtime_dir: data_dir.join("runtime"),
            subscriptions_dir: data_dir.join("subscriptions"),
            resources_dir: data_dir.join("resources"),
            mihomo_bin: data_dir.join("resources/mihomo.exe"),
            sentinel_file: data_dir.join(".running_session"),
            data_dir,
        }
    }

    #[tokio::test]
    async fn core_crash_falls_back_after_three_failures_and_retries_windows() -> Result<()> {
        use std::cell::RefCell;
        use std::net::TcpListener;
        for upstream_available in [true, false] {
            let paths = test_paths();
            let state = AppState::initialize_at(paths.clone())?;
            let upstream = TcpListener::bind(("127.0.0.1", 0))?;
            let upstream_port = upstream.local_addr()?.port();
            let _listening = upstream_available.then_some(upstream);
            let proxy = |port| sysproxy::SystemProxyState {
                enabled: true, flags: Some(3), server: sysproxy::format_local_proxy_server(port),
                ..Default::default()
            };
            let windows = RefCell::new(proxy(state.active_mixed_port()));
            *state.saved_sysproxy_before_takeover.lock().unwrap() = Some(proxy(upstream_port));
            *state.enabled.lock().unwrap() = true;
            state.db.set_meta_value(RESUME_APP_ROUTES, &upstream_port.to_string())?;
            for attempt in 1..=2 {
                assert!(state.recover_crashed_core(|_, _, _| panic!("restored too soon")).await);
                assert_eq!(state.restart_attempts.load(Ordering::Relaxed), attempt);
                assert!(*state.enabled.lock().unwrap());
            }
            assert!(state.recover_crashed_core(|_, _, _| anyhow::bail!("Windows refused the write")).await);
            assert!(state.saved_sysproxy_before_takeover.lock().unwrap().is_some());
            assert_eq!(state.gateway_snapshot().status, CoreStatus::Error);
            assert!(state.recover_crashed_core(|saved, port, tun| {
                sysproxy::restore_with(saved, port, tun, || Ok(windows.borrow().clone()),
                    |target| { *windows.borrow_mut() = target.clone(); Ok(()) })
            }).await);
            let snapshot = state.gateway_snapshot();
            assert!(!snapshot.enabled);
            assert_eq!(snapshot.status, CoreStatus::Paused);
            assert_eq!(windows.borrow().enabled, upstream_available);
            if upstream_available { assert_eq!(windows.borrow().server, proxy(upstream_port).server); }
            else { assert_eq!(windows.borrow().flags, Some(1)); }
            assert!(snapshot.recovery_notice.unwrap().contains(if upstream_available { "原来的代理" } else { "直连" }));
            assert_eq!(state.db.get_meta_value(RESUME_APP_ROUTES)?.as_deref(), Some(""));
            assert!(!state.recover_crashed_core(|_, _, _| panic!("already paused")).await);
            drop(state);
            std::fs::remove_dir_all(paths.data_dir)?;
        }
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn core_crash_restarts_the_real_child_without_changing_windows() -> Result<()> {
        let mut paths = test_paths();
        paths.resources_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        paths.mihomo_bin = paths.resources_dir.join("mihomo.exe");
        let state = AppState::initialize_at(paths.clone())?;
        let ctrl_port = pick_free_loopback_port(39090);
        let entry = pick_free_loopback_port(37897);
        let secret = {
            let mut ctrl = state.mihomo.lock().unwrap();
            ctrl.controller_port = ctrl_port;
            ctrl.secret.clone()
        };
        std::fs::write(paths.runtime_yaml_path(), format!(
            "mixed-port: {entry}\nexternal-controller: 127.0.0.1:{ctrl_port}\nsecret: {secret}\nallow-lan: false\nrules:\n  - MATCH,DIRECT\n"
        ))?;
        *state.enabled.lock().unwrap() = true;
        assert!(state.recover_crashed_core(|_, _, _| panic!("unexpected Windows change")).await);
        assert!(state.mihomo.lock().unwrap().is_alive());
        assert_eq!(state.gateway_snapshot().status, CoreStatus::Running);
        assert!(state.gateway_snapshot().recovery_notice.unwrap().contains("已自动重启"));
        assert!(!state.recover_crashed_core(|_, _, _| panic!("healthy core")).await);
        drop(state);
        std::fs::remove_dir_all(paths.data_dir)?;
        Ok(())
    }

    #[tokio::test]
    async fn direct_switch_preserves_flags_across_retry_and_restart() {
        use std::cell::Cell;
        let paths = test_paths();
        let state = AppState::initialize_at(paths.clone()).unwrap();
        let current = Cell::new(15); // manual proxy + PAC + autodetect + direct
        let flags = |update: Option<u32>| {
            if let Some(v) = update { current.set(v); }
            Ok(current.get())
        };
        state.set_direct_with(true, true, flags).await.unwrap();
        state.set_direct_with(true, true, flags).await.unwrap();
        assert_eq!(current.get(), DIRECT_ONLY);
        assert!(state.ensure_proxy_allowed().is_err());
        drop(state);
        let state = AppState::initialize_at(paths.clone()).unwrap();
        let fail_restore = |v| {
            if v == Some(15) { anyhow::bail!("simulated OS failure"); }
            flags(v)
        };
        assert!(state.set_direct_with(false, true, fail_restore).await.is_err());
        assert_eq!(current.get(), DIRECT_ONLY);
        state.set_direct_with(false, true, flags).await.unwrap();
        assert_eq!(current.get(), 15);
        assert!(state.ensure_proxy_allowed().is_ok());

        let fail_enable = |v| {
            if v == Some(DIRECT_ONLY) { anyhow::bail!("simulated policy restriction"); }
            flags(v)
        };
        assert!(state.set_direct_with(true, true, fail_enable).await.is_err());
        assert_eq!(current.get(), 15);
        assert!(state.direct_backup().unwrap().is_none());
        state.set_direct_with(true, true, flags).await.unwrap();
        state.set_direct_with(false, false, flags).await.unwrap();
        assert!(state.ensure_proxy_allowed().is_ok());
        assert_eq!(current.get(), DIRECT_ONLY);
        drop(state);
        std::fs::remove_dir_all(paths.data_dir).unwrap();
    }

    #[cfg(windows)]
    async fn edge_asn(profile: &std::path::Path) -> Result<u64> {
        let edge = std::path::PathBuf::from(std::env::var_os("ProgramFiles(x86)").context("找不到 Edge 安装位置")?)
            .join("Microsoft/Edge/Application/msedge.exe");
        let output = tokio::time::timeout(Duration::from_secs(40), tokio::process::Command::new(edge)
            .args(["--headless=new", "--disable-gpu", "--no-first-run", "--dump-dom"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("https://my.ippure.com/v1/info").kill_on_drop(true).output()).await??;
        let html = String::from_utf8_lossy(&output.stdout);
        let (_, pre) = html.split_once("<pre").context("Edge 未收到 IPPure 响应")?;
        let (_, content) = pre.split_once('>').context("响应缺少 JSON")?;
        let (json, _) = content.split_once("</pre>").context("响应不完整")?;
        serde_json::from_str::<serde_json::Value>(json)?["asn"].as_u64().context("响应缺少 ASN")
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "Live Windows proxy lifecycle test. Requires an active local upstream and an idle WinGate."]
    async fn live_app_switch_releases_owned_core_and_restores_network() -> Result<()> {
        use std::path::Path;
        struct Restore(sysproxy::SystemProxyState);
        impl Drop for Restore {
            fn drop(&mut self) { let _ = sysproxy::restore_system_proxy(&self.0); }
        }

        let mut original = sysproxy::read_system_proxy()?;
        original.flags = Some(sysproxy::connection_flags(None)?);
        let upstream = sysproxy::local_proxy_port(&original.server).context("需要本机上游代理")?;
        anyhow::ensure!(original.enabled && sysproxy::loopback_listening(upstream), "上游未运行");
        let paths = test_paths();
        let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        std::fs::create_dir_all(&paths.resources_dir)?;
        for file in ["mihomo.exe", "country.mmdb", "geoip.dat", "geosite.dat", "wintun.dll"] {
            std::fs::copy(resources.join(file), paths.resources_dir.join(file))?;
        }
        let state = AppState::initialize_at(paths.clone())?;
        let restore = Restore(original.clone());
        let mut settings = state.settings.lock().unwrap().clone();
        settings.mixed_port = pick_free_loopback_port(27897);
        settings.bypass_wechat = false;
        settings.bypass_qq = false;
        settings.bypass_workbuddy = false;
        settings.family_routes.retain(|_, r| *r != crate::models::FamilyRoute::Direct);

        let verify_edge = std::env::var_os("WINGATE_LIVE_VERIFY_EDGE").is_some();
        let baseline = if verify_edge { Some(edge_asn(&paths.data_dir.join("edge-before")).await?) } else { None };
        for round in 1..=3 {
            settings.direct_app_whitelist_enabled = true;
            settings.bypass_edge = true;
            settings.custom_direct_processes = vec!["example.exe".into()];
            state.save_policy_settings(&settings, true).await?;
            state.apply_app_routes().await?;
            let entry = state.active_mixed_port();
            assert_eq!(sysproxy::local_proxy_port(&sysproxy::read_system_proxy()?.server), Some(entry));
            assert!(state.mihomo.lock().unwrap().is_alive());

            if let Some(proxy_asn) = baseline {
                let direct = edge_asn(&paths.data_dir.join(format!("edge-direct-{round}"))).await?;
                anyhow::ensure!(direct != proxy_asn, "Edge 出口与原代理相同");
                println!("round {round}: Edge on AS{direct}, original AS{proxy_asn}");
            }
            settings.bypass_edge = false;
            state.save_policy_settings(&settings, true).await?;
            let rules = std::fs::read_to_string(paths.runtime_yaml_path())?;
            assert!(!rules.contains("PROCESS-NAME,msedge.exe,"));
            assert!(rules.contains("PROCESS-NAME,example.exe,本地宽带"));
            assert!(sysproxy::loopback_listening(entry));
            if let Some(proxy_asn) = baseline {
                assert_eq!(edge_asn(&paths.data_dir.join(format!("edge-off-{round}"))).await?, proxy_asn);
                println!("round {round}: switching only Edge off returned Edge to AS{proxy_asn}");
            }

            if round == 2 {
                settings.paused_direct_processes = std::mem::take(&mut settings.custom_direct_processes);
            } else {
                settings.direct_app_whitelist_enabled = false;
            }
            state.save_policy_settings(&settings, true).await?;
            assert!(!state.mihomo.lock().unwrap().is_alive());
            assert!(!sysproxy::loopback_listening(entry));
            let after = sysproxy::read_system_proxy()?;
            assert!(after.enabled && after.server == original.server);
            assert_eq!(sysproxy::connection_flags(None)?, original.flags.unwrap());
            assert!(sysproxy::loopback_listening(upstream));
            if let Ok(url) = std::env::var("WINGATE_LIVE_CHECK_URL") {
                let client = reqwest::Client::builder().proxy(reqwest::Proxy::all(format!("http://{}", after.server))?)
                    .timeout(Duration::from_secs(15)).build()?;
                client.get(url).send().await?.error_for_status()?;
            }
            println!("round {round}: individual rule removed, core exited, listener closed, original network restored");
            settings.paused_direct_processes.clear();
        }
        // A separately enabled computer proxy must survive a list toggle.
        settings.direct_app_whitelist_enabled = true;
        settings.bypass_edge = true;
        state.save_policy_settings(&settings, true).await?;
        state.start_takeover_locked(Some("external_port".into()), Some(upstream), Some("auto".into()), ExternalMode::SystemProxy).await?;
        settings.direct_app_whitelist_enabled = false;
        state.save_policy_settings(&settings, true).await?;
        assert!(state.mihomo.lock().unwrap().is_alive());
        state.stop_gateway().await?;
        assert_eq!(sysproxy::read_system_proxy()?.server, original.server);
        drop(restore);
        drop(state);
        std::fs::remove_dir_all(paths.data_dir)?;
        Ok(())
    }

    #[test]
    fn saved_list_discovers_local_proxy_but_respects_stop_or_changed_upstream() {
        assert_eq!(app_resume_port(None, Some(10808)), Some(10808));
        assert_eq!(app_resume_port(Some(""), Some(10808)), None);
        assert_eq!(app_resume_port(Some("7890"), Some(10808)), None);
        assert_eq!(app_resume_port(Some("10808"), Some(10808)), Some(10808));
        assert_eq!(app_resume_port(None, None), None);
    }

    #[test]
    fn bootstrap_returns_initial_state() {
        let paths = test_paths();
        let data_dir = paths.data_dir.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let state = AppState::initialize_at(paths).unwrap();
            tx.send(state.bootstrap_payload().unwrap()).unwrap();
        });
        let initial = rx.recv_timeout(Duration::from_secs(10)).expect("初始状态读取超时");
        worker.join().unwrap();
        std::fs::remove_dir_all(data_dir).unwrap();
        assert!(!initial.gateway.enabled);
        assert_eq!(initial.gateway.mixed_port, initial.settings.mixed_port);
        assert!(initial.subscriptions.is_empty());
    }

    #[tokio::test]
    async fn upstream_probe_rejects_plain_web_service_even_if_it_returns_200() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let server = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 512];
                    let _ = stream.read(&mut buf).await;
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await;
                });
            }
        });
        for protocol in ["auto", "http", "socks5"] {
            assert!(AppState::probe_local_proxy_port(port, protocol).await.is_err());
        }
        server.abort();
        Ok(())
    }

    #[tokio::test]
    #[ignore = "Read-only integration check through an explicitly selected local proxy"]
    async fn verify_existing_local_proxy_forwarding() -> Result<()> {
        let port = std::env::var("WINGATE_VERIFY_PROXY_PORT")?.parse::<u16>()?;
        let protocol = AppState::probe_local_proxy_port(port, "auto").await?;
        println!("Local proxy {port} verified using {protocol}");
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn background_group_direct_switch_persists_and_validates_with_real_mihomo() -> Result<()> {
        let mut paths = test_paths();
        let data_dir = paths.data_dir.clone();
        paths.resources_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        paths.mihomo_bin = paths.resources_dir.join("mihomo.exe");

        let state = AppState::initialize_at(paths.clone())?;
        // 注意：提前确保测试不会自动触发外部系统代理：开启一键直连备份标记使 `direct_backup().is_some()` 避免自动启动代理核心修改宿主 WinINet，专注验证持久化、设置整合、目录规则合并及真实 mihomo -t 配置校验
        state.db.set_meta_value(
            DIRECT_BACKUP_KEY,
            &serde_json::to_string(&DirectBackup {
                flags: DIRECT_ONLY,
                gateway_running: false,
                takeover: None,
                use_system_proxy: false,
                list_owned: false,
                previous_system_proxy: None,
            })?,
        )?;

        let mut paused = state.settings.lock().unwrap().clone();
        paused.direct_app_whitelist_enabled = false;
        paused.bypass_edge = true;
        paused.custom_direct_processes.push("Reader.exe".into());
        paused.custom_direct_path_rules.push(r"C:\Reader".into());
        state.save_policy_settings(&paused, false).await?;
        let exes = vec!["wpscloudsvr.exe".into(), "wpsnotify.exe".into()];
        let dirs = vec![r"C:\Users\demo\AppData\Local\Kingsoft\WPS Office".into()];

        state
            .set_background_group_direct(exes.clone(), dirs.clone(), true)
            .await?;

        // 验证重新打开 AppState 后配置持久存在
        drop(state);
        let reloaded = AppState::initialize_at(paths.clone())?;
        let settings = reloaded.settings.lock().unwrap().clone();
        assert!(!settings.bypass_edge);
        assert!(settings.paused_direct_processes.iter().any(|p| p == "Reader.exe"));
        assert!(!settings.custom_direct_processes.iter().any(|p| p == "Reader.exe"));
        assert!(!settings.custom_direct_path_rules.iter().any(|p| p == r"C:\Reader"));
        assert!(settings.direct_app_whitelist_enabled);
        assert!(settings.custom_direct_processes.iter().any(|p| p == "wpscloudsvr.exe"));
        assert!(settings.custom_direct_processes.iter().any(|p| p == "wpsnotify.exe"));
        assert!(settings
            .custom_direct_path_rules
            .iter()
            .any(|d| d.contains("WPS Office")));

        let yaml = synthesize_force_port_takeover_yaml(&ForcePortTakeoverParams {
            grouped: false,            family_routes: Default::default(),
            use_system_proxy: true,
            target_port: 10808,
            target_protocol: "socks5".into(),
            owner_process_name: None,
            physical_interface: Some("WLAN".into()),
            mixed_port: 27897,
            controller_port: 29090,
            controller_secret: "test".into(),
            dns_port: 11053,
            direct_whitelist_processes: settings.active_direct_apps(),
            direct_whitelist_path_rules: reloaded.active_direct_path_rules(&settings),
            bypass_wechat_dns: false,
            bypass_qq_dns: false,
        })?;
        assert!(yaml.contains("PROCESS-NAME,wpscloudsvr.exe,本地宽带"));
        assert!(yaml.contains("PROCESS-PATH-REGEX,"));
        if paths.mihomo_bin.exists() {
            let committed =
                validate_and_commit_runtime_config(&paths.mihomo_bin, &paths.runtime_dir, &yaml)?;
            assert!(committed.exists());
        }

        // 关闭开关并验证全部移出
        reloaded
            .set_background_group_direct(exes, dirs, false)
            .await?;
        let after = reloaded.settings.lock().unwrap().clone();
        assert!(!after.custom_direct_processes.iter().any(|p| p == "wpscloudsvr.exe"));
        assert!(after.custom_direct_path_rules.is_empty());

        drop(reloaded);
        let _ = std::fs::remove_dir_all(data_dir);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn direct_whitelist_master_off_with_path_rules_and_tun_yaml_validates() -> Result<()> {
        let mut paths = test_paths();
        let data_dir = paths.data_dir.clone();
        paths.resources_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        paths.mihomo_bin = paths.resources_dir.join("mihomo.exe");

        let state = AppState::initialize_at(paths.clone())?;
        let mut settings = state.settings.lock().unwrap().clone();
        settings.direct_app_whitelist_enabled = false;
        settings.custom_direct_path_rules = vec![r"C:\Program Files\WorkBuddy".into()];
        assert!(state.active_direct_path_rules(&settings).is_empty());

        settings.direct_app_whitelist_enabled = true;
        settings.custom_direct_processes = vec!["WorkBuddy.exe".into()];
        let active_paths = state.active_direct_path_rules(&settings);
        assert!(active_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(r"C:\Program Files\WorkBuddy")));

        for use_system_proxy in [false, true] {
            let yaml = synthesize_force_port_takeover_yaml(&ForcePortTakeoverParams {
                grouped: false,                family_routes: Default::default(),
                use_system_proxy,
                target_port: 10808,
                target_protocol: "socks5".into(),
                owner_process_name: None,
                physical_interface: Some("WLAN".into()),
                mixed_port: 27897,
                controller_port: 29090,
                controller_secret: "test".into(),
                dns_port: 11053,
                direct_whitelist_processes: settings.active_direct_apps(),
                direct_whitelist_path_rules: active_paths.clone(),
                bypass_wechat_dns: true,
                bypass_qq_dns: true,
            })?;
            assert!(yaml.contains("PROCESS-PATH-REGEX,"));
            if !use_system_proxy {
                assert!(yaml.contains("direct-nameserver:"));
                assert!(yaml.contains("PROCESS-NAME,WorkBuddy.exe,DIRECT"));
            } else {
                assert!(yaml.contains("PROCESS-NAME,WorkBuddy.exe,本地宽带"));
            }
            if paths.mihomo_bin.exists() {
                let committed = validate_and_commit_runtime_config(
                    &paths.mihomo_bin,
                    &paths.runtime_dir,
                    &yaml,
                )?;
                assert!(committed.exists());
            }
        }

        drop(state);
        let _ = std::fs::remove_dir_all(data_dir);
        Ok(())
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "Live Windows test with ProxyEnable=0 and local listening upstream (e.g. 10808)."]
    async fn live_direct_switch_works_when_system_proxy_disabled_and_restores_cleanly() -> Result<()> {
        use std::path::Path;
        struct Restore(sysproxy::SystemProxyState);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = sysproxy::restore_system_proxy(&self.0);
            }
        }

        let mut original = sysproxy::read_system_proxy()?;
        original.flags = Some(sysproxy::connection_flags(None)?);
        let restore = Restore(original.clone());

        let paths = test_paths();
        let data_dir = paths.data_dir.clone();
        let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources");
        std::fs::create_dir_all(&paths.resources_dir)?;
        for file in ["mihomo.exe", "country.mmdb", "geoip.dat", "geosite.dat", "wintun.dll"] {
            std::fs::copy(resources.join(file), paths.resources_dir.join(file))?;
        }

        let state = AppState::initialize_at(paths.clone())?;
        {
            let mut ctrl = state.mihomo.lock().unwrap();
            ctrl.controller_port = pick_free_loopback_port(29090);
        }

        let mut settings = state.settings.lock().unwrap().clone();
        settings.mixed_port = pick_free_loopback_port(27897);
        settings.direct_app_whitelist_enabled = true;
        settings.bypass_edge = false;
        settings.bypass_wechat = false;
        settings.bypass_qq = false;
        settings.bypass_workbuddy = true;
        settings.custom_direct_path_rules = vec![r"C:\Program Files\WorkBuddy".into()];

        state.save_policy_settings(&settings, true).await?;
        state.apply_app_routes().await?;

        let entry = state.active_mixed_port();
        assert!(state.mihomo.lock().unwrap().is_alive());
        let active_proxy = sysproxy::read_system_proxy()?;
        assert!(active_proxy.enabled);
        assert_eq!(sysproxy::local_proxy_port(&active_proxy.server), Some(entry));
        let runtime = std::fs::read_to_string(paths.runtime_yaml_path())?;
        assert!(runtime.contains("PROCESS-NAME,WorkBuddy.exe,本地宽带"));
        assert!(runtime.contains("PROCESS-PATH-REGEX,"));

        // 动态核验真实运行中的 mihomo /version 与 /rules 控制面接口
        let core_ver = state.api_client().get_version().await?;
        assert!(!core_ver.is_empty());
        let (ctrl_port, ctrl_secret) = {
            let ctrl = state.mihomo.lock().unwrap();
            (ctrl.controller_port, ctrl.secret.clone())
        };
        let rules_json: serde_json::Value = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()?
            .get(format!("http://127.0.0.1:{ctrl_port}/rules"))
            .header("Authorization", format!("Bearer {ctrl_secret}"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let rules_arr = rules_json["rules"]
            .as_array()
            .context("mihomo /rules 返回格式异常")?;
        let rules_dump = serde_json::to_string(rules_arr)?;
        assert!(
            rules_dump.to_lowercase().contains("workbuddy.exe"),
            "运行中规则未包含 WorkBuddy.exe: {rules_dump}"
        );
        assert!(
            rules_dump.to_lowercase().contains("workbuddy") && rules_dump.contains("ProcessPathRegex"),
            "运行中规则未包含 ProcessPathRegex: {rules_dump}"
        );

        // 动态核验运行日志 + 崩溃日志合并导出功能（且不泄露数据库）
        state.append_log("实机动态验证：已校验 mihomo /version 与 /rules 生效");
        crate::storage::logs::write_crash_log(
            &paths.data_dir,
            "模拟崩溃记录：dynamic verification test",
        );
        let export_txt = paths.data_dir.join("live-diagnostic-export.txt");
        crate::storage::logs::export(&paths.data_dir, &export_txt)?;
        let exported = std::fs::read_to_string(&export_txt)?;
        assert!(exported.contains("已校验 mihomo /version 与 /rules 生效"));
        assert!(exported.contains("===== 崩溃记录 (startup-error.log) ====="));
        assert!(exported.contains("模拟崩溃记录：dynamic verification test"));
        assert!(!exported.contains("SQLite format 3"));

        println!(
            "live check ON: entry={entry}, server={}, mihomo={core_ver}, live_rules={}, export_bytes={}",
            active_proxy.server,
            rules_arr.len(),
            exported.len()
        );

        // 关闭总开关时即便仍保留 custom_direct_path_rules，也应安全停核并还原宿主机系统代理状态
        settings.direct_app_whitelist_enabled = false;
        state.save_policy_settings(&settings, true).await?;
        assert!(!state.mihomo.lock().unwrap().is_alive());
        assert!(!sysproxy::loopback_listening(entry));

        let restored = sysproxy::read_system_proxy()?;
        assert_eq!(restored.enabled, original.enabled);
        assert_eq!(restored.server, original.server);
        assert_eq!(sysproxy::connection_flags(None)?, original.flags.unwrap());
        println!(
            "live check OFF: enabled={}, server={}",
            restored.enabled, restored.server
        );

        drop(restore);
        drop(state);
        let _ = std::fs::remove_dir_all(data_dir);
        Ok(())
    }

    #[test]
    fn default_proxy_family_routes_do_not_block_direct_list_core_release() -> Result<()> {
        let paths = test_paths();
        let data_dir = paths.data_dir.clone();
        let state = AppState::initialize_at(paths)?;

        // 初始化后默认包含 ChatGPT/Codex、Chrome、Antigravity 走代理；此时关闭全部直连规则不应阻碍 list-owned 核心退出
        let mut settings = state.settings.lock().unwrap().clone();
        assert_eq!(settings.family_routes, crate::models::default_family_routes());
        assert!(state.has_direct_rules(&settings));

        settings.direct_app_whitelist_enabled = false;
        assert!(!state.has_direct_rules(&settings));

        // 即使直连总开关开着，如果所有常用直连项都关掉且只有走代理家族，也必须判定为无直连规则
        settings.direct_app_whitelist_enabled = true;
        settings.bypass_edge = false;
        settings.bypass_wechat = false;
        settings.bypass_qq = false;
        settings.bypass_workbuddy = false;
        settings.family_routes.retain(|_, r| *r != crate::models::FamilyRoute::Direct);
        assert!(!state.has_direct_rules(&settings));

        // 把 WPS 整套家族设为直连时，has_direct_rules 必须识别为有效直连规则
        settings
            .family_routes
            .insert(crate::models::AppFamily::Wps, crate::models::FamilyRoute::Direct);
        assert!(state.has_direct_rules(&settings));

        drop(state);
        let _ = std::fs::remove_dir_all(data_dir);
        Ok(())
    }

    #[tokio::test]
    async fn set_home_tun_guards_direct_missing_sub_and_external_takeover() -> Result<()> {
        let paths = test_paths();
        let data_dir = paths.data_dir.clone();
        let state = AppState::initialize_at(paths)?;

        // 1. 一键直连开启时禁止启动独立 TUN
        let direct_marker = serde_json::json!({
            "flags": 0,
            "gateway_running": false,
            "takeover": null,
            "use_system_proxy": false,
            "list_owned": false,
            "previous_system_proxy": null
        });
        state.db.set_meta_value(DIRECT_BACKUP_KEY, &direct_marker.to_string())?;
        let err = state.set_home_tun(true).await.unwrap_err().to_string();
        assert!(err.contains("一键直连"), "应提示先关闭一键直连：{err}");
        state.db.set_meta_value(DIRECT_BACKUP_KEY, "")?;

        // 2. 外部端口（非 list_owned）接管开启时拒绝冲突启动
        {
            let mut ft = state.force_takeover.lock().unwrap();
            ft.enabled = true;
            ft.target_kind = "external_port".into();
        }
        let err = state.set_home_tun(true).await.unwrap_err().to_string();
        assert!(err.contains("外部端口分流"), "应提示先关闭外部端口分流：{err}");
        {
            let mut ft = state.force_takeover.lock().unwrap();
            ft.enabled = false;
            ft.target_kind = "app_groups".into();
        }

        // 3. 在满足权限且无外部 TUN 冲突时，无可用订阅必须明确拦截
        if state.is_admin && LocalNetMonitor::detect_conflict_tun_adapter().is_none() {
            let err = state.set_home_tun(true).await.unwrap_err().to_string();
            assert!(err.contains("选定订阅"), "缺少订阅时应拦截启动：{err}");
        }

        // 4. 独立 TUN 未开启时传 false 应幂等成功
        state.set_home_tun(false).await?;

        drop(state);
        let _ = std::fs::remove_dir_all(data_dir);
        Ok(())
    }
}
