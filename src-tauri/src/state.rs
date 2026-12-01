use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Local;

use crate::config::synthesizer::{
    collect_direct_whitelist_processes, ensure_geo_files, synthesize_force_port_takeover_yaml,
    synthesize_runtime_yaml, validate_and_commit_runtime_config, ForcePortTakeoverParams,
    SynthesisParams, AUTO_FASTEST_GROUP,
};
use crate::core::mihomo::{pick_free_loopback_port, MihomoApiClient, MihomoController};
use crate::models::{
    AppSettings, BootstrapPayload, CoreStatus, ForceTakeoverStatus, GatewayMode, GatewaySnapshot,
    ProxyOverview, RescueReport, RescueStepResult, SpeedSample, TelemetrySnapshot,
};
use crate::storage::db::Database;
use crate::windows::geo::{DnsCacheIndex, OfflineGeoReader};
use crate::windows::netmon::LocalNetMonitor;
use crate::windows::{autostart, rescue, sysproxy};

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
    fn active_direct_apps(&self) -> Vec<String> {
        collect_direct_whitelist_processes(self.direct_app_whitelist_enabled, self.bypass_wechat,
            self.bypass_qq, self.bypass_edge, &self.custom_direct_processes)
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
    pub op_lock: tokio::sync::Mutex<()>,
}

/// 向 data/wingate.log 追加一行带时间戳的运行日志（Release 模式无控制台，靠它排查问题）
pub fn write_log_line(data_dir: &std::path::Path, msg: &str) {
    use std::io::Write;
    let path = data_dir.join("wingate.log");
    // 超过 512KB 自动清空，防止日志无限变大
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 512 * 1024 {
            let _ = std::fs::write(&path, "");
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {}", Local::now().format("%Y-%m-%d %H:%M:%S%.3f"), msg);
    }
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

        // 每次启动重置运行日志，保持文件极小
        let _ = std::fs::write(paths.data_dir.join("wingate.log"), "");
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
        let daily_history = db.get_recent_daily_traffic(7).unwrap_or_default();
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

        Ok(SynthesisParams {
            mixed_port: settings.mixed_port,
            mode,
            controller_port,
            controller_secret,
            personal_rules,
            force_tun,
            physical_interface,
            dns_port: pick_free_loopback_port(1053),
            direct_whitelist_processes,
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
            api.reload_config(&committed_path).await?;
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
        let _ = self.sync_live_proxies_from_core().await;
        Ok(())
    }

    pub async fn try_restart_core_locked(&self) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        if !*self.enabled.lock().unwrap() {
            return Ok(());
        }
        let runtime_yaml = self.paths.runtime_yaml_path();
        if !runtime_yaml.exists() {
            return Ok(());
        }
        {
            let mut ctrl = self.mihomo.lock().unwrap();
            ctrl.spawn_process(&self.paths.mihomo_bin, &self.paths.runtime_dir, &runtime_yaml)?;
        }
        let api = self.api_client();
        api.wait_until_ready(Duration::from_secs(4)).await?;
        *self.status.lock().unwrap() = CoreStatus::Running;
        *self.last_error.lock().unwrap() = None;
        Ok(())
    }

    pub async fn stop_gateway(&self) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
        self.stop_gateway_inner(true)?;
        Ok(())
    }

    fn stop_gateway_inner(&self, restore_proxy: bool) -> Result<()> {
        let was_enabled = *self.enabled.lock().unwrap();
        let was_takeover = self.force_takeover.lock().unwrap().enabled;
        if restore_proxy && (was_enabled || was_takeover) {
            let previous = self.saved_sysproxy_before_takeover.lock().unwrap().clone();
            let managed_tun = was_takeover && self.app_proxy_entry().is_none();
            sysproxy::restore_on_stop(previous, self.active_mixed_port(), managed_tun)?;
        }
        self.mihomo.lock().unwrap().stop_process();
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
        Ok(())
    }

    async fn probe_local_proxy_port(port: u16, requested_proto: &str) -> Result<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpStream;

        let addr = format!("127.0.0.1:{}", port);
        let mut stream = tokio::time::timeout(Duration::from_millis(600), TcpStream::connect(&addr))
            .await
            .map_err(|_| {
                anyhow!(
                    "本地端口 {} 连接超时，请先确认对应的代理软件已经打开",
                    port
                )
            })?
            .map_err(|_| {
                anyhow!(
                    "本地端口 {} 当前未启动，请先打开对应的代理软件",
                    port
                )
            })?;

        if requested_proto.eq_ignore_ascii_case("http") {
            return Ok("http".into());
        }
        if requested_proto.eq_ignore_ascii_case("socks5") {
            return Ok("socks5".into());
        }

        if stream.write_all(&[0x05, 0x01, 0x00]).await.is_ok() {
            let mut resp = [0u8; 2];
            if let Ok(Ok(2)) =
                tokio::time::timeout(Duration::from_millis(350), stream.read_exact(&mut resp)).await
            {
                if resp[0] == 0x05 && resp[1] == 0x00 {
                    return Ok("socks5".into());
                }
            }
        }
        Ok("http".into())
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
        let cached_iface = self.telemetry.lock().unwrap().active_adapter_name.clone();
        let physical_interface = if !cached_iface.is_empty() {
            cached_iface
        } else {
            LocalNetMonitor::detect_primary_physical_adapter()
        };

        let mut ft = self.force_takeover.lock().unwrap();
        ft.detected_ports = detected_ports.clone();
        ft.conflict_adapter = conflict_adapter;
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

    /// 一键开启或关闭「全局网络接管」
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
        self.db.set_meta_value(RESUME_APP_ROUTES, "")?;
        self.start_takeover_locked(target_kind, target_port, target_protocol, ExternalMode::Automatic).await
    }

    pub fn app_proxy_entry(&self) -> Option<(u16, u16)> {
        self.active_external_takeover.lock().unwrap().as_ref().filter(|ctx| ctx.use_system_proxy)
            .map(|ctx| (ctx.mixed_port, ctx.target_port))
    }

    fn list_owns_core(&self) -> bool {
        self.active_external_takeover.lock().unwrap().as_ref().is_some_and(|ctx| ctx.list_owned)
    }

    // Called with op_lock held; persist first so a database failure can't tear down a working session.
    pub async fn save_policy_settings(&self, settings: &AppSettings, reload: bool) -> Result<()> {
        self.db.save_settings(settings)?;
        let previous = std::mem::replace(&mut *self.settings.lock().unwrap(), settings.clone());
        if !reload { return Ok(()); }
        let names = |s: &AppSettings| s.active_direct_apps().into_iter().map(|n| n.to_lowercase()).collect::<std::collections::HashSet<_>>();
        let changed = (previous.mixed_port == settings.mixed_port)
            .then(|| names(&previous).symmetric_difference(&names(settings)).cloned().collect());
        let result = if self.list_owns_core() && settings.active_direct_apps().is_empty() {
            self.stop_gateway_inner(true)
        } else {
            self.apply_runtime_policy_change(changed.as_ref()).await
        };
        if let Err(err) = result {
            *self.settings.lock().unwrap() = previous.clone();
            self.db.save_settings(&previous).context("写回原设置失败")?;
            self.apply_runtime_policy_change(changed.as_ref()).await.context("恢复原分流规则失败")?;
            return Err(err);
        }
        Ok(())
    }

    pub async fn apply_app_routes(&self) -> Result<()> {
        let _guard = self.op_lock.lock().await;
        self.ensure_proxy_allowed()?;
        anyhow::ensure!(!self.settings.lock().unwrap().active_direct_apps().is_empty(), "请先选择要走本地网络的软件");
        if let Some((entry, _)) = self.app_proxy_entry() {
            let current = sysproxy::read_system_proxy()?;
            if !current.enabled || sysproxy::local_proxy_port(&current.server) != Some(entry)
                || sysproxy::connection_flags(None)? & 15 != 3 {
                sysproxy::claim_app_proxy(entry)?;
            }
        } else if !*self.enabled.lock().unwrap() {
            let proxy = sysproxy::read_system_proxy()?;
            let port = proxy.enabled.then(|| sysproxy::local_proxy_port(&proxy.server)).flatten()
                .context("未检测到唯一的本机系统代理，请在「电脑代理」选择来源并开启")?;
            self.start_takeover_locked(Some("external_port".into()), Some(port), Some("auto".into()), ExternalMode::AppList).await?;
        }
        if let Some(context) = self.active_external_takeover.lock().unwrap().as_ref().filter(|ctx| ctx.list_owned) {
            self.db.set_meta_value(RESUME_APP_ROUTES, &context.target_port.to_string())?;
        }
        Ok(())
    }

    pub fn repair_app_entry_if_replaced(&self) -> Result<()> {
        let Ok(_guard) = self.op_lock.try_lock() else { return Ok(()); };
        if self.is_explicit_exit() || !*self.enabled.lock().unwrap()
            || !self.settings.lock().unwrap().direct_app_whitelist_enabled { return Ok(()); }
        let Some((entry, upstream)) = self.app_proxy_entry() else { return Ok(()); };
        let proxy = sysproxy::read_system_proxy()?;
        // Only recover the exact upstream this session attached to; a new VPN or proxy needs a fresh choice.
        if proxy.enabled && sysproxy::local_proxy_port(&proxy.server) == Some(upstream) {
            sysproxy::claim_app_proxy(entry)?;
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
        if settings.active_direct_apps().is_empty() { return Ok(false); }
        // A fresh install has preset defaults too. Only migrate a list already saved on disk.
        if previous.is_none() && self.db.get_meta_value("bypass_edge")?.is_none() { return Ok(false); }
        let proxy = sysproxy::read_system_proxy()?;
        let current = proxy.enabled.then(|| sysproxy::local_proxy_port(&proxy.server)).flatten();
        let Some(port) = app_resume_port(previous.as_deref(), current) else { return Ok(false); };
        self.start_takeover_locked(Some("external_port".into()), Some(port), Some("auto".into()), ExternalMode::AppList).await?;
        self.db.set_meta_value(RESUME_APP_ROUTES, &port.to_string())?;
        self.append_log(&format!("已恢复软件直连名单：Windows 入口 {}，原代理端口 {port}", self.active_mixed_port()));
        Ok(true)
    }

    async fn start_takeover_locked(
        &self, target_kind: Option<String>, target_port: Option<u16>, target_protocol: Option<String>, external_mode: ExternalMode,
    ) -> Result<ForceTakeoverStatus> {
        let kind = target_kind.unwrap_or_else(|| self.force_takeover.lock().unwrap().target_kind.clone());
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
            *self.mode.lock().unwrap() = GatewayMode::Global;
            let _ = self.db.set_meta_value("gateway_mode", "global");

            if let Err(err) = self.rebuild_and_apply_config(None).await {
                self.force_takeover.lock().unwrap().enabled = false;
                *self.status.lock().unwrap() = CoreStatus::Error;
                *self.last_error.lock().unwrap() = Some(err.to_string());
                return Err(err);
            }

            let runtime_yaml = self.paths.runtime_yaml_path();
            self.mihomo.lock().unwrap().spawn_process(
                &self.paths.mihomo_bin,
                &self.paths.runtime_dir,
                &runtime_yaml,
            )?;

            let api = self.api_client();
            if let Err(err) = api.wait_until_ready(Duration::from_secs(6)).await {
                self.mihomo.lock().unwrap().stop_process();
                self.force_takeover.lock().unwrap().enabled = false;
                *self.status.lock().unwrap() = CoreStatus::Error;
                *self.last_error.lock().unwrap() = Some(err.to_string());
                return Err(err);
            }
            *self.active_external_takeover.lock().unwrap() = None;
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
            if port == mixed_port && !use_system_proxy {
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

            let yaml = synthesize_force_port_takeover_yaml(&ForcePortTakeoverParams {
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

            let api = self.api_client();
            match api.wait_until_ready(Duration::from_secs(6)).await {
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
                ft.target_kind = "external_port".into();
                ft.target_port = port;
                ft.target_protocol = detected_proto.clone();
                ft.physical_interface = physical_iface;
                ft.target_label = if use_system_proxy {
                    format!("系统代理分流 · {owner_display}（端口 {port}）")
                } else { format!("转发至 {owner_display}（端口 {port}）") };
            }
        }

        // 外部 TUN 保持运行。让遵循系统代理的软件先经过 WinGate，名单按物理网卡直出。
        *self.saved_sysproxy_before_takeover.lock().unwrap() = Some(original_proxy);
        let proxy_change = if use_system_proxy {
            let entry = self.active_external_takeover.lock().unwrap().as_ref().unwrap().mixed_port;
            sysproxy::claim_app_proxy(entry)
        } else {
            sysproxy::connection_flags(Some(DIRECT_ONLY)).map(|_| ())
        };
        if let Err(err) = proxy_change {
            self.stop_gateway_inner(true)?;
            return Err(err.context("切换 Windows 代理入口失败"));
        }

        let _ = rescue::flush_system_dns();
        self.write_sentinel();
        *self.enabled.lock().unwrap() = true;
        *self.status.lock().unwrap() = CoreStatus::Running;
        Ok(self.force_takeover_snapshot())
    }

    /// 运行中修改白名单或端口时实时热重载
    // 调用方在保存设置、重载与回滚期间持有 op_lock。
    async fn apply_runtime_policy_change(&self, changed: Option<&std::collections::HashSet<String>>) -> Result<()> {

        let is_running = *self.enabled.lock().unwrap() && self.mihomo.lock().unwrap().is_alive();
        let ext_ctx = {
            let ft = self.force_takeover.lock().unwrap();
            if ft.enabled && ft.target_kind == "external_port" {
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
                let yaml = synthesize_force_port_takeover_yaml(&ForcePortTakeoverParams {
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
                if api.reload_config(&runtime_yaml).await.is_err() {
                    self.mihomo.lock().unwrap().spawn_process(
                        &self.paths.mihomo_bin,
                        &self.paths.runtime_dir,
                        &runtime_yaml,
                    )?;
                    api.wait_until_ready(Duration::from_secs(5)).await?;
                }
                api.reconnect_changed_apps(changed).await?;
                let _ = rescue::flush_system_dns();
                return Ok(());
            }

            if self.read_active_raw_subscription()?.is_some() {
                self.rebuild_and_apply_config(None).await?;
                let api = self.api_client();
                api.reconnect_changed_apps(changed).await?;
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
                if backup.list_owned && self.settings.lock().unwrap().active_direct_apps().is_empty() {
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
                    ft.enabled && ft.target_kind == "external_port"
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
        // Drop every snapshot guard before querying other parts of the state.
        let settings = self.settings.lock().unwrap().clone();
        let proxies = self.proxies.lock().unwrap().clone();
        let telemetry = self.telemetry.lock().unwrap().clone();
        Ok(BootstrapPayload {
            gateway: self.gateway_snapshot(),
            settings,
            subscriptions: self.db.list_subscriptions()?,
            proxies,
            rules: self.db.list_personal_rules()?,
            telemetry,
            force_takeover: self.force_takeover_snapshot(),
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
}
