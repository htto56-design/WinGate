use serde::{Deserialize, Serialize};

/// 工作模式（智能分流 / 全部加速 / 暂停直连）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GatewayMode {
    Smart,
    Global,
    Direct,
}

impl Default for GatewayMode {
    fn default() -> Self {
        Self::Smart
    }
}

impl GatewayMode {
    pub fn to_mihomo_mode(self) -> &'static str {
        match self {
            GatewayMode::Smart => "rule",
            GatewayMode::Global => "global",
            GatewayMode::Direct => "direct",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GatewayMode::Smart => "smart",
            GatewayMode::Global => "global",
            GatewayMode::Direct => "direct",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "global" => GatewayMode::Global,
            "direct" => GatewayMode::Direct,
            _ => GatewayMode::Smart,
        }
    }
}

/// 加速核心运行状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoreStatus {
    Running,
    Paused,
    Starting,
    Error,
}

impl Default for CoreStatus {
    fn default() -> Self {
        Self::Paused
    }
}

/// 界面浅/深色主题设置
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppFamily {
    Openai,
    Chrome,
    Antigravity,
    Wps,
    Edge,
    Wechat,
    Qq,
    Workbuddy,
    Doubao,
    Doubaowork,
    Qoder,
    #[serde(untagged)]
    Program(#[serde(deserialize_with = "read_executable_name")] String),
}

fn read_executable_name<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?.to_lowercase();
    if name.len() <= 4 || !name.ends_with(".exe") || crate::config::synthesizer::sanitize_process_name(&name) != name {
        return Err(serde::de::Error::custom("请输入有效的 EXE 文件名"));
    }
    Ok(name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FamilyRoute { Direct, Proxy }

pub type FamilyRoutes = std::collections::BTreeMap<AppFamily, FamilyRoute>;

/// 默认核心软件家族路由：ChatGPT/Codex、Chrome、Antigravity 走代理；豆包、豆包工作、Qoder 默认本地直连
pub fn default_family_routes() -> FamilyRoutes {
    [
        (AppFamily::Openai, FamilyRoute::Proxy),
        (AppFamily::Chrome, FamilyRoute::Proxy),
        (AppFamily::Antigravity, FamilyRoute::Proxy),
        (AppFamily::Doubao, FamilyRoute::Direct),
        (AppFamily::Doubaowork, FamilyRoute::Direct),
        (AppFamily::Qoder, FamilyRoute::Direct),
    ]
    .into_iter()
    .collect()
}

/// 用户偏好设置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    /// 开机自动启动并静默运行在托盘（默认开启）
    #[serde(default = "default_true")]
    pub auto_start: bool,
    /// 关闭主窗口时缩小到右下角托盘（默认开启）
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default = "default_mixed_port")]
    pub mixed_port: u16,
    #[serde(default = "default_true")]
    pub auto_update_subscriptions: bool,
    /// 未开启代理时是否继续统计本机流量与历史记录（默认开启）
    #[serde(default = "default_true")]
    pub monitor_local_when_paused: bool,
    /// 应用直连白名单总开关：强制选定软件不走任何代理、始终走本地物理网卡直连（默认开启）
    #[serde(default = "default_true")]
    pub direct_app_whitelist_enabled: bool,
    /// 微信直连白名单（含 WeChat.exe / Weixin.exe / 小程序等）
    #[serde(default = "default_true")]
    pub bypass_wechat: bool,
    /// QQ 直连白名单（含 QQ.exe / QQNT.exe / TIM.exe 等）
    #[serde(default = "default_true")]
    pub bypass_qq: bool,
    #[serde(default = "default_true")]
    pub bypass_edge: bool,
    /// WorkBuddy 直连白名单（含主程序、沙盒及专属运行目录）
    #[serde(default = "default_true")]
    pub bypass_workbuddy: bool,
    /// 后台管理开启的额外本地直连程序文件名列表
    #[serde(default)]
    pub custom_direct_processes: Vec<String>,
    /// 用户/后台管理开启的目录路径直连规则（用于连带放行衍生子进程，如 .workbuddy 目录）
    #[serde(default)]
    pub custom_direct_path_rules: Vec<String>,
    #[serde(default)]
    pub paused_direct_processes: Vec<String>,
    #[serde(default = "default_family_routes")]
    pub family_routes: FamilyRoutes,
}

fn default_true() -> bool {
    true
}

fn default_mixed_port() -> u16 {
    7897
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_start: true,
            minimize_to_tray: true,
            theme: ThemeMode::System,
            mixed_port: 7897,
            auto_update_subscriptions: true,
            monitor_local_when_paused: true,
            direct_app_whitelist_enabled: true,
            bypass_wechat: true,
            bypass_qq: true,
            bypass_edge: true,
            bypass_workbuddy: true,
            custom_direct_processes: Vec::new(),
            custom_direct_path_rules: Vec::new(),
            paused_direct_processes: Vec::new(),
            family_routes: default_family_routes(),
        }
    }
}

/// 订阅记录元数据（原始配置只读存储在 data/subscriptions/ 目录中）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionItem {
    pub id: String,
    pub name: String,
    pub url: String,
    pub updated_at: i64,
    pub auto_update: bool,
    pub upload_bytes: Option<u64>,
    pub download_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub expire_timestamp: Option<i64>,
    pub node_count: usize,
    pub is_active: bool,
    pub last_error: Option<String>,
}

/// 地区线路节点信息
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyNode {
    pub name: String,
    pub protocol: String,
    pub region_code: String,
    pub region_name: String,
    pub flag: String,
    pub latency_ms: Option<u32>,
    pub tested: bool,
    pub alive: bool,
}

/// 生活场景快捷分流绑定
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneBinding {
    pub scene_id: String,
    pub label: String,
    pub description: String,
    pub group_name: String,
    pub selected: String,
    pub options: Vec<String>,
}

/// 线路与场景总览
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyOverview {
    pub primary_group: String,
    pub selected_node: String,
    pub selected_latency_ms: Option<u32>,
    pub scenes: Vec<SceneBinding>,
    pub nodes: Vec<ProxyNode>,
}

/// 用户个人网站直连/加速规则
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonalRule {
    pub id: String,
    pub domain: String,
    /// "direct" 表示国内直连，"proxy" 表示强制加速
    pub action: String,
    pub created_at: i64,
}

/// 实时网速历史采样点
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedSample {
    pub timestamp: i64,
    pub proxy_bps: u64,
    pub direct_bps: u64,
    pub down_bps: u64,
    pub up_bps: u64,
}

/// 最近访问的网站/服务记录
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentDomainHit {
    pub domain: String,
    pub friendly_name: String,
    pub route_kind: String,
    pub node_name: String,
    pub last_seen: i64,
    pub slow_or_failed: bool,
}

/// 本机网卡实时流量统计
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAdapterStat {
    pub id: String,
    pub name: String,
    pub description: String,
    pub adapter_type: String,
    pub link_speed_mbps: u64,
    pub down_bps: u64,
    pub up_bps: u64,
    pub total_in_bytes: u64,
    pub total_out_bytes: u64,
    pub is_primary: bool,
}

/// 本机联网应用实时流量统计
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessTrafficStat {
    pub pid: u32,
    pub name: String,
    pub display_name: String,
    pub exe_path: String,
    pub down_bps: u64,
    pub up_bps: u64,
    pub session_bytes: u64,
    pub tcp_connections: usize,
    pub udp_endpoints: usize,
    pub remote_targets: Vec<String>,
    pub channels: Vec<String>,
    pub services: Vec<String>,
}

/// 近 30 天每日累计流量记录（自动保存在 SQLite 历史记录中）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyTrafficPoint {
    pub date_key: String,
    pub label: String,
    pub upload_bytes: u64,
    pub download_bytes: u64,
    pub total_bytes: u64,
}

/// 近期诊断日志与报错/崩溃摘要（用于在「流量明细」及「软件设置」展示并导出）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticLogsSnapshot {
    pub log_path: String,
    pub crash_log_path: String,
    pub total_lines: usize,
    pub error_count: usize,
    pub crash_count: usize,
    pub recent_errors: Vec<String>,
    pub recent_lines: Vec<String>,
    pub crash_lines: Vec<String>,
}

/// 流量通道汇总
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSummary {
    pub channel_id: String,
    pub label: String,
    pub detail: String,
    pub down_bps: u64,
    pub up_bps: u64,
    pub total_bps: u64,
    pub connections: usize,
    pub process_count: usize,
}

/// 实时活跃流量明细
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFlowItem {
    pub id: String,
    pub pid: u32,
    pub process_name: String,
    pub display_name: String,
    pub exe_path: String,
    pub local_port: u16,
    pub remote_ip: String,
    pub remote_port: u16,
    pub remote_target: String,
    pub resolved_domain: String,
    pub service_label: String,
    pub remote_country: String,
    pub remote_flag: String,
    pub channel_id: String,
    pub channel_label: String,
    pub exit_label: String,
    pub matched_rule: String,
    pub down_bps: u64,
    pub up_bps: u64,
    pub session_bytes: u64,
}

/// 本机开放监听端口与使用情况审计
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenPortInfo {
    pub protocol: String,
    pub port: u16,
    pub bind_address: String,
    pub scope: String,
    pub pid: u32,
    pub process_name: String,
    pub display_name: String,
    pub exe_path: String,
    pub active_peers: usize,
    pub in_use: bool,
    pub service_hint: String,
    pub risk_level: String,
    pub risk_reason: String,
}

/// 出口 IP 与地理位置信息
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpGeoInfo {
    pub reachable: bool,
    pub ip: String,
    pub country: String,
    pub country_code: String,
    pub flag: String,
    pub region: String,
    pub city: String,
    pub isp: String,
    pub source: String,
    pub detail: String,
}

/// 域名解析出口检测结果
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsLeakInfo {
    pub checked: bool,
    pub resolver_ip: String,
    pub resolver_location: String,
    pub status: String,
    pub summary: String,
}

/// 当前网络环境、IP 出口位置与隐私泄露检测报告
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkEnvironmentReport {
    pub checked_at: i64,
    pub route_mode_summary: String,
    pub detected_system_proxy: Option<String>,
    pub detected_proxy_process: Option<String>,
    pub domestic_ip: IpGeoInfo,
    pub effective_ip: IpGeoInfo,
    pub cloudflare_country: Option<String>,
    pub cloudflare_ip: Option<String>,
    pub dns_leak: DnsLeakInfo,
    pub total_port_count: usize,
    pub exposed_port_count: usize,
    pub in_use_port_count: usize,
    pub high_risk_port_count: usize,
}

/// 首页实时分流看板单项软件摘要（明确区分走代理 vs 走本地直连）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteAppSummary {
    pub name: String,
    pub display_name: String,
    pub down_bps: u64,
    pub up_bps: u64,
    pub connections: usize,
    pub via_label: String,
}

/// 实时遥测快照
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetrySnapshot {
    pub app_routes: std::collections::BTreeMap<String, AppRouteCounts>,
    pub app_entry_lost: bool,
    /// 检测到的外部虚拟接管网卡名称（如 singbox_tun），用于在软件直连检测时如实提示用户
    #[serde(default)]
    pub conflict_tun_name: Option<String>,
    /// 外部虚拟接管网卡所属软件的直白说明（如「v2rayN 的虚拟网卡（singbox_tun）」）
    #[serde(default)]
    pub conflict_tun_owner: Option<String>,
    /// WinGate 自身创建的虚拟网卡（WinGateTakeover）是否处于活动状态
    #[serde(default)]
    pub wingate_tun_active: bool,
    /// 当前检测到的上游代理软件与端口说明（如「v2rayN（127.0.0.1:10808）」）
    #[serde(default)]
    pub upstream_proxy_label: Option<String>,
    #[serde(default)]
    pub upstream_proxy_port: Option<u16>,
    #[serde(default)]
    pub system_proxy_enabled: bool,
    #[serde(default)]
    pub system_proxy_server: String,
    pub down_bps: u64,
    pub up_bps: u64,
    pub proxy_bps: u64,
    pub direct_bps: u64,
    #[serde(default)]
    pub proxy_down_bps: u64,
    #[serde(default)]
    pub proxy_up_bps: u64,
    #[serde(default)]
    pub direct_down_bps: u64,
    #[serde(default)]
    pub direct_up_bps: u64,
    #[serde(default)]
    pub proxy_apps: Vec<RouteAppSummary>,
    #[serde(default)]
    pub direct_apps: Vec<RouteAppSummary>,
    pub today_total_bytes: u64,
    pub today_down_bytes: u64,
    pub today_up_bytes: u64,
    pub active_connections: usize,
    pub active_adapter_name: String,
    pub monitoring_local: bool,
    pub history: Vec<SpeedSample>,
    pub recent_domains: Vec<RecentDomainHit>,
    pub adapters: Vec<NetworkAdapterStat>,
    pub top_processes: Vec<ProcessTrafficStat>,
    pub daily_history: Vec<DailyTrafficPoint>,
    pub channels: Vec<ChannelSummary>,
    pub live_flows: Vec<LiveFlowItem>,
    pub open_ports: Vec<OpenPortInfo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRouteCounts {
    pub broadband: usize,
    pub direct: usize,
    pub proxy: usize,
    #[serde(default)]
    pub bypassed_by_tun: usize,
}

/// 单个后台进程实时详情
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundProcessItem {
    pub start_token: String,
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub display_name: String,
    pub exe_path: String,
    pub memory_bytes: u64,
    pub has_window: bool,
    pub down_bps: u64,
    pub up_bps: u64,
    pub active_connections: usize,
    pub direct_routed: bool,
}

/// 智能聚合后的后台软件/服务家族分组
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundProcessGroup {
    pub group_id: String,
    pub title: String,
    pub reason: String,
    /// "unimportant"（可放心清理/不重要延伸后台） | "normal"（日常使用中软件） | "protected"（系统与代理核心）
    pub importance: String,
    pub can_terminate: bool,
    pub has_visible_window: bool,
    pub process_count: usize,
    pub total_memory_bytes: u64,
    pub down_bps: u64,
    pub up_bps: u64,
    pub active_connections: usize,
    pub exe_names: Vec<String>,
    pub path_rules: Vec<String>,
    pub pids: Vec<u32>,
    pub direct_enabled: bool,
    pub direct_partial: bool,
    pub route_broadband: usize,
    pub route_direct: usize,
    pub route_proxy: usize,
    pub route_bypassed_by_tun: usize,
    pub processes: Vec<BackgroundProcessItem>,
}

/// 后台进程实时扫描报告
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundScanReport {
    pub scanned_at: i64,
    pub total_process_count: usize,
    pub unimportant_group_count: usize,
    pub unimportant_process_count: usize,
    pub unimportant_memory_bytes: u64,
    pub groups: Vec<BackgroundProcessGroup>,
}

/// 一键退出进程后的动态二次复检结果
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminateGroupResult {
    pub requested_count: usize,
    pub terminated_count: usize,
    pub skipped_protected_count: usize,
    pub remaining_pids: Vec<u32>,
    pub remaining_names: Vec<String>,
    pub all_exited: bool,
    pub summary: String,
    pub updated_scan: BackgroundScanReport,
}

/// 一键彻底卸载微软小组件（Windows Web Experience Pack 等）的执行反馈
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetsUninstallResult {
    pub removed_packages: Vec<String>,
    pub terminated_count: usize,
    pub all_clean: bool,
    pub summary: String,
    pub updated_scan: BackgroundScanReport,
}

/// 核心状态快照
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewaySnapshot {
    pub recovery_notice: Option<String>,
    pub direct_mode: bool,
    pub status: CoreStatus,
    pub enabled: bool,
    pub mode: GatewayMode,
    pub active_subscription_id: Option<String>,
    pub active_node_name: String,
    pub active_node_latency_ms: Option<u32>,
    pub mixed_port: u16,
    pub core_version: String,
    pub last_error: Option<String>,
    pub unclean_exit_detected: bool,
    /// 当前是否以管理员权限运行（用于确保虚拟网卡与每连接流量统计权限完整）
    pub is_admin: bool,
}

/// 单步急救执行反馈
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RescueStepResult {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

/// 一键网络恢复报告
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RescueReport {
    pub success: bool,
    pub summary: String,
    pub steps: Vec<RescueStepResult>,
}

/// 连通性体检单项结果
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckItem {
    pub name: String,
    pub category: String,
    pub reachable: bool,
    pub latency_ms: Option<u32>,
    pub detail: String,
}

/// 连通性体检综合诊断报告
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthCheckReport {
    pub diagnosis_level: String,
    pub diagnosis_title: String,
    pub diagnosis_detail: String,
    pub items: Vec<HealthCheckItem>,
}

/// 自动识别到的本机代理监听端口
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedProxyPort {
    pub port: u16,
    pub process_name: String,
    pub display_name: String,
    pub protocol_hint: String,
}

/// 全局强制接管运行状态
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForceTakeoverStatus {
    pub enabled: bool,
    pub target_kind: String,
    pub target_port: u16,
    pub target_protocol: String,
    pub target_label: String,
    pub adapter_name: String,
    pub physical_interface: String,
    pub detected_ports: Vec<DetectedProxyPort>,
    pub conflict_adapter: Option<String>,
    #[serde(default)]
    pub wingate_tun_active: bool,
    #[serde(default)]
    pub conflict_adapter_owner: Option<String>,
}

impl Default for ForceTakeoverStatus {
    fn default() -> Self {
        Self {
            enabled: false,
            target_kind: "app_groups".into(),
            target_port: 10808,
            target_protocol: "auto".into(),
            target_label: "未开启".into(),
            adapter_name: "WinGateTakeover".into(),
            physical_interface: String::new(),
            detected_ports: Vec::new(),
            conflict_adapter: None,
            wingate_tun_active: false,
            conflict_adapter_owner: None,
        }
    }
}

/// 前端启动时一次性拉取的完整初始状态
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapPayload {
    pub gateway: GatewaySnapshot,
    pub settings: AppSettings,
    pub subscriptions: Vec<SubscriptionItem>,
    pub proxies: ProxyOverview,
    pub rules: Vec<PersonalRule>,
    pub telemetry: TelemetrySnapshot,
    pub force_takeover: ForceTakeoverStatus,
}
