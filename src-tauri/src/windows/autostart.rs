use std::net::UdpSocket;

use anyhow::Result;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const APP_VALUE_NAME: &str = "WinGate";
#[cfg(windows)]
const TASK_NAME: &str = "WinGateAutoStart";

/// 检测当前进程是否真正具备 Windows 管理员权限（纯 Win32 Token 查询，零副作用）
#[cfg(windows)]
pub fn is_process_elevated() -> bool {
    use std::mem::size_of;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 || token.is_null() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_process_elevated() -> bool {
    true
}

/// 进程级单实例互斥体，防止重复双击启动多个实例抢占数据库与 WebView2 目录；
/// 若检测到已有实例在后台托盘运行，自动将其主窗口唤醒置顶后退出当前重复实例。
#[cfg(windows)]
pub fn try_acquire_single_instance() -> bool {
    use std::ptr;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let name: Vec<u16> = "Local\\WinGate_Desktop_SingleInstance_V1\0"
        .encode_utf16()
        .collect();
    unsafe {
        let handle = CreateMutexW(ptr::null(), 1, name.as_ptr());
        if handle.is_null() {
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let title: Vec<u16> = "WinGate\0".encode_utf16().collect();
            let hwnd = FindWindowW(ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
            return false;
        }
        true
    }
}

#[cfg(not(windows))]
pub fn try_acquire_single_instance() -> bool {
    true
}

/// 获取当前电脑首选局域网 IPv4 地址（仅查询本地路由表，不发出任何网络数据包）
pub fn detect_local_lan_ip() -> String {
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("223.5.5.5:53").is_ok() {
            if let Ok(addr) = socket.local_addr() {
                let ip = addr.ip().to_string();
                if ip != "0.0.0.0" && !ip.starts_with("127.") {
                    return ip;
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

/// 设置或取消 Windows 开机静默自启动（启动后自动放入右下角托盘，不弹窗打扰）：
/// 管理员权限下优先注册系统任务计划程序（/RL HIGHEST，开机免 UAC 弹窗静默进托盘），
/// 若受限则自动回退到当前用户注册表启动项。
#[cfg(windows)]
pub fn set_auto_start(enabled: bool) -> Result<()> {
    use anyhow::Context;
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUN_KEY_PATH)
        .context("无法访问 Windows 开机启动设置")?;

    if enabled {
        let exe = std::env::current_exe().context("无法获取当前程序路径")?;
        let cmd = format!("\"{}\" --silent", exe.display());

        if is_process_elevated() {
            let task_out = Command::new("schtasks")
                .args([
                    "/Create",
                    "/TN",
                    TASK_NAME,
                    "/SC",
                    "ONLOGON",
                    "/RL",
                    "HIGHEST",
                    "/F",
                    "/TR",
                    &cmd,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();

            if matches!(task_out, Ok(ref out) if out.status.success()) {
                let _ = key.delete_value(APP_VALUE_NAME);
                return Ok(());
            }
        }

        key.set_value(APP_VALUE_NAME, &cmd)
            .context("写入开机自启动项失败")?;
    } else {
        let _ = Command::new("schtasks")
            .args(["/Delete", "/TN", TASK_NAME, "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        let _ = key.delete_value(APP_VALUE_NAME);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_auto_start(_enabled: bool) -> Result<()> {
    Ok(())
}

#[cfg(windows)]
pub fn is_auto_start_enabled() -> bool {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey(RUN_KEY_PATH) {
        if key.get_value::<String, _>(APP_VALUE_NAME).is_ok() {
            return true;
        }
    }

    if let Ok(out) = Command::new("schtasks")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        if out.status.success() {
            return true;
        }
    }

    false
}

#[cfg(not(windows))]
pub fn is_auto_start_enabled() -> bool {
    false
}
