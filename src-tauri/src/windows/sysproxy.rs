use anyhow::Result;

#[cfg(windows)]
use anyhow::Context;
#[cfg(windows)]
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const INTERNET_SETTINGS_PATH: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

const DEFAULT_PROXY_OVERRIDE: &str = "localhost;*.localhost;tauri.localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct SystemProxyState {
    #[serde(default)]
    pub flags: Option<u32>,
    pub enabled: bool,
    pub server: String,
    pub override_list: String,
}

pub fn format_local_proxy_server(port: u16) -> String {
    format!("127.0.0.1:{}", port)
}

pub fn is_loopback_proxy(server: &str) -> bool {
    let lower = server.trim().to_lowercase();
    lower.starts_with("127.0.0.1:")
        || lower.starts_with("localhost:")
        || lower.contains("=127.0.0.1:")
}

/// 读取当前 Windows 系统代理状态
#[cfg(windows)]
pub fn read_system_proxy() -> Result<SystemProxyState> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey(INTERNET_SETTINGS_PATH)
        .context("无法读取 Windows 网络代理注册表项")?;

    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    let server: String = key.get_value("ProxyServer").unwrap_or_default();
    let override_list: String = key.get_value("ProxyOverride").unwrap_or_default();

    Ok(SystemProxyState {
        flags: None,
        enabled: enabled != 0,
        server,
        override_list,
    })
}

#[cfg(not(windows))]
pub fn read_system_proxy() -> Result<SystemProxyState> {
    Ok(SystemProxyState::default())
}

/// 通知 Windows WinINet 子系统立即刷新网络配置
#[cfg(windows)]
fn notify_internet_settings_changed() {
    use std::ptr;
    use windows_sys::Win32::Networking::WinInet::{
        InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
    };

    unsafe {
        InternetSetOptionW(
            ptr::null_mut(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            ptr::null_mut(),
            0,
        );
        InternetSetOptionW(ptr::null_mut(), INTERNET_OPTION_REFRESH, ptr::null_mut(), 0);
    }
}

/// 开启本机加速：将 Windows 系统代理指向本地监听端口
#[cfg(windows)]
pub fn enable_system_proxy(port: u16) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(INTERNET_SETTINGS_PATH)
        .context("无法打开 Windows 网络代理设置")?;

    let server = format_local_proxy_server(port);
    key.set_value("ProxyEnable", &1u32)
        .context("写入系统代理启用状态失败")?;
    key.set_value("ProxyServer", &server)
        .context("写入系统代理地址失败")?;
    key.set_value("ProxyOverride", &DEFAULT_PROXY_OVERRIDE)
        .context("写入本地地址直连列表失败")?;

    notify_internet_settings_changed();
    Ok(())
}

#[cfg(not(windows))]
pub fn enable_system_proxy(_port: u16) -> Result<()> {
    Ok(())
}

/// 彻底清除 Windows 系统代理，恢复直连（用于暂停加速、正常退出与一键网络急救）
#[cfg(windows)]
pub fn clear_system_proxy() -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(INTERNET_SETTINGS_PATH)
        .context("无法打开 Windows 网络代理设置")?;

    let current_server: String = key.get_value("ProxyServer").unwrap_or_default();
    key.set_value("ProxyEnable", &0u32)
        .context("关闭系统代理开关失败")?;

    if is_loopback_proxy(&current_server) {
        let _ = key.delete_value("ProxyServer");
    }

    notify_internet_settings_changed();
    Ok(())
}

#[cfg(not(windows))]
pub fn clear_system_proxy() -> Result<()> {
    Ok(())
}

/// 恢复强接管开启前保存的 Windows 系统代理状态（避免强接管关闭后破坏用户原有的外部客户端设置）
#[cfg(windows)]
pub fn restore_system_proxy(prev: &SystemProxyState) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(INTERNET_SETTINGS_PATH)
        .context("无法打开 Windows 网络代理设置")?;

    let flag: u32 = if prev.enabled { 1 } else { 0 };
    key.set_value("ProxyEnable", &flag)
        .context("恢复系统代理启用状态失败")?;
    key.set_value("ProxyServer", &prev.server)?;
    key.set_value("ProxyOverride", &prev.override_list)?;
    if let Some(flags) = prev.flags { connection_flags(Some(flags))?; }
    notify_internet_settings_changed();
    Ok(())
}

#[cfg(not(windows))]
pub fn restore_system_proxy(_prev: &SystemProxyState) -> Result<()> {
    Ok(())
}

/// WinINet 的默认 LAN 连接标志包含手动代理、PAC 和自动发现。
/// 只切换标志，保留原来的地址、脚本 URL 和例外列表。
#[cfg(windows)]
pub fn connection_flags(update: Option<u32>) -> Result<u32> {
    use std::{mem::size_of, ptr};
    use windows_sys::Win32::Networking::WinInet::{
        InternetQueryOptionW, InternetSetOptionW, INTERNET_OPTION_PER_CONNECTION_OPTION,
        INTERNET_PER_CONN_FLAGS, INTERNET_PER_CONN_FLAGS_UI, INTERNET_PER_CONN_OPTIONW,
        INTERNET_PER_CONN_OPTIONW_0, INTERNET_PER_CONN_OPTION_LISTW,
    };
    let mut option = INTERNET_PER_CONN_OPTIONW {
        dwOption: if update.is_some() { INTERNET_PER_CONN_FLAGS } else { INTERNET_PER_CONN_FLAGS_UI },
        Value: INTERNET_PER_CONN_OPTIONW_0 { dwValue: update.unwrap_or_default() },
    };
    let mut size = size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
    let mut list = INTERNET_PER_CONN_OPTION_LISTW {
        dwSize: size, pszConnection: ptr::null_mut(), dwOptionCount: 1,
        dwOptionError: 0, pOptions: &mut option,
    };
    let buffer = (&mut list as *mut INTERNET_PER_CONN_OPTION_LISTW).cast();
    // 使用 DWORD 类型选项，WinINet 不分配字符串或其他需要释放的内存。
    let ok = unsafe {
        if update.is_some() {
            InternetSetOptionW(ptr::null(), INTERNET_OPTION_PER_CONNECTION_OPTION, buffer, size)
        } else {
            InternetQueryOptionW(ptr::null(), INTERNET_OPTION_PER_CONNECTION_OPTION, buffer, &mut size)
        }
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("读写 Windows 代理设置失败");
    }
    if update.is_some() { notify_internet_settings_changed(); }
    Ok(unsafe { option.Value.dwValue })
}

#[cfg(not(windows))]
pub fn connection_flags(_update: Option<u32>) -> Result<u32> {
    anyhow::bail!("直连开关需要 Windows")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_proxy_server_helpers() {
        assert_eq!(format_local_proxy_server(7897), "127.0.0.1:7897");
        assert!(is_loopback_proxy("127.0.0.1:7897"));
        assert!(is_loopback_proxy("http=127.0.0.1:7897;https=127.0.0.1:7897"));
        assert!(!is_loopback_proxy("192.168.1.10:8080"));
    }
}
