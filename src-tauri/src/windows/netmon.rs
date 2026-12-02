use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::time::Instant;

use crate::core::telemetry::friendly_service_name;
use crate::models::{
    ChannelSummary, DetectedProxyPort, LiveFlowItem, NetworkAdapterStat, OpenPortInfo,
    ProcessTrafficStat, RouteAppSummary,
};
use crate::windows::geo::{DnsCacheIndex, OfflineGeoReader};

/// 通道归因上下文（帮助精确标注每条流量所走的网络、出口节点或具体代理程序名）
#[derive(Debug, Clone, Default)]
pub struct ChannelContext {
    pub wingate_enabled: bool,
    pub wingate_port: u16,
    pub wingate_node_name: String,
    pub external_proxy_port: Option<u16>,
    /// 当本机存在外部软件虚拟接管网卡（如 singbox_tun）时记录其名称，用于准确归因
    pub external_tun_adapter: Option<String>,
    /// 外部虚拟接管网卡当前分配的 IPv4 地址集合（如 172.18.0.1），用于精准区分经外部 TUN 与经物理网卡的连接
    pub external_tun_ips: Vec<Ipv4Addr>,
    pub external_exit_location: String,
    pub domestic_exit_location: String,
    pub active_adapter_name: String,
    /// 当前生效的直连白名单程序名（小写）
    pub direct_apps: HashSet<String>,
    /// 当前生效的直连目录前缀（小写，反斜杠规范化）
    pub direct_path_prefixes: Vec<String>,
    /// mihomo 实时连接表中已确认走「本地宽带 / DIRECT」的程序名（小写）
    pub wingate_direct_exes_live: HashSet<String>,
}

impl ChannelContext {
    pub fn is_routed_direct_by_wingate(&self, lower_exe: &str, exe_path: &str) -> bool {
        if self.wingate_direct_exes_live.contains(lower_exe) || self.direct_apps.contains(lower_exe)
        {
            return true;
        }
        let lp = exe_path.trim().to_lowercase().replace('/', "\\");
        !lp.is_empty()
            && self
                .direct_path_prefixes
                .iter()
                .any(|prefix| lp == *prefix || lp.starts_with(&format!("{}\\", prefix)))
    }
}

/// 单次本机全流量、精细流向归因与开放端口采样快照
#[derive(Debug, Clone, Default)]
pub struct LocalTrafficSample {
    pub total_down_bps: u64,
    pub total_up_bps: u64,
    /// 外部虚拟网卡（如 singbox_tun）本周期实时下载/上传速率，用于精确剥离代理与本地直连流量
    pub ext_tun_down_bps: u64,
    pub ext_tun_up_bps: u64,
    /// 本次采样周期内新增的真实下载/上传总字节数（用于精确累加今日历史流量）
    pub delta_down_bytes: u64,
    pub delta_up_bytes: u64,
    pub active_adapter_name: String,
    pub active_connections: usize,
    pub adapters: Vec<NetworkAdapterStat>,
    pub processes: Vec<ProcessTrafficStat>,
    pub channels: Vec<ChannelSummary>,
    pub live_flows: Vec<LiveFlowItem>,
    pub open_ports: Vec<OpenPortInfo>,
    pub proxy_apps: Vec<RouteAppSummary>,
    pub direct_apps: Vec<RouteAppSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TcpConnKey {
    local_addr: u32,
    local_port: u32,
    remote_addr: u32,
    remote_port: u32,
}

/// Windows 本机全流量、应用/服务/出口精细归因与开放端口监控器（纯 Win32 IP Helper API，零驱动零侵入）
pub struct LocalNetMonitor {
    pub external_app_connections: HashMap<String, usize>,
    /// 记录确实经由外部虚拟接管网卡（如 singbox_tun 172.18.0.1）发出的应用连接数
    pub external_tun_app_connections: HashMap<String, usize>,
    prev_if_octets: HashMap<u64, (u64, u64)>,
    prev_tun_octets: HashMap<u64, (u64, u64)>,
    prev_tcp_bytes: HashMap<TcpConnKey, (u64, u64)>,
    enabled_estats: HashSet<TcpConnKey>,
    failed_estats: HashSet<TcpConnKey>,
    estats_denied: bool,
    proc_session_bytes: HashMap<String, u64>,
    pid_cache: HashMap<u32, (String, String)>,
    last_sample_at: Option<Instant>,
    initialized: bool,
}

impl LocalNetMonitor {
    pub fn new() -> Self {
        Self {
            prev_if_octets: HashMap::new(),
            prev_tun_octets: HashMap::new(),
            external_app_connections: HashMap::new(),
            external_tun_app_connections: HashMap::new(),
            prev_tcp_bytes: HashMap::new(),
            enabled_estats: HashSet::new(),
            failed_estats: HashSet::new(),
            estats_denied: false,
            proc_session_bytes: HashMap::new(),
            pid_cache: HashMap::new(),
            last_sample_at: None,
            initialized: false,
        }
    }

    /// 极轻量采样（仅读取网卡总流量与新增字节，用于缩小到托盘后台记录历史流量，几乎零 CPU 占用）
    #[cfg(windows)]
    pub fn sample_adapters_only(&mut self) -> LocalTrafficSample {
        let now = Instant::now();
        let elapsed_secs = self
            .last_sample_at
            .map(|t| now.duration_since(t).as_secs_f64().clamp(0.5, 30.0))
            .unwrap_or(1.0);
        self.last_sample_at = Some(now);

        let (
            total_down_bps,
            total_up_bps,
            delta_down_bytes,
            delta_up_bytes,
            ext_tun_down_bps,
            ext_tun_up_bps,
            active_adapter_name,
            adapters,
        ) = self.sample_adapters(elapsed_secs);
        self.initialized = true;

        LocalTrafficSample {
            total_down_bps,
            total_up_bps,
            ext_tun_down_bps,
            ext_tun_up_bps,
            delta_down_bytes,
            delta_up_bytes,
            active_adapter_name,
            adapters,
            ..Default::default()
        }
    }

    #[cfg(not(windows))]
    pub fn sample_adapters_only(&mut self) -> LocalTrafficSample {
        LocalTrafficSample::default()
    }

    #[cfg(windows)]
    pub fn sample(
        &mut self,
        ctx: &ChannelContext,
        geo: &OfflineGeoReader,
        dns_cache: &DnsCacheIndex,
    ) -> LocalTrafficSample {
        let now = Instant::now();
        let elapsed_secs = self
            .last_sample_at
            .map(|t| now.duration_since(t).as_secs_f64().clamp(0.5, 30.0))
            .unwrap_or(1.0);
        self.last_sample_at = Some(now);

        let (
            total_down_bps,
            total_up_bps,
            delta_down_bytes,
            delta_up_bytes,
            ext_tun_down_bps,
            ext_tun_up_bps,
            active_adapter_name,
            adapters,
        ) = self.sample_adapters(elapsed_secs);
        let mut effective_ctx = ctx.clone();
        if effective_ctx.active_adapter_name.is_empty() {
            effective_ctx.active_adapter_name = active_adapter_name.clone();
        }
        let (active_connections, processes, channels, live_flows, open_ports, proxy_apps, direct_apps) =
            self.sample_connections_and_ports(&effective_ctx, geo, dns_cache, elapsed_secs);
        self.initialized = true;

        LocalTrafficSample {
            total_down_bps,
            total_up_bps,
            ext_tun_down_bps,
            ext_tun_up_bps,
            delta_down_bytes,
            delta_up_bytes,
            active_adapter_name,
            active_connections,
            adapters,
            processes,
            channels,
            live_flows,
            open_ports,
            proxy_apps,
            direct_apps,
        }
    }

    #[cfg(not(windows))]
    pub fn sample(
        &mut self,
        _ctx: &ChannelContext,
        _geo: &OfflineGeoReader,
        _dns_cache: &DnsCacheIndex,
    ) -> LocalTrafficSample {
        LocalTrafficSample::default()
    }

    /// 极速扫描本机 TCP LISTEN 监听端口（< 1ms，不触发 EStats，专供启动首屏与代理端口探测使用）
    #[cfg(windows)]
    pub fn scan_listen_ports_fast() -> Vec<OpenPortInfo> {
        use std::ptr;
        use windows_sys::Win32::Networking::WinSock::AF_INET;
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
            MIB_TCP_STATE_LISTEN, TCP_TABLE_OWNER_PID_ALL,
        };

        let mut mon = Self::new();
        let mut tcp_size: u32 = 0;
        unsafe {
            GetExtendedTcpTable(
                ptr::null_mut(),
                &mut tcp_size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            );
        }
        if tcp_size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u8; tcp_size as usize + 4096];
        let mut actual_size = buf.len() as u32;
        let rc = unsafe {
            GetExtendedTcpTable(
                buf.as_mut_ptr() as *mut _,
                &mut actual_size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        };
        if rc != 0 {
            return Vec::new();
        }

        let fallback_names = snapshot_process_names();
        let table = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
        let count = table.dwNumEntries as usize;
        let rows_ptr = table.table.as_ptr();
        let mut ports = Vec::new();
        let mut seen = HashSet::new();

        for i in 0..count {
            let row: MIB_TCPROW_OWNER_PID = unsafe { *rows_ptr.add(i) };
            if row.dwState != MIB_TCP_STATE_LISTEN as u32 {
                continue;
            }
            let local_ip = Ipv4Addr::from(u32::from_be(row.dwLocalAddr));
            let port = u16::from_be(row.dwLocalPort as u16);
            let bind_str = local_ip.to_string();
            if !seen.insert((port, bind_str.clone())) {
                continue;
            }
            let (exe_name, exe_path) = mon.resolve_pid_name(row.dwOwningPid, Some(&fallback_names));
            let is_local_only = local_ip.is_loopback();
            let (service_hint, risk_level, risk_reason) =
                evaluate_port_security("TCP", port, is_local_only, &exe_name);
            ports.push(OpenPortInfo {
                protocol: "TCP".into(),
                port,
                bind_address: bind_str,
                scope: if is_local_only {
                    "local_only".into()
                } else {
                    "lan_exposed".into()
                },
                pid: row.dwOwningPid,
                display_name: friendly_process_name(&exe_name),
                process_name: exe_name,
                exe_path,
                active_peers: 0,
                in_use: false,
                service_hint,
                risk_level: risk_level.into(),
                risk_reason,
            });
        }
        ports
    }

    #[cfg(not(windows))]
    pub fn scan_listen_ports_fast() -> Vec<OpenPortInfo> {
        Vec::new()
    }

    /// 独立即时扫描一次本机开放监听端口
    #[cfg(windows)]
    pub fn scan_open_ports_once() -> Vec<OpenPortInfo> {
        let mut mon = Self::new();
        mon.estats_denied = true; // 仅扫描开放端口时无需开启 EStats
        let ctx = ChannelContext::default();
        let geo = OfflineGeoReader::load_from_paths(&[]);
        let dns = DnsCacheIndex::new();
        let (_, _, _, _, ports, _, _) = mon.sample_connections_and_ports(&ctx, &geo, &dns, 1.0);
        ports
    }

    #[cfg(not(windows))]
    pub fn scan_open_ports_once() -> Vec<OpenPortInfo> {
        Vec::new()
    }

    /// 彻底退出时精确终止由 WinGate 自身路径启动的全部残留 mihomo.exe 进程（绝不误伤电脑上其他任何软件）
    #[cfg(windows)]
    pub fn terminate_wingate_mihomo_processes(mihomo_bin: &Path) {
        use std::mem::size_of;
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        };

        let target_norm = mihomo_bin
            .canonicalize()
            .unwrap_or_else(|_| mihomo_bin.to_path_buf())
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_lowercase();

        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let exe_name = utf16_to_string(&entry.szExeFile);
                    if exe_name.eq_ignore_ascii_case("mihomo.exe") {
                        let h = OpenProcess(
                            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                            0,
                            entry.th32ProcessID,
                        );
                        if !h.is_null() {
                            let mut buf = [0u16; 520];
                            let mut len = buf.len() as u32;
                            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0
                                && len > 0
                            {
                                let full = String::from_utf16_lossy(&buf[..len as usize])
                                    .trim_start_matches(r"\\?\")
                                    .to_lowercase();
                                if full == target_norm {
                                    TerminateProcess(h, 0);
                                }
                            }
                            CloseHandle(h);
                        }
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
    }

    #[cfg(not(windows))]
    pub fn terminate_wingate_mihomo_processes(_mihomo_bin: &Path) {}

    /// 检测是否存在其他软件正在运行的虚拟接管网卡（例如 singbox_tun / Meta / Clash / WireGuard），避免双网卡抢占默认路由
    #[cfg(windows)]
    pub fn detect_conflict_tun_adapter() -> Option<String> {
        Self::detect_conflict_tun_ipv4s().0
    }

    /// 检测外部虚拟接管网卡名称及它当前绑定的 IPv4 地址集合（用于精确判定连接究竟走外部 TUN 还是物理宽带）
    #[cfg(windows)]
    pub fn detect_conflict_tun_ipv4s() -> (Option<String>, Vec<Ipv4Addr>) {
        use std::ptr;
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, GetUnicastIpAddressTable, MIB_IF_ROW2, MIB_IF_TABLE2,
        };
        use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
        use windows_sys::Win32::Networking::WinSock::AF_INET;

        let mut table_ptr: *mut MIB_IF_TABLE2 = ptr::null_mut();
        let status = unsafe { GetIfTable2(&mut table_ptr) };
        if status != 0 || table_ptr.is_null() {
            return (None, Vec::new());
        }

        let mut found_name = None;
        let mut tun_luids: Vec<u64> = Vec::new();
        unsafe {
            let count = (*table_ptr).NumEntries as usize;
            let first_row = (*table_ptr).Table.as_ptr();
            for i in 0..count {
                let row: &MIB_IF_ROW2 = &*first_row.add(i);
                if row.OperStatus != IfOperStatusUp {
                    continue;
                }
                let alias = utf16_to_string(&row.Alias);
                let desc = utf16_to_string(&row.Description);
                let lower = format!("{} {}", alias, desc).to_lowercase();
                if lower.contains("wingatetakeover") {
                    continue;
                }
                if lower.contains("singbox")
                    || lower.contains("sing-tun")
                    || lower.contains("wintun")
                    || lower.contains("mihomo")
                    || lower.contains("clash")
                    || lower.contains("nekoray")
                    || lower.contains("v2rayn")
                {
                    if found_name.is_none() {
                        found_name = Some(if alias.is_empty() { desc } else { alias });
                    }
                    tun_luids.push(row.InterfaceLuid.Value);
                }
            }
            FreeMibTable(table_ptr as *const _);
        }

        let mut ips = Vec::new();
        if !tun_luids.is_empty() {
            let mut ip_table = ptr::null_mut();
            if unsafe { GetUnicastIpAddressTable(AF_INET, &mut ip_table) } == 0 && !ip_table.is_null() {
                unsafe {
                    let rows = std::slice::from_raw_parts(
                        (*ip_table).Table.as_ptr(),
                        (*ip_table).NumEntries as usize,
                    );
                    for row in rows {
                        if tun_luids.contains(&row.InterfaceLuid.Value) {
                            let ip = Ipv4Addr::from(
                                row.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
                            );
                            if !ip.is_unspecified() && !ip.is_loopback() && !ips.contains(&ip) {
                                ips.push(ip);
                            }
                        }
                    }
                    FreeMibTable(ip_table.cast());
                }
            }
        }
        (found_name, ips)
    }

    #[cfg(not(windows))]
    pub fn detect_conflict_tun_adapter() -> Option<String> {
        None
    }

    #[cfg(not(windows))]
    pub fn detect_conflict_tun_ipv4s() -> (Option<String>, Vec<Ipv4Addr>) {
        (None, Vec::new())
    }

    /// 检测 WinGate 自身创建的虚拟网卡（WinGateTakeover）当前是否处于系统活动状态
    #[cfg(windows)]
    pub fn detect_wingate_tun_active() -> bool {
        use std::ptr;
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
        };
        use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;

        let mut table_ptr: *mut MIB_IF_TABLE2 = ptr::null_mut();
        let status = unsafe { GetIfTable2(&mut table_ptr) };
        if status != 0 || table_ptr.is_null() {
            return false;
        }
        let mut active = false;
        unsafe {
            let count = (*table_ptr).NumEntries as usize;
            let first_row = (*table_ptr).Table.as_ptr();
            for i in 0..count {
                let row: &MIB_IF_ROW2 = &*first_row.add(i);
                if row.OperStatus != IfOperStatusUp {
                    continue;
                }
                let alias = utf16_to_string(&row.Alias);
                let desc = utf16_to_string(&row.Description);
                let lower = format!("{} {}", alias, desc).to_lowercase();
                if lower.contains("wingatetakeover") {
                    active = true;
                    break;
                }
            }
            FreeMibTable(table_ptr as *const _);
        }
        active
    }

    #[cfg(not(windows))]
    pub fn detect_wingate_tun_active() -> bool {
        false
    }

    /// 用直白中文标明外部虚拟网卡归属于哪款代理软件（区分 v2rayN 的 TUN 与 WinGate 自建网卡）
    pub fn describe_tun_owner(adapter_name: &str, detected_ports: &[DetectedProxyPort]) -> String {
        let lower = adapter_name.to_lowercase();
        let has_v2rayn_stack = detected_ports.iter().any(|p| {
            matches!(
                p.process_name.to_lowercase().as_str(),
                "v2rayn.exe" | "xray.exe" | "v2ray.exe" | "sing-box.exe"
            )
        });
        if lower.contains("singbox") || lower.contains("sing-tun") {
            if has_v2rayn_stack {
                return format!("v2rayN 的虚拟网卡（{adapter_name}）");
            }
            return format!("sing-box 虚拟网卡（{adapter_name}）");
        }
        if lower.contains("clash") || lower.contains("mihomo") || lower.contains("meta") {
            return format!("Clash / Mihomo 虚拟网卡（{adapter_name}）");
        }
        if lower.contains("nekoray") {
            return format!("NekoRay 虚拟网卡（{adapter_name}）");
        }
        if lower.contains("v2rayn") {
            return format!("v2rayN 的虚拟网卡（{adapter_name}）");
        }
        format!("其他代理软件虚拟网卡（{adapter_name}）")
    }

    /// 获取当前主物理上网网卡名称（用于绑定 DIRECT 出站，严防接管外部代理端口时发生路由死循环）
    #[cfg(windows)]
    pub fn detect_primary_physical_adapter() -> String {
        let mut mon = Self::new();
        let (_, _, _, _, _, _, name, _) = mon.sample_adapters(1.0);
        name
    }

    #[cfg(not(windows))]
    pub fn detect_primary_physical_adapter() -> String {
        String::new()
    }

    #[cfg(windows)]
    pub fn physical_ipv4() -> Option<Ipv4Addr> {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            ConvertInterfaceAliasToLuid, FreeMibTable, GetUnicastIpAddressTable,
        };
        use windows_sys::Win32::Networking::WinSock::{AF_INET, IpDadStatePreferred};
        let mut monitor = Self::new();
        let (_, _, _, _, _, _, _, adapters) = monitor.sample_adapters(1.0);
        let adapter = adapters.iter().find(|adapter| {
            let kind = match adapter.adapter_type.as_str() { "wifi" => 71, "ethernet" => 6, _ => return false };
            is_physical_network_adapter(kind, &adapter.name, &adapter.description)
        })?;
        let alias: Vec<u16> = adapter.name.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let mut luid = std::mem::zeroed();
            if ConvertInterfaceAliasToLuid(alias.as_ptr(), &mut luid) != 0 { return None; }
            let mut table = std::ptr::null_mut();
            if GetUnicastIpAddressTable(AF_INET, &mut table) != 0 || table.is_null() { return None; }
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            let result = rows.iter().find(|row| row.InterfaceLuid.Value == luid.Value
                && row.SkipAsSource == 0 && row.DadState == IpDadStatePreferred)
                .map(|row| Ipv4Addr::from(row.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()));
            FreeMibTable(table.cast());
            result
        }
    }

    #[cfg(not(windows))]
    pub fn physical_ipv4() -> Option<Ipv4Addr> { None }

    /// 从当前开放监听端口中自动识别正在运行的本机代理软件端口（如 v2rayN 10808 / Clash 7890 等）
    pub fn detect_local_proxy_ports(
        open_ports: &[OpenPortInfo],
        wingate_mixed_port: u16,
    ) -> Vec<DetectedProxyPort> {
        let mut found = Vec::new();
        let mut seen = HashSet::new();

        for p in open_ports {
            if p.protocol != "TCP" || p.port == wingate_mixed_port || p.port == 19090 {
                continue;
            }
            let lower_exe = p.process_name.to_lowercase();
            let is_known_proxy_exe = matches!(
                lower_exe.as_str(),
                "xray.exe"
                    | "v2ray.exe"
                    | "v2rayn.exe"
                    | "sing-box.exe"
                    | "clash.exe"
                    | "clash-verge.exe"
                    | "hysteria.exe"
                    | "tuic.exe"
            );
            let is_common_proxy_port = matches!(
                p.port,
                1080 | 1081 | 2080 | 7890 | 7891 | 7892 | 7897 | 10808 | 10809 | 10810 | 20170 | 20171
            );

            if (is_known_proxy_exe || is_common_proxy_port) && seen.insert(p.port) {
                let display_name = match lower_exe.as_str() {
                    "v2rayn.exe" => "v2rayN".into(),
                    "xray.exe" => "v2rayN (Xray)".into(),
                    "sing-box.exe" => "v2rayN (sing-box)".into(),
                    "v2ray.exe" => "v2rayN (V2Ray)".into(),
                    _ => p.display_name.clone(),
                };
                found.push(DetectedProxyPort {
                    port: p.port,
                    process_name: p.process_name.clone(),
                    display_name,
                    protocol_hint: if p.port == 10809 {
                        "http".into()
                    } else {
                        "socks5".into()
                    },
                });
            }
        }

        // 优先把 v2rayN / xray / sing-box 及 10808 / 10809 等常见端口排在前面
        found.sort_by_key(|d| {
            let exe_rank = match d.process_name.to_lowercase().as_str() {
                "v2rayn.exe" | "xray.exe" | "v2ray.exe" | "sing-box.exe" => 0u32,
                "clash.exe" | "clash-verge.exe" => 10,
                _ => 20,
            };
            let port_rank = match d.port {
                10808 => 0u32,
                10809 => 1,
                7890 => 2,
                7897 => 3,
                1080 => 4,
                _ => 50 + d.port as u32,
            };
            (exe_rank, port_rank)
        });
        found
    }

    /// 根据自动识别到的本地代理端口列表生成直白的代理来源说明（例如「v2rayN (Xray)（127.0.0.1:10808）」）
    pub fn resolve_upstream_proxy_info(
        detected_ports: &[DetectedProxyPort],
        preferred_port: Option<u16>,
    ) -> (Option<u16>, Option<String>) {
        if let Some(pref) = preferred_port {
            if let Some(dp) = detected_ports.iter().find(|d| d.port == pref) {
                return (
                    Some(dp.port),
                    Some(format!("{}（127.0.0.1:{}）", dp.display_name, dp.port)),
                );
            }
            return (Some(pref), Some(format!("本机代理（127.0.0.1:{}）", pref)));
        }
        if let Some(dp) = detected_ports.first() {
            return (
                Some(dp.port),
                Some(format!("{}（127.0.0.1:{}）", dp.display_name, dp.port)),
            );
        }
        (None, None)
    }

    #[cfg(windows)]
    fn sample_adapters(
        &mut self,
        elapsed_secs: f64,
    ) -> (u64, u64, u64, u64, u64, u64, String, Vec<NetworkAdapterStat>) {
        use std::ptr;
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, MIB_IF_ROW2,
            MIB_IF_TABLE2,
        };
        use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;

        let mut table_ptr: *mut MIB_IF_TABLE2 = ptr::null_mut();
        let status = unsafe { GetIfTable2(&mut table_ptr) };
        if status != 0 || table_ptr.is_null() {
            return (0, 0, 0, 0, 0, 0, String::new(), Vec::new());
        }

        let mut raw_rows: Vec<(u64, String, String, u32, u64, u64, u64, bool)> = Vec::new();
        unsafe {
            let count = (*table_ptr).NumEntries as usize;
            let first_row = (*table_ptr).Table.as_ptr();
            for i in 0..count {
                let row: &MIB_IF_ROW2 = &*first_row.add(i);
                if row.OperStatus != IfOperStatusUp {
                    continue;
                }
                let luid = row.InterfaceLuid.Value;
                let alias = utf16_to_string(&row.Alias);
                let desc = utf16_to_string(&row.Description);
                let is_physical = is_physical_network_adapter(row.Type, &alias, &desc);
                let speed_mbps = row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed) / 1_000_000;
                raw_rows.push((
                    luid,
                    alias,
                    desc,
                    row.Type,
                    speed_mbps,
                    row.InOctets,
                    row.OutOctets,
                    is_physical,
                ));
            }
            FreeMibTable(table_ptr as *const _);
        }

        let has_physical = raw_rows.iter().any(|r| r.7);
        let mut adapters = Vec::new();
        let mut total_down_bps: u64 = 0;
        let mut total_up_bps: u64 = 0;
        let mut total_delta_down: u64 = 0;
        let mut total_delta_up: u64 = 0;
        let mut ext_tun_down_bps: u64 = 0;
        let mut ext_tun_up_bps: u64 = 0;
        let mut active_luids = HashSet::new();
        let mut active_tun_luids = HashSet::new();

        for (luid, alias, desc, if_type, speed_mbps, in_octets, out_octets, is_physical) in
            raw_rows
        {
            if is_conflict_tun_adapter_row(&alias, &desc) {
                active_tun_luids.insert(luid);
                let (t_in, t_out) =
                    if let Some(&(prev_in, prev_out)) = self.prev_tun_octets.get(&luid) {
                        if self.initialized {
                            (
                                in_octets.saturating_sub(prev_in),
                                out_octets.saturating_sub(prev_out),
                            )
                        } else {
                            (0, 0)
                        }
                    } else {
                        (0, 0)
                    };
                self.prev_tun_octets.insert(luid, (in_octets, out_octets));
                ext_tun_down_bps =
                    ext_tun_down_bps.saturating_add(((t_in as f64) / elapsed_secs).round() as u64);
                ext_tun_up_bps =
                    ext_tun_up_bps.saturating_add(((t_out as f64) / elapsed_secs).round() as u64);
                continue;
            }
            if has_physical && !is_physical {
                continue;
            }
            if !has_physical && !is_fallback_active_adapter(if_type, &alias, &desc) {
                continue;
            }

            active_luids.insert(luid);
            let (delta_in, delta_out) =
                if let Some(&(prev_in, prev_out)) = self.prev_if_octets.get(&luid) {
                    if self.initialized {
                        (
                            in_octets.saturating_sub(prev_in),
                            out_octets.saturating_sub(prev_out),
                        )
                    } else {
                        (0, 0)
                    }
                } else {
                    (0, 0)
                };
            self.prev_if_octets.insert(luid, (in_octets, out_octets));

            let down_bps = ((delta_in as f64) / elapsed_secs).round() as u64;
            let up_bps = ((delta_out as f64) / elapsed_secs).round() as u64;

            total_delta_down = total_delta_down.saturating_add(delta_in);
            total_delta_up = total_delta_up.saturating_add(delta_out);
            total_down_bps = total_down_bps.saturating_add(down_bps);
            total_up_bps = total_up_bps.saturating_add(up_bps);

            let adapter_type = if if_type == IF_TYPE_IEEE80211 {
                "wifi"
            } else if if_type == IF_TYPE_ETHERNET_CSMACD {
                "ethernet"
            } else {
                "other"
            };

            adapters.push(NetworkAdapterStat {
                id: format!("{:x}", luid),
                name: if alias.is_empty() {
                    desc.clone()
                } else {
                    alias
                },
                description: desc,
                adapter_type: adapter_type.into(),
                link_speed_mbps: speed_mbps,
                down_bps,
                up_bps,
                total_in_bytes: in_octets,
                total_out_bytes: out_octets,
                is_primary: false,
            });
        }

        self.prev_if_octets.retain(|k, _| active_luids.contains(k));
        self.prev_tun_octets.retain(|k, _| active_tun_luids.contains(k));

        adapters.sort_by(|a, b| {
            (b.down_bps + b.up_bps)
                .cmp(&(a.down_bps + a.up_bps))
                .then_with(|| {
                    (b.total_in_bytes + b.total_out_bytes)
                        .cmp(&(a.total_in_bytes + a.total_out_bytes))
                })
        });
        let active_name = if let Some(first) = adapters.first_mut() {
            first.is_primary = true;
            first.name.clone()
        } else {
            String::new()
        };

        (
            total_down_bps,
            total_up_bps,
            total_delta_down,
            total_delta_up,
            ext_tun_down_bps,
            ext_tun_up_bps,
            active_name,
            adapters,
        )
    }

    #[cfg(windows)]
    fn sample_connections_and_ports(
        &mut self,
        ctx: &ChannelContext,
        geo: &OfflineGeoReader,
        dns_cache: &DnsCacheIndex,
        elapsed_secs: f64,
    ) -> (
        usize,
        Vec<ProcessTrafficStat>,
        Vec<ChannelSummary>,
        Vec<LiveFlowItem>,
        Vec<OpenPortInfo>,
        Vec<RouteAppSummary>,
        Vec<RouteAppSummary>,
    ) {
        use std::mem::size_of;
        use std::ptr;
        use windows_sys::Win32::Networking::WinSock::AF_INET;
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            GetExtendedTcpTable, GetExtendedUdpTable, GetPerTcpConnectionEStats,
            SetPerTcpConnectionEStats, TcpConnectionEstatsData, MIB_TCPROW_LH, MIB_TCPROW_LH_0,
            MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, MIB_TCP_STATE_ESTAB,
            MIB_TCP_STATE_LISTEN, MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID,
            TCP_ESTATS_DATA_ROD_v0, TCP_ESTATS_DATA_RW_v0, TCP_TABLE_OWNER_PID_ALL,
            UDP_TABLE_OWNER_PID,
        };

        struct ProcAgg {
            pid: u32,
            name: String,
            exe_path: String,
            down_bps: u64,
            up_bps: u64,
            tcp_connections: usize,
            udp_endpoints: usize,
            targets: Vec<String>,
            seen_targets: HashSet<String>,
            channels: Vec<String>,
            seen_channels: HashSet<String>,
            services: Vec<String>,
            seen_services: HashSet<String>,
        }

        struct ChanAgg {
            label: String,
            detail: String,
            down_bps: u64,
            up_bps: u64,
            connections: usize,
            procs: HashSet<String>,
        }

        let mut by_name: HashMap<String, ProcAgg> = HashMap::new();
        let mut by_channel: HashMap<String, ChanAgg> = HashMap::new();
        let mut proxy_app_map: HashMap<String, RouteAppSummary> = HashMap::new();
        let mut direct_app_map: HashMap<String, RouteAppSummary> = HashMap::new();
        let mut live_flows: Vec<LiveFlowItem> = Vec::new();
        let mut active_tcp_keys: HashSet<TcpConnKey> = HashSet::new();
        let mut active_pids: HashSet<u32> = HashSet::new();
        let mut total_estab_conns: usize = 0;

        let mut tcp_listen_rows: Vec<(u16, Ipv4Addr, u32)> = Vec::new();
        let mut tcp_estab_rows: Vec<MIB_TCPROW_OWNER_PID> = Vec::new();
        let mut local_port_active_peers: HashMap<u16, usize> = HashMap::new();
        let mut open_ports: Vec<OpenPortInfo> = Vec::new();
        let mut seen_port_keys: HashSet<(String, u16, String)> = HashSet::new();

        // 1. 枚举 IPv4 TCP 表：先分拣出 LISTEN 端口，拿到每个本地监听端口的实际占用程序名
        let mut tcp_size: u32 = 0;
        unsafe {
            GetExtendedTcpTable(
                ptr::null_mut(),
                &mut tcp_size,
                0,
                AF_INET as u32,
                TCP_TABLE_OWNER_PID_ALL,
                0,
            );
        }
        if tcp_size > 0 {
            let mut buf = vec![0u8; tcp_size as usize + 4096];
            let mut actual_size = buf.len() as u32;
            let rc = unsafe {
                GetExtendedTcpTable(
                    buf.as_mut_ptr() as *mut _,
                    &mut actual_size,
                    0,
                    AF_INET as u32,
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            };
            if rc == 0 {
                let table = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
                let count = table.dwNumEntries as usize;
                let rows_ptr = table.table.as_ptr();

                for i in 0..count {
                    let row: MIB_TCPROW_OWNER_PID = unsafe { *rows_ptr.add(i) };
                    if row.dwState == MIB_TCP_STATE_LISTEN as u32 {
                        let local_ip = Ipv4Addr::from(u32::from_be(row.dwLocalAddr));
                        let local_port = u16::from_be(row.dwLocalPort as u16);
                        active_pids.insert(row.dwOwningPid);
                        tcp_listen_rows.push((local_port, local_ip, row.dwOwningPid));
                    } else if row.dwState == MIB_TCP_STATE_ESTAB as u32 && row.dwOwningPid != 0 {
                        let local_port = u16::from_be(row.dwLocalPort as u16);
                        *local_port_active_peers.entry(local_port).or_insert(0) += 1;
                        tcp_estab_rows.push(row);
                    }
                }
            }
        }

        // 一次性获取进程名快照兜底表（无需特殊权限，彻底告别“程序 #1234”）
        let fallback_names = snapshot_process_names();

        // 查找系统当前外部代理端口对应的真实程序名（例如端口 10808 -> v2rayN / Xray 核心）
        let external_proxy_owner = ctx.external_proxy_port.and_then(|ext_port| {
            tcp_listen_rows
                .iter()
                .find(|(p, _, _)| *p == ext_port)
                .map(|(_, _, pid)| {
                    let (exe, _) = self.resolve_pid_name(*pid, Some(&fallback_names));
                    friendly_process_name(&exe)
                })
        });

        // 2. 处理全部 ESTABLISHED 活跃连接：精细解析域名 + 国家归属地 + 出口通道 + 实时字节
        // 每轮最多对 32 条新连接开启 EStats，避免上百条并发连接首次建表时拖慢系统
        let mut new_estats_budget: usize = 32;
        self.external_app_connections.clear();
        self.external_tun_app_connections.clear();
        for row in tcp_estab_rows {
            let pid = row.dwOwningPid;
            let local_ip = Ipv4Addr::from(u32::from_be(row.dwLocalAddr));
            let local_port = u16::from_be(row.dwLocalPort as u16);
            let remote_ip = Ipv4Addr::from(u32::from_be(row.dwRemoteAddr));
            let remote_port = u16::from_be(row.dwRemotePort as u16);

            let (exe_name, exe_path) = self.resolve_pid_name(pid, Some(&fallback_names));
            let (channel_id, channel_label, exit_label, channel_detail, matched_rule, include) =
                classify_connection_channel(
                    &exe_name,
                    &exe_path,
                    local_ip,
                    remote_ip,
                    remote_port,
                    ctx,
                    external_proxy_owner.as_deref(),
                );

            if channel_id == "external_proxy" {
                let key_name = exe_name.to_lowercase();
                *self.external_app_connections.entry(key_name.clone()).or_default() += 1;
                if ctx.external_tun_ips.contains(&local_ip) {
                    *self.external_tun_app_connections.entry(key_name).or_default() += 1;
                }
            }
            if !include {
                continue;
            }

            total_estab_conns += 1;
            active_pids.insert(pid);

            let key = TcpConnKey {
                local_addr: row.dwLocalAddr,
                local_port: row.dwLocalPort,
                remote_addr: row.dwRemoteAddr,
                remote_port: row.dwRemotePort,
            };
            active_tcp_keys.insert(key);

            let tcp_lh = MIB_TCPROW_LH {
                Anonymous: MIB_TCPROW_LH_0 {
                    dwState: row.dwState,
                },
                dwLocalAddr: row.dwLocalAddr,
                dwLocalPort: row.dwLocalPort,
                dwRemoteAddr: row.dwRemoteAddr,
                dwRemotePort: row.dwRemotePort,
            };

            if !self.estats_denied
                && new_estats_budget > 0
                && !self.enabled_estats.contains(&key)
                && !self.failed_estats.contains(&key)
            {
                new_estats_budget -= 1;
                let rw = TCP_ESTATS_DATA_RW_v0 {
                    EnableCollection: 1,
                };
                let set_rc = unsafe {
                    SetPerTcpConnectionEStats(
                        &tcp_lh,
                        TcpConnectionEstatsData,
                        &rw as *const _ as *const u8,
                        0,
                        size_of::<TCP_ESTATS_DATA_RW_v0>() as u32,
                        0,
                    )
                };
                if set_rc == 0 {
                    self.enabled_estats.insert(key);
                } else if set_rc == 5 {
                    // ERROR_ACCESS_DENIED：当前非管理员权限，立即停止重复尝试避免每秒空耗
                    self.estats_denied = true;
                } else {
                    self.failed_estats.insert(key);
                }
            }

            let mut down_delta: u64 = 0;
            let mut up_delta: u64 = 0;
            let mut conn_total_bytes: u64 = 0;
            if !self.estats_denied && self.enabled_estats.contains(&key) {
                let mut rw = TCP_ESTATS_DATA_RW_v0 {
                    EnableCollection: 0,
                };
                let mut rod: TCP_ESTATS_DATA_ROD_v0 = unsafe { std::mem::zeroed() };
                let get_rc = unsafe {
                    GetPerTcpConnectionEStats(
                        &tcp_lh,
                        TcpConnectionEstatsData,
                        &mut rw as *mut _ as *mut u8,
                        0,
                        size_of::<TCP_ESTATS_DATA_RW_v0>() as u32,
                        ptr::null_mut(),
                        0,
                        0,
                        &mut rod as *mut _ as *mut u8,
                        0,
                        size_of::<TCP_ESTATS_DATA_ROD_v0>() as u32,
                    )
                };
                if get_rc == 0 && rw.EnableCollection != 0 {
                    let cur_in = rod.DataBytesIn;
                    let cur_out = rod.DataBytesOut;
                    conn_total_bytes = cur_in.saturating_add(cur_out);
                    if let Some(&(prev_in, prev_out)) = self.prev_tcp_bytes.get(&key) {
                        let raw_down = cur_in.saturating_sub(prev_in);
                        let raw_up = cur_out.saturating_sub(prev_out);
                        down_delta = ((raw_down as f64) / elapsed_secs).round() as u64;
                        up_delta = ((raw_up as f64) / elapsed_secs).round() as u64;
                    }
                    self.prev_tcp_bytes.insert(key, (cur_in, cur_out));
                }
            }

            // 反查真实域名 + 友好服务名 + 离线毫秒级国家归属地
            let resolved_domain = if remote_ip.is_loopback() {
                String::new()
            } else {
                dns_cache.lookup(remote_ip).unwrap_or_default()
            };

            let service_label = if !resolved_domain.is_empty() {
                friendly_service_name(&resolved_domain)
            } else {
                classify_remote_port_service(
                    remote_ip,
                    remote_port,
                    external_proxy_owner.as_deref(),
                )
            };

            let (_, remote_country, remote_flag) = geo.lookup(IpAddr::V4(remote_ip));

            let target_str = format!("{}:{}", remote_ip, remote_port);
            let display_target = if !resolved_domain.is_empty() {
                format!("{} ({})", resolved_domain, target_str)
            } else {
                target_str.clone()
            };

            // 汇总到程序维度（记录该程序走了哪些出口、访问了哪些服务）
            let map_key = exe_name.to_lowercase();
            let proc_entry = by_name.entry(map_key.clone()).or_insert_with(|| ProcAgg {
                pid,
                name: exe_name.clone(),
                exe_path: exe_path.clone(),
                down_bps: 0,
                up_bps: 0,
                tcp_connections: 0,
                udp_endpoints: 0,
                targets: Vec::new(),
                seen_targets: HashSet::new(),
                channels: Vec::new(),
                seen_channels: HashSet::new(),
                services: Vec::new(),
                seen_services: HashSet::new(),
            });
            proc_entry.down_bps = proc_entry.down_bps.saturating_add(down_delta);
            proc_entry.up_bps = proc_entry.up_bps.saturating_add(up_delta);
            proc_entry.tcp_connections += 1;

            if proc_entry.targets.len() < 10
                && proc_entry.seen_targets.insert(display_target.clone())
            {
                proc_entry.targets.push(display_target);
            }
            if proc_entry.channels.len() < 4 && proc_entry.seen_channels.insert(exit_label.clone())
            {
                proc_entry.channels.push(exit_label.clone());
            }
            if !service_label.is_empty()
                && proc_entry.services.len() < 5
                && proc_entry.seen_services.insert(service_label.clone())
            {
                proc_entry.services.push(service_label.clone());
            }

            // 汇总到通道维度
            let chan_entry = by_channel
                .entry(channel_id.to_string())
                .or_insert_with(|| ChanAgg {
                    label: channel_label.clone(),
                    detail: channel_detail.clone(),
                    down_bps: 0,
                    up_bps: 0,
                    connections: 0,
                    procs: HashSet::new(),
                });
            chan_entry.down_bps = chan_entry.down_bps.saturating_add(down_delta);
            chan_entry.up_bps = chan_entry.up_bps.saturating_add(up_delta);
            chan_entry.connections += 1;
            chan_entry.procs.insert(map_key.clone());

            // 汇总到首页「走代理 vs 走本地直连」软件对照榜（过滤掉代理引擎自身中转套接字，只展示真实软件）
            if !is_proxy_relay_daemon(&map_key) {
                if channel_id == "wingate_proxy" || channel_id == "external_proxy" {
                    let item = proxy_app_map.entry(map_key).or_insert_with(|| RouteAppSummary {
                        name: exe_name.clone(),
                        display_name: friendly_process_name(&exe_name),
                        down_bps: 0,
                        up_bps: 0,
                        connections: 0,
                        via_label: channel_label.clone(),
                    });
                    item.down_bps = item.down_bps.saturating_add(down_delta);
                    item.up_bps = item.up_bps.saturating_add(up_delta);
                    item.connections += 1;
                } else if channel_id == "direct_nic" {
                    let nic_label = if ctx.active_adapter_name.is_empty() {
                        "本地宽带".into()
                    } else {
                        format!("本地宽带 {}", ctx.active_adapter_name)
                    };
                    let item = direct_app_map.entry(map_key).or_insert_with(|| RouteAppSummary {
                        name: exe_name.clone(),
                        display_name: friendly_process_name(&exe_name),
                        down_bps: 0,
                        up_bps: 0,
                        connections: 0,
                        via_label: nic_label,
                    });
                    item.down_bps = item.down_bps.saturating_add(down_delta);
                    item.up_bps = item.up_bps.saturating_add(up_delta);
                    item.connections += 1;
                }
            }

            live_flows.push(LiveFlowItem {
                id: format!("tcp-{}-{}-{}", pid, local_port, target_str),
                pid,
                display_name: friendly_process_name(&exe_name),
                process_name: exe_name,
                exe_path,
                local_port,
                remote_ip: remote_ip.to_string(),
                remote_port,
                remote_target: target_str,
                resolved_domain,
                service_label,
                remote_country,
                remote_flag,
                channel_id: channel_id.to_string(),
                channel_label,
                exit_label,
                matched_rule,
                down_bps: down_delta,
                up_bps: up_delta,
                session_bytes: conn_total_bytes,
            });
        }

        // 3. 生成 TCP 开放监听端口清单
        for (port, bind_ip, pid) in tcp_listen_rows {
            let bind_str = bind_ip.to_string();
            if !seen_port_keys.insert(("TCP".into(), port, bind_str.clone())) {
                continue;
            }
            let (exe_name, exe_path) = self.resolve_pid_name(pid, Some(&fallback_names));
            let active_peers = local_port_active_peers.get(&port).copied().unwrap_or(0);
            let is_local_only = bind_ip.is_loopback();
            let (service_hint, risk_level, risk_reason) =
                evaluate_port_security("TCP", port, is_local_only, &exe_name);

            open_ports.push(OpenPortInfo {
                protocol: "TCP".into(),
                port,
                bind_address: bind_str,
                scope: if is_local_only {
                    "local_only".into()
                } else {
                    "lan_exposed".into()
                },
                pid,
                display_name: friendly_process_name(&exe_name),
                process_name: exe_name,
                exe_path,
                active_peers,
                in_use: active_peers > 0,
                service_hint,
                risk_level: risk_level.into(),
                risk_reason,
            });
        }

        // 4. 枚举活跃 UDP 绑定端口
        let mut udp_size: u32 = 0;
        unsafe {
            GetExtendedUdpTable(
                ptr::null_mut(),
                &mut udp_size,
                0,
                AF_INET as u32,
                UDP_TABLE_OWNER_PID,
                0,
            );
        }
        if udp_size > 0 {
            let mut buf = vec![0u8; udp_size as usize + 2048];
            let mut actual_size = buf.len() as u32;
            let rc = unsafe {
                GetExtendedUdpTable(
                    buf.as_mut_ptr() as *mut _,
                    &mut actual_size,
                    0,
                    AF_INET as u32,
                    UDP_TABLE_OWNER_PID,
                    0,
                )
            };
            if rc == 0 {
                let table = unsafe { &*(buf.as_ptr() as *const MIB_UDPTABLE_OWNER_PID) };
                let count = table.dwNumEntries as usize;
                let rows_ptr = table.table.as_ptr();
                for i in 0..count {
                    let row: MIB_UDPROW_OWNER_PID = unsafe { *rows_ptr.add(i) };
                    let pid = row.dwOwningPid;
                    if pid == 0 {
                        continue;
                    }
                    let local_ip = Ipv4Addr::from(u32::from_be(row.dwLocalAddr));
                    let local_port = u16::from_be(row.dwLocalPort as u16);
                    active_pids.insert(pid);
                    let (exe_name, exe_path) = self.resolve_pid_name(pid, Some(&fallback_names));

                    if local_port < 49152 {
                        let bind_str = local_ip.to_string();
                        if seen_port_keys.insert(("UDP".into(), local_port, bind_str.clone())) {
                            let is_local_only = local_ip.is_loopback();
                            let (service_hint, risk_level, risk_reason) =
                                evaluate_port_security("UDP", local_port, is_local_only, &exe_name);
                            open_ports.push(OpenPortInfo {
                                protocol: "UDP".into(),
                                port: local_port,
                                bind_address: bind_str,
                                scope: if is_local_only {
                                    "local_only".into()
                                } else {
                                    "lan_exposed".into()
                                },
                                pid,
                                display_name: friendly_process_name(&exe_name),
                                process_name: exe_name.clone(),
                                exe_path: exe_path.clone(),
                                active_peers: 0,
                                in_use: false,
                                service_hint,
                                risk_level: risk_level.into(),
                                risk_reason,
                            });
                        }
                    }

                    if pid != 4 && !local_ip.is_loopback() {
                        let map_key = exe_name.to_lowercase();
                        let entry = by_name.entry(map_key).or_insert_with(|| ProcAgg {
                            pid,
                            name: exe_name,
                            exe_path,
                            down_bps: 0,
                            up_bps: 0,
                            tcp_connections: 0,
                            udp_endpoints: 0,
                            targets: Vec::new(),
                            seen_targets: HashSet::new(),
                            channels: Vec::new(),
                            seen_channels: HashSet::new(),
                            services: Vec::new(),
                            seen_services: HashSet::new(),
                        });
                        entry.udp_endpoints += 1;
                    }
                }
            }
        }

        self.prev_tcp_bytes.retain(|k, _| active_tcp_keys.contains(k));
        self.enabled_estats.retain(|k| active_tcp_keys.contains(k));
        self.failed_estats.retain(|k| active_tcp_keys.contains(k));
        self.pid_cache.retain(|pid, _| active_pids.contains(pid));

        let mut processes: Vec<ProcessTrafficStat> = by_name
            .into_values()
            .filter(|p| {
                !p.name.is_empty()
                    && (p.tcp_connections > 0 || p.udp_endpoints > 0 || p.down_bps + p.up_bps > 0)
            })
            .map(|p| {
                let delta = (((p.down_bps.saturating_add(p.up_bps)) as f64) * elapsed_secs).round() as u64;
                let session = self
                    .proc_session_bytes
                    .entry(p.name.to_lowercase())
                    .and_modify(|v| *v = v.saturating_add(delta))
                    .or_insert(delta);
                ProcessTrafficStat {
                    pid: p.pid,
                    display_name: friendly_process_name(&p.name),
                    name: p.name,
                    exe_path: p.exe_path,
                    down_bps: p.down_bps,
                    up_bps: p.up_bps,
                    session_bytes: *session,
                    tcp_connections: p.tcp_connections,
                    udp_endpoints: p.udp_endpoints,
                    remote_targets: p.targets,
                    channels: p.channels,
                    services: p.services,
                }
            })
            .collect();

        processes.sort_by(|a, b| {
            (b.down_bps + b.up_bps)
                .cmp(&(a.down_bps + a.up_bps))
                .then_with(|| b.session_bytes.cmp(&a.session_bytes))
                .then_with(|| b.tcp_connections.cmp(&a.tcp_connections))
        });
        processes.truncate(40);

        let mut channels: Vec<ChannelSummary> = by_channel
            .into_iter()
            .map(|(channel_id, c)| ChannelSummary {
                channel_id,
                label: c.label,
                detail: c.detail,
                down_bps: c.down_bps,
                up_bps: c.up_bps,
                total_bps: c.down_bps.saturating_add(c.up_bps),
                connections: c.connections,
                process_count: c.procs.len(),
            })
            .collect();
        channels.sort_by(|a, b| {
            b.total_bps
                .cmp(&a.total_bps)
                .then_with(|| b.connections.cmp(&a.connections))
        });

        live_flows.sort_by(|a, b| {
            (b.down_bps + b.up_bps)
                .cmp(&(a.down_bps + a.up_bps))
                .then_with(|| b.session_bytes.cmp(&a.session_bytes))
                .then_with(|| a.display_name.cmp(&b.display_name))
        });
        live_flows.truncate(60);

        open_ports.sort_by(|a, b| {
            risk_rank(&b.risk_level)
                .cmp(&risk_rank(&a.risk_level))
                .then_with(|| (b.scope == "lan_exposed").cmp(&(a.scope == "lan_exposed")))
                .then_with(|| b.in_use.cmp(&a.in_use))
                .then_with(|| a.port.cmp(&b.port))
        });
        open_ports.truncate(80);

        let sort_route_apps = |map: HashMap<String, RouteAppSummary>| -> Vec<RouteAppSummary> {
            let mut list: Vec<RouteAppSummary> = map.into_values().collect();
            list.sort_by(|a, b| {
                (b.down_bps + b.up_bps)
                    .cmp(&(a.down_bps + a.up_bps))
                    .then_with(|| b.connections.cmp(&a.connections))
                    .then_with(|| a.display_name.cmp(&b.display_name))
            });
            list.truncate(24);
            list
        };
        let proxy_apps = sort_route_apps(proxy_app_map);
        let direct_apps = sort_route_apps(direct_app_map);

        (
            total_estab_conns,
            processes,
            channels,
            live_flows,
            open_ports,
            proxy_apps,
            direct_apps,
        )
    }

    #[cfg(windows)]
    fn resolve_pid_name(
        &mut self,
        pid: u32,
        fallback_names: Option<&HashMap<u32, String>>,
    ) -> (String, String) {
        if let Some(cached) = self.pid_cache.get(&pid) {
            return cached.clone();
        }
        if pid == 4 {
            let res = ("System".to_string(), "Windows 系统内核".to_string());
            self.pid_cache.insert(pid, res.clone());
            return res;
        }

        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        let mut exe_path = String::new();
        let mut exe_name = fallback_names
            .and_then(|m| m.get(&pid).cloned())
            .unwrap_or_else(|| format!("进程 #{}", pid));

        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !handle.is_null() {
                let mut buf = [0u16; 520];
                let mut len = buf.len() as u32;
                if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0 && len > 0
                {
                    let full = String::from_utf16_lossy(&buf[..len as usize]);
                    if let Some(fname) = std::path::Path::new(&full)
                        .file_name()
                        .and_then(|s| s.to_str())
                    {
                        exe_name = fname.to_string();
                    }
                    exe_path = full;
                }
                CloseHandle(handle);
            }
        }

        let res = (exe_name, exe_path);
        self.pid_cache.insert(pid, res.clone());
        res
    }
}

/// 通过标准 Windows 进程快照获取 PID -> 文件名映射（无需特殊权限，作为受保护进程的可靠兜底）
#[cfg(windows)]
fn snapshot_process_names() -> HashMap<u32, String> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut map = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return map;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let name = utf16_to_string(&entry.szExeFile);
                if !name.is_empty() {
                    map.insert(entry.th32ProcessID, name);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    map
}

/// 精细归因单条连接：返回 (channel_id, 通道简名, 精确出口描述, 通道说明, 路由来源, 是否计入展示)
pub fn classify_connection_channel(
    exe_name: &str,
    exe_path: &str,
    local_ip: Ipv4Addr,
    remote_ip: Ipv4Addr,
    remote_port: u16,
    ctx: &ChannelContext,
    external_proxy_owner: Option<&str>,
) -> (&'static str, String, String, String, String, bool) {
    let lower_exe = exe_name.to_lowercase();

    // 1. 回环连接：精准区分经 WinGate 走本地宽带直连 vs 经 WinGate 走代理线路 vs 接入第三方代理端口
    if remote_ip.is_loopback() {
        if ctx.wingate_enabled && remote_port == ctx.wingate_port {
            if ctx.is_routed_direct_by_wingate(&lower_exe, exe_path) {
                let nic = if ctx.active_adapter_name.is_empty() {
                    "物理网卡".to_string()
                } else {
                    ctx.active_adapter_name.clone()
                };
                return (
                    "direct_nic",
                    "本机宽带直连".into(),
                    format!("经 WinGate 分流 → 本地宽带 {}", nic),
                    format!("命中直连名单，强制从本机网卡「{}」直出不走代理", nic),
                    "直连名单（绕过代理）".into(),
                    true,
                );
            }
            let node = if ctx.wingate_node_name.is_empty() {
                "代理线路".to_string()
            } else {
                ctx.wingate_node_name.clone()
            };
            return (
                "wingate_proxy",
                format!("代理线路（{}）", node),
                format!("WinGate → {}", node),
                format!("经本机 WinGate 端口 {} 转发代理节点", ctx.wingate_port),
                "WinGate 代理转发".into(),
                true,
            );
        }
        if let Some(ext_port) = ctx.external_proxy_port {
            if remote_port == ext_port {
                let owner = external_proxy_owner.unwrap_or("本地代理软件");
                let exit = if ctx.external_exit_location.is_empty() {
                    format!("经 {}（端口 {}）", owner, ext_port)
                } else {
                    format!("经 {} → {}", owner, ctx.external_exit_location)
                };
                return (
                    "external_proxy",
                    format!("{} 代理出口", owner),
                    exit,
                    format!("通过 {} 监听端口 {} 转发至远端节点", owner, ext_port),
                    format!("系统代理转发 (127.0.0.1:{})", ext_port),
                    true,
                );
            }
        }
        return (
            "loopback",
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            false,
        );
    }

    // 2. WinGate 核心对外出站
    if lower_exe == "mihomo.exe" {
        let node = if ctx.wingate_node_name.is_empty() {
            "加速核心出口".to_string()
        } else {
            ctx.wingate_node_name.clone()
        };
        return (
            "wingate_proxy",
            format!("WinGate 加速（{}）", node),
            format!("WinGate → {}", node),
            "WinGate 加速核心对外出站连接".into(),
            "WinGate 核心出站".into(),
            true,
        );
    }

    // 3. 本机其他常见代理软件核心对外出站
    if matches!(
        lower_exe.as_str(),
        "xray.exe"
            | "v2ray.exe"
            | "v2rayn.exe"
            | "sing-box.exe"
            | "clash-verge.exe"
            | "clash.exe"
    ) {
        let owner = friendly_process_name(exe_name);
        let exit = if ctx.external_exit_location.is_empty() {
            format!("{} 对外出站", owner)
        } else {
            format!("{} → {}", owner, ctx.external_exit_location)
        };
        return (
            "external_proxy",
            format!("{} 代理出口", owner),
            exit,
            format!("由本机 {} 转发至远端服务器节点", owner),
            "第三方代理客户端出站".into(),
            true,
        );
    }

    // 4. 局域网内网通信
    if is_private_lan_ip(remote_ip) {
        return (
            "lan_local",
            "局域网内网".into(),
            format!("局域网直连（{}）", remote_ip),
            "与路由器、NAS 或同一局域网设备的本地通信".into(),
            "局域网内网".into(),
            true,
        );
    }

    // 4.5 精确比对源 IPv4 是否绑在外部虚拟接管网卡（如 singbox_tun -> 172.18.0.1）：
    // 只要连接从外部 TUN 网卡发出，即便 WinGate 代理正在运行也会被外部 TUN 截获；反之若从物理网卡发出则确认为直连。
    if ctx.external_tun_ips.contains(&local_ip) {
        let tun = ctx.external_tun_adapter.as_deref().unwrap_or("外部接管网卡");
        let exit = if ctx.external_exit_location.is_empty() {
            format!("经外部接管网卡 ({})", tun)
        } else {
            format!("经 {} → {}", tun, ctx.external_exit_location)
        };
        return (
            "external_proxy",
            format!("外部虚拟网卡 ({})", tun),
            exit,
            format!("连接通过「{}」的虚拟网卡 IP {} 发出，未经过本机系统代理", tun, local_ip),
            format!("外部接管网卡 ({})", tun),
            true,
        );
    }

    // 4.6 无具体虚拟网卡 IP 匹配时的兜底判定
    if !ctx.wingate_enabled && ctx.external_tun_ips.is_empty() {
        if let Some(tun) = ctx.external_tun_adapter.as_deref() {
            let exit = if ctx.external_exit_location.is_empty() {
                format!("经外部接管网卡 ({})", tun)
            } else {
                format!("经 {} → {}", tun, ctx.external_exit_location)
            };
            return (
                "external_proxy",
                format!("外部虚拟网卡 ({})", tun),
                exit,
                format!("当前电脑正由外部代理网卡「{}」接管分流", tun),
                format!("外部接管网卡 ({})", tun),
                true,
            );
        }
    }

    // 5. 直接通过物理网卡访问公网（不经任何代理）
    let nic = if ctx.active_adapter_name.is_empty() {
        "物理网卡".to_string()
    } else {
        ctx.active_adapter_name.clone()
    };
    let exit = if ctx.domestic_exit_location.is_empty() {
        format!("直连网卡 {}（不经代理）", nic)
    } else {
        format!("直连网卡 {} → {}", nic, ctx.domestic_exit_location)
    };
    (
        "direct_nic",
        "本机宽带直连".into(),
        exit,
        format!("直接经本机网卡「{}」访问外部网络，未走代理", nic),
        "宽带直连（绕过代理）".into(),
        true,
    )
}

pub fn is_private_lan_ip(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_broadcast() || ip.is_multicast()
}

fn classify_remote_port_service(
    ip: Ipv4Addr,
    port: u16,
    ext_proxy_owner: Option<&str>,
) -> String {
    if ip.is_loopback() {
        if let Some(owner) = ext_proxy_owner {
            return format!("转发给 {} (端口 {})", owner, port);
        }
        return format!("本地代理转发 (端口 {})", port);
    }
    match port {
        443 => "加密网页 / HTTPS".into(),
        80 => "普通网页 / HTTP".into(),
        53 => "域名解析".into(),
        22 => "远程终端 SSH".into(),
        3389 => "远程桌面 RDP".into(),
        445 => "文件共享 SMB".into(),
        8443 => "加密接口 8443".into(),
        7890 | 7897 | 10808 | 10809 => "代理节点通信".into(),
        _ => format!("远端服务 :{}", port),
    }
}

pub fn evaluate_port_security(
    protocol: &str,
    port: u16,
    is_local_only: bool,
    exe_name: &str,
) -> (String, &'static str, String) {
    let hint = match port {
        22 => "远程命令行 (SSH)",
        23 => "明文远程登录 (Telnet)",
        53 => "本地域名解析服务",
        80 => "网页服务 (HTTP)",
        135 => "Windows 系统远程组件 (RPC)",
        137 | 138 | 139 => "局域网旧版共享 (NetBIOS)",
        443 => "加密网页服务 (HTTPS)",
        445 => "Windows 局域网文件共享 (SMB)",
        1420 | 3000 | 5173 | 8080 => "本地开发预览服务",
        3306 => "MySQL 数据库",
        3389 => "Windows 远程桌面 (RDP)",
        5432 => "PostgreSQL 数据库",
        6379 => "Redis 缓存数据库",
        7890 | 7897 => "WinGate / 本地代理端口",
        10808 | 10809 => "本地代理软件端口",
        19090 => "WinGate 内部控制端口",
        27017 => "MongoDB 数据库",
        _ => {
            if exe_name.eq_ignore_ascii_case("svchost.exe")
                || exe_name.eq_ignore_ascii_case("System")
            {
                "Windows 系统服务端口"
            } else {
                "应用程序监听端口"
            }
        }
    }
    .to_string();

    if is_local_only {
        return (
            hint,
            "safe",
            "仅限本机内部访问，外部电脑与局域网均无法连入".into(),
        );
    }

    let is_high_risk_exposed = matches!(
        port,
        22 | 23 | 135 | 139 | 445 | 3306 | 3389 | 5432 | 6379 | 27017
    );

    if is_high_risk_exposed && protocol == "TCP" {
        return (
            hint,
            "high",
            "面向局域网/外部监听的敏感服务端口（如文件共享、远程桌面或数据库）".into(),
        );
    }

    (
        hint,
        "notice",
        "监听在所有网卡上，同局域网设备可访问此端口".into(),
    )
}

fn risk_rank(level: &str) -> u8 {
    match level {
        "high" => 3,
        "notice" => 2,
        _ => 1,
    }
}

fn utf16_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn is_conflict_tun_adapter_row(alias: &str, desc: &str) -> bool {
    let lower = format!("{} {}", alias, desc).to_lowercase();
    !lower.contains("wingatetakeover")
        && (lower.contains("singbox")
            || lower.contains("sing-tun")
            || lower.contains("wintun")
            || lower.contains("mihomo")
            || lower.contains("clash")
            || lower.contains("nekoray")
            || lower.contains("v2rayn"))
}

pub fn is_proxy_relay_daemon(lower_exe: &str) -> bool {
    matches!(
        lower_exe,
        "mihomo.exe"
            | "xray.exe"
            | "v2ray.exe"
            | "v2rayn.exe"
            | "sing-box.exe"
            | "clash.exe"
            | "clash-verge.exe"
            | "wingate.exe"
    )
}

pub fn is_physical_network_adapter(if_type: u32, alias: &str, desc: &str) -> bool {
    if if_type != 6 && if_type != 71 {
        return false;
    }
    let combined = format!("{} {}", alias, desc).to_lowercase();
    let excluded = [
        "loopback",
        "wfp",
        "qos packet scheduler",
        "filter",
        "lightweight",
        "miniport",
        "virtual",
        "vethernet",
        "hyper-v",
        "vmware",
        "virtualbox",
        "wintun",
        "wireguard",
        "tailscale",
        "zerotier",
        "tap-windows",
        "bluetooth",
        "npcap",
        "wsl",
        "teredo",
        "isatap",
    ];
    !excluded.iter().any(|kw| combined.contains(kw))
}

fn is_fallback_active_adapter(if_type: u32, alias: &str, desc: &str) -> bool {
    if if_type == 24 {
        return false;
    }
    let combined = format!("{} {}", alias, desc).to_lowercase();
    !combined.contains("loopback")
        && !combined.contains("wfp")
        && !combined.contains("qos packet scheduler")
        && !combined.contains("filter")
}

pub fn friendly_process_name(exe_name: &str) -> String {
    let lower = exe_name.to_lowercase();
    match lower.as_str() {
        "chrome.exe" => "Google Chrome 浏览器".into(),
        "msedge.exe" | "msedge_proxy.exe" | "msedge_pwa_launcher.exe" | "pwahelper.exe" => "Microsoft Edge 浏览器".into(),
        "firefox.exe" => "Firefox 浏览器".into(),
        "brave.exe" => "Brave 浏览器".into(),
        "wechat.exe" | "weixin.exe" | "wechatappex.exe" => "微信".into(),
        "qq.exe" | "qqnt.exe" | "tim.exe" => "QQ".into(),
        "workbuddy.exe" | "workbuddyai.exe" | "sandbox-center.exe" => "WorkBuddy".into(),
        "doubao.exe" | "doubao_proxy.exe" | "doubao_browser_proxy.exe" | "doubaolinkrouter.exe" => "豆包".into(),
        "doubaowork.exe" | "doubaowork_proxy.exe" | "doubaowork_browser_proxy.exe" => "豆包工作 (DoubaoWork)".into(),
        "qoder.exe" | "qoder cn.exe" | "qoder launcher.exe" | "qoder cn launcher.exe" => "Qoder".into(),
        "chatgpt.exe" => "ChatGPT".into(),
        "codex.exe" | "codex-app-server.exe" | "codex-command-runner.exe" => "Codex".into(),
        "antigravity.exe" | "language_server.exe" => "Antigravity".into(),
        "wps.exe" | "et.exe" | "wpp.exe" | "wpspdf.exe" | "wpscloudsvr.exe" | "promecefpluginhost.exe" => "WPS Office".into(),
        "dingtalk.exe" => "钉钉".into(),
        "feishu.exe" | "lark.exe" => "飞书".into(),
        "steam.exe" | "steamwebhelper.exe" => "Steam".into(),
        "epicgameslauncher.exe" => "Epic Games".into(),
        "v2rayn.exe" => "v2rayN".into(),
        "xray.exe" => "Xray 代理核心".into(),
        "v2ray.exe" => "V2Ray 代理核心".into(),
        "sing-box.exe" => "sing-box 代理核心".into(),
        "mihomo.exe" => "WinGate 加速核心".into(),
        "clash-verge.exe" => "Clash Verge".into(),
        "wingate.exe" => "WinGate".into(),
        "code.exe" => "VS Code".into(),
        "telegram.exe" => "Telegram".into(),
        "discord.exe" => "Discord".into(),
        "spotify.exe" => "Spotify".into(),
        "cloudmusic.exe" => "网易云音乐".into(),
        "qqmusic.exe" => "QQ 音乐".into(),
        "bilibili.exe" => "哔哩哔哩".into(),
        "douyin.exe" => "抖音".into(),
        "baidunetdisk.exe" => "百度网盘".into(),
        "aliyundrive.exe" => "阿里云盘".into(),
        "thunder.exe" => "迅雷".into(),
        "onedrive.exe" => "OneDrive".into(),
        "svchost.exe" => "Windows 系统服务".into(),
        "system" => "Windows 系统内核".into(),
        _ => exe_name
            .trim_end_matches(".exe")
            .trim_end_matches(".EXE")
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_adapter_filter_and_friendly_name() {
        assert!(is_physical_network_adapter(71, "WLAN", "Intel(R) Wi-Fi 6 AX201"));
        assert!(is_physical_network_adapter(6, "以太网", "Realtek PCIe GbE Family Controller"));
        assert!(!is_physical_network_adapter(6, "vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter"));
        assert!(!is_physical_network_adapter(6, "WLAN-WFP", "WFP Native MAC Layer LightWeight Filter"));
        assert_eq!(friendly_process_name("WeChat.exe"), "微信");
        assert_eq!(friendly_process_name("chrome.exe"), "Google Chrome 浏览器");
    }

    #[test]
    fn test_channel_classification_and_port_risk() {
        let mut ctx = ChannelContext {
            wingate_enabled: false,
            wingate_port: 7897,
            wingate_node_name: String::new(),
            external_proxy_port: Some(10808),
            external_tun_adapter: Some("singbox_tun".into()),
            external_tun_ips: vec![Ipv4Addr::new(172, 18, 0, 1)],
            external_exit_location: "🇯🇵 日本 东京".into(),
            domestic_exit_location: "🇨🇳 中国".into(),
            active_adapter_name: "WLAN".into(),
            ..Default::default()
        };

        let (cid, _, exit, _, _, show) = classify_connection_channel(
            "chrome.exe",
            "",
            Ipv4Addr::new(127, 0, 0, 1),
            Ipv4Addr::new(127, 0, 0, 1),
            10808,
            &ctx,
            Some("v2rayN"),
        );
        assert_eq!(cid, "external_proxy");
        assert!(exit.contains("v2rayN"));
        assert!(exit.contains("日本"));
        assert!(show);

        // 从物理网卡 192.168.31.20 发出时应识别为 direct_nic，不会被外部 TUN IP 误伤
        let (cid2, _, _, _, _, show2) = classify_connection_channel(
            "steam.exe",
            "",
            Ipv4Addr::new(192, 168, 31, 20),
            Ipv4Addr::new(104, 18, 1, 1),
            443,
            &ctx,
            None,
        );
        assert_eq!(cid2, "direct_nic");
        assert!(show2);

        // 从外部虚拟网卡 IP 172.18.0.1 发出的连接（例如 WorkBuddy 被 singbox_tun 截获），即便开启 WinGate 也准确识别为 external_proxy
        let (cid_tun, _, exit_tun, _, _, show_tun) = classify_connection_channel(
            "WorkBuddy.exe",
            r"C:\Program Files\WorkBuddy\WorkBuddy.exe",
            Ipv4Addr::new(172, 18, 0, 1),
            Ipv4Addr::new(111, 51, 158, 62),
            443,
            &ctx,
            None,
        );
        assert_eq!(cid_tun, "external_proxy");
        assert!(exit_tun.contains("singbox_tun"));
        assert!(show_tun);

        // 当 WinGate 开启且 msedge.exe 在直连白名单时，接入 127.0.0.1:7897 应准确归入 direct_nic 而非代理
        ctx.wingate_enabled = true;
        ctx.direct_apps.insert("msedge.exe".into());
        let (cid_edge, _, _, _, _, _) = classify_connection_channel(
            "msedge.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            Ipv4Addr::new(127, 0, 0, 1),
            Ipv4Addr::new(127, 0, 0, 1),
            7897,
            &ctx,
            None,
        );
        assert_eq!(cid_edge, "direct_nic");
        let (cid_chrome_wg, _, _, _, _, _) = classify_connection_channel(
            "chrome.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            Ipv4Addr::new(127, 0, 0, 1),
            Ipv4Addr::new(127, 0, 0, 1),
            7897,
            &ctx,
            None,
        );
        assert_eq!(cid_chrome_wg, "wingate_proxy");

        let (cid3, _, _, _, _, show3) = classify_connection_channel(
            "chrome.exe",
            "",
            Ipv4Addr::new(192, 168, 31, 20),
            Ipv4Addr::new(192, 168, 1, 1),
            80,
            &ctx,
            None,
        );
        assert_eq!(cid3, "lan_local");
        assert!(show3);

        let (_, risk_high, _) = evaluate_port_security("TCP", 445, false, "System");
        assert_eq!(risk_high, "high");
        let (_, risk_safe, _) = evaluate_port_security("TCP", 10808, true, "v2rayN.exe");
        assert_eq!(risk_safe, "safe");

        let v2_ports = vec![DetectedProxyPort {
            port: 10808,
            process_name: "xray.exe".into(),
            display_name: "v2rayN (Xray)".into(),
            protocol_hint: "socks5".into(),
        }];
        assert_eq!(
            LocalNetMonitor::describe_tun_owner("singbox_tun", &v2_ports),
            "v2rayN 的虚拟网卡（singbox_tun）"
        );
        assert_eq!(
            LocalNetMonitor::describe_tun_owner("singbox_tun", &[]),
            "sing-box 虚拟网卡（singbox_tun）"
        );
        assert_eq!(
            LocalNetMonitor::describe_tun_owner("Meta", &[]),
            "Clash / Mihomo 虚拟网卡（Meta）"
        );
    }

    #[test]
    fn test_local_net_monitor_readonly_sample() {
        let mut mon = LocalNetMonitor::new();
        let ctx = ChannelContext::default();
        let geo = OfflineGeoReader::load_from_paths(&[]);
        let dns = DnsCacheIndex::new();
        let s1 = mon.sample(&ctx, &geo, &dns);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let t = Instant::now();
        let s2 = mon.sample(&ctx, &geo, &dns);
        println!(
            "[实测] 采样耗时={}ms 网卡={:?} 下载={}B/s 上传={}B/s 新增={}B 联网软件={} 开放端口={} 连接={}",
            t.elapsed().as_millis(),
            s2.adapters.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
            s2.total_down_bps,
            s2.total_up_bps,
            s2.delta_down_bytes + s2.delta_up_bytes,
            s2.processes.len(),
            s2.open_ports.len(),
            s2.active_connections
        );
        assert_eq!(s1.total_down_bps, 0);
        assert_eq!(s1.total_up_bps, 0);
        assert!(!s2.adapters.is_empty());
        assert!(!s2.open_ports.is_empty());
        let (tun_name, tun_ips) = LocalNetMonitor::detect_conflict_tun_ipv4s();
        println!(
            "[实测] 外部接管网卡={:?} IPv4={:?}",
            tun_name, tun_ips
        );
        assert!(s2.adapters.len() <= 32);
        assert!(s2.open_ports.len() <= 100);
    }
}
