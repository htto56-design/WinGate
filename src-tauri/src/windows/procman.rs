use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use chrono::Local;

use crate::config::synthesizer::sanitize_path_rule;
use crate::models::{
    BackgroundProcessGroup, BackgroundProcessItem, BackgroundScanReport, TelemetrySnapshot,
    TerminateGroupResult, WidgetsUninstallResult,
};
use crate::windows::netmon::friendly_process_name;

/// 原始进程信息快照（支持 Win32 实采及单元测试注入）
#[derive(Debug, Clone, Default)]
pub struct RawProcessInfo {
    pub created: u64,
    pub pid: u32,
    pub parent_pid: u32,
    /// Windows 会话 ID：Session 0 为系统底层服务会话（严禁普通清理误杀），>= 1 为当前桌面用户会话
    pub session_id: u32,
    pub name: String,
    pub exe_path: String,
    pub memory_bytes: u64,
    pub has_window: bool,
}

const PROTECTED_SYSTEM_EXES: &[&str] = &[
    "system",
    "secure system",
    "registry",
    "idle",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "ngciso.exe",
    "winlogon.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "explorer.exe",
    "svchost.exe",
    "taskhostw.exe",
    "runtimebroker.exe",
    "ctfmon.exe",
    "chsime.exe",
    "conhost.exe",
    "searchhost.exe",
    "searchindexer.exe",
    "searchfilterhost.exe",
    "searchprotocolhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "applicationframehost.exe",
    "shellhost.exe",
    "systemsettings.exe",
    "msmpeng.exe",
    "mpdefendercoreservice.exe",
    "defenderaiplatformhost.exe",
    "defendersessionhelper.exe",
    "nissrv.exe",
    "securityhealthservice.exe",
    "securityhealthsystray.exe",
    "audiodg.exe",
    "wmiprvse.exe",
    "unsecapp.exe",
    "spoolsv.exe",
    "dllhost.exe",
    "dashost.exe",
    "smartscreen.exe",
    "useroobebroker.exe",
    "rundll32.exe",
    "tabtip.exe",
    "tabtip32.exe",
    "lockapp.exe",
    "taskmgr.exe",
    "sppsvc.exe",
    "trustedinstaller.exe",
    "aggregatorhost.exe",
    "officeclicktorun.exe",
    "officec2rclient.exe",
    "wslservice.exe",
    "wudfhost.exe",
    "wudfcompanionhost.exe",
    "pushnotificationslongrunningtask.exe",
    // 显卡、声卡、触控板与华硕笔记本热键/电源/高刷显示切换核心助手（误关会导致快捷键、独显热插拔或声音异常）
    "amdppkgsvc.exe",
    "amdadlxserv.exe",
    "amdfendrsr.exe",
    "atiesrxx.exe",
    "atieclxx.exe",
    "nvdisplay.container.exe",
    "rtkauduservice64.exe",
    "rtkbtmansrv.exe",
    "igfxem.exe",
    "igfxhk.exe",
    "igfxtray.exe",
    "asushotkey.exe",
    "atk-hub-service.exe",
    "ashotplugctrl.exe",
    "asussmartdisplaycontrol.exe",
    "asmonitorcontrol.exe",
    "acpowernotification.exe",
    "asusoptimization.exe",
    "asusoptimizationstartuptask.exe",
    "asusptpservice.exe",
    "asusswitch.exe",
    "armourycratecontrolinterface.exe",
];

/// 主力桌面应用（浏览器、编辑器、聊天、办公主程序等）：哪怕无可见顶层窗口或最小化到托盘，也不划入「不重要后台」，防止一键清理全部不重要时误关
const PRIMARY_DESKTOP_EXES: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "vivaldi.exe",
    "opera.exe",
    "wechat.exe",
    "weixin.exe",
    "qq.exe",
    "qqnt.exe",
    "tim.exe",
    "dingtalk.exe",
    "feishu.exe",
    "lark.exe",
    "telegram.exe",
    "discord.exe",
    "slack.exe",
    "obsidian.exe",
    "code.exe",
    "cursor.exe",
    "antigravity.exe",
    "workbuddy.exe",
    "workbuddyai.exe",
    "doubao.exe",
    "doubaowork.exe",
    "qoder.exe",
    "qoder cn.exe",
    "devenv.exe",
    "idea64.exe",
    "steam.exe",
    "spotify.exe",
    "cloudmusic.exe",
    "qqmusic.exe",
];

const DEV_TELEMETRY_BG_EXES: &[&str] = &[
    "vctip.exe",
    "perfwatson2.exe",
    "servicehub.host.dotnet.x64.exe",
    "microsoft.servicehub.controller.exe",
];

const PROTECTED_PROXY_EXES: &[&str] = &[
    "wingate.exe",
    "mihomo.exe",
    "xray.exe",
    "v2ray.exe",
    "v2rayn.exe",
    "sing-box.exe",
    "clash.exe",
    "clash-verge.exe",
];

/// 通用脚本/命令行与崩溃收集共享宿主程序：不写入全局 `PROCESS-NAME` 白名单，避免连带影响其他软件；改用所属软件目录规则匹配
const SHARED_RUNTIME_HOSTS: &[&str] = &[
    "node.exe",
    "python.exe",
    "pythonw.exe",
    "java.exe",
    "javaw.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "rundll32.exe",
    "crashpad_handler.exe",
    "extension-host.exe",
];

pub(crate) const WPS_BG_EXES: &[&str] = &[
    "wpscloudsvr.exe",
    "promecefpluginhost.exe",
    "wpscenter.exe",
    "wpsupdate.exe",
    "wpsnotify.exe",
    "ksolaunch.exe",
    "ksomisc.exe",
    "kprometask.exe",
    "ktask.exe",
    "wpscloudlaunch.exe",
    "wpsbox.exe",
    "wpsdrive.exe",
    "wpsrender.exe",
    "qingbangong.exe",
    "kdocs.exe",
];

pub(crate) const WPS_MAIN_EXES: &[&str] = &["wps.exe", "et.exe", "wpp.exe", "wpspdf.exe"];

const OFFICE_BG_EXES: &[&str] = &[
    "sdxhelper.exe",
    "officesvcmgr.exe",
    "msoia.exe",
    "officebackgroundtaskhandler.exe",
];

const WIN_WIDGET_EXES: &[&str] = &[
    "widgetboard.exe",
    "widgetservice.exe",
    "microsoftstartfeedprovider.exe",
    "widgets.exe",
];

const WIN_PHONE_EXES: &[&str] = &[
    "phoneexperiencehost.exe",
    "crossdeviceresume.exe",
    "yourphone.exe",
];

/// 用户明确指定严禁杀后台的常驻工具与远程控制（TranslucentTB、EarTrumpet、网易 UU 远程 GameViewer 全家桶）：
/// 内核级拒绝 TerminateProcess，连带其安装目录与衍生子进程一律锁定保护（can_terminate = false）
pub fn is_protected_keepalive_app(exe_name: &str, exe_path: &str) -> bool {
    let lower_name = exe_name.trim().to_lowercase();
    if lower_name == "translucenttb.exe"
        || lower_name == "eartrumpet.exe"
        || lower_name.starts_with("gameviewer")
        || lower_name == "uuyc-cli.exe"
        || lower_name == "uuyc-mux.exe"
    {
        return true;
    }
    let lower_path = exe_path.trim().to_lowercase().replace('/', "\\");
    lower_path.contains(r"\translucenttb\")
        || lower_path.contains("translucenttb_")
        || lower_path.contains(r"\eartrumpet\")
        || lower_path.contains("eartrumpet_")
        || lower_path.contains(r"\gameviewer\")
}

/// 收集常驻免杀工具（TranslucentTB / EarTrumpet / GameViewer）及其全部后代子进程 PID
pub fn collect_keepalive_tree_pids(procs: &[RawProcessInfo]) -> HashSet<u32> {
    let mut tree: HashSet<u32> = procs
        .iter()
        .filter(|p| p.pid > 4 && is_protected_keepalive_app(&p.name, &p.exe_path))
        .map(|p| p.pid)
        .collect();
    if tree.is_empty() {
        return tree;
    }
    loop {
        let mut added = false;
        for p in procs {
            if p.pid > 4 && tree.contains(&p.parent_pid) && tree.insert(p.pid) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    tree
}

/// 合并 WinGate 自身进程树与常驻免杀工具进程树
pub fn collect_protected_tree_pids(root_pid: u32, procs: &[RawProcessInfo]) -> HashSet<u32> {
    let mut tree = collect_descendant_pids(root_pid, procs);
    tree.extend(collect_keepalive_tree_pids(procs));
    tree
}

/// 其他常见远程控制组件（归入 normal 常驻工具，排除在自动清理之外）
const REMOTE_CONTROL_EXES: &[&str] = &[
    "todesk.exe",
    "sunloginclient.exe",
    "rustdesk.exe",
    "anydesk.exe",
    "teamviewer.exe",
    "parsec.exe",
];

/// 其他常见截图、搜索、快捷启动等托盘常驻工具（排除在自动清理之外）
const DESKTOP_TRAY_UTILITY_EXES: &[&str] = &[
    "snipaste.exe",
    "pixpin.exe",
    "everything.exe",
    "ditto.exe",
    "sharex.exe",
    "listary.exe",
    "trafficmonitor.exe",
    "utools.exe",
    "quicker.exe",
    "autohotkey.exe",
    "autohotkey64.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
];

/// 华硕控制中心与神光同步用户态组件（归入 normal 常驻软件，仅更新推送代理放入 unimportant）
const ASUS_SUITE_EXES: &[&str] = &[
    "armourycrate.exe",
    "armourycrate.usersessionhelper.exe",
    "asus_framework.exe",
    "aacambientlighting.exe",
    "armourysocketserver.exe",
    "armouryswagent.exe",
    "wakegpu.exe",
];

const ASUS_UPDATER_EXES: &[&str] = &["asussoftwaremanageragent.exe"];

/// NVIDIA 显卡控制面板容器与游戏内录屏叠加层（退出会导致 Alt+Z 录屏失效，归入 normal 常驻软件由用户按需决定）
const NVIDIA_SUITE_EXES: &[&str] = &[
    "nvidia overlay.exe",
    "nvsphelper64.exe",
    "nvidia share.exe",
    "nvcontainer.exe",
    "nvidia app.exe",
];

const VIDEO_CLIENT_BG_EXES: &[&str] = &[
    "qykernel.exe",
    "qiyiservice.exe",
    "ikuacc.exe",
];

const ADOBE_BG_EXES: &[&str] = &[
    "adobearm.exe",
    "adobeipcbroker.exe",
    "cclibrary.exe",
    "ccxprocess.exe",
    "coresync.exe",
    "agsservice.exe",
    "adobeupdateservice.exe",
    "creative cloud helper.exe",
];

const BAIDU_BG_EXES: &[&str] = &[
    "baidunetdiskhost.exe",
    "baidunetdiskrender.exe",
    "yundetectservice.exe",
];

const THUNDER_BG_EXES: &[&str] = &[
    "thunderplatform.exe",
    "xlserviceplatform.exe",
    "thunderfw.exe",
];

const TENCENT_BG_EXES: &[&str] = &[
    "txplatform.exe",
    "qqliveupdate.exe",
    "qqmusicup.exe",
    "tgp_daemon.exe",
    "wegame_daemon.exe",
];

/// 判断进程是否受严格保护（内核、Session 0 系统服务、驱动热键服务、常驻免杀工具 TranslucentTB/EarTrumpet/GameViewer、WinGate 自身进程树及各类代理核心均严禁退出）
pub fn is_protected_process(
    pid: u32,
    session_id: u32,
    exe_name: &str,
    exe_path: &str,
    memory_bytes: u64,
    protected_tree_pids: &HashSet<u32>,
) -> bool {
    // Windows Session 0 专属于系统底层服务与驱动守护进程，一律严格保护避免误杀或触发服务反复拉起
    if pid <= 4 || session_id == 0 || protected_tree_pids.contains(&pid) {
        return true;
    }
    if is_protected_keepalive_app(exe_name, exe_path) {
        return true;
    }
    let lower_name = exe_name.trim().to_lowercase();
    if PROTECTED_PROXY_EXES.contains(&lower_name.as_str())
        || PROTECTED_SYSTEM_EXES.contains(&lower_name.as_str())
    {
        return true;
    }
    let lower_path = exe_path.trim().to_lowercase().replace('/', "\\");
    if lower_path.is_empty() && memory_bytes == 0 {
        return true;
    }
    if lower_path.contains(r"\windows defender\")
        || lower_path.contains(r"\microsoft shared\")
        || lower_path.contains(r"\driverstore\filerepository\")
        || lower_path.starts_with(r"c:\windows\system32\")
        || lower_path.starts_with(r"c:\windows\syswow64\")
        || lower_path.starts_with(r"c:\windows\systemapps\")
        || lower_path.contains(r"\windowsapps\microsoftwindows.client.cbs_")
        || lower_path.contains(r"\windowsapps\microsoft.windows.startmenuexperiencehost_")
    {
        return true;
    }
    false
}

/// 递归找出指定根 PID 及其全部活跃后代子进程 PID（用于保护 WinGate 自身及其内置 WebView / mihomo 子进程）
pub fn collect_descendant_pids(root_pid: u32, procs: &[RawProcessInfo]) -> HashSet<u32> {
    let mut tree = HashSet::new();
    tree.insert(root_pid);
    loop {
        let mut added = false;
        for p in procs {
            if tree.contains(&p.parent_pid) && tree.insert(p.pid) {
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    tree
}

#[derive(Debug, Clone)]
struct GroupMeta {
    group_id: String,
    title: String,
    reason: String,
    importance: String,
    can_terminate: bool,
}

fn match_known_family_meta(
    proc: &RawProcessInfo,
    protected: bool,
    self_tree: &HashSet<u32>,
    keepalive_tree: &HashSet<u32>,
    by_pid: &HashMap<u32, &RawProcessInfo>,
) -> Option<GroupMeta> {
    let lower_name = proc.name.to_lowercase();
    let lower_path = proc.exe_path.to_lowercase();

    if protected {
        if self_tree.contains(&proc.pid)
            || lower_name == "wingate.exe"
            || lower_name == "mihomo.exe"
        {
            return Some(GroupMeta {
                group_id: "protected_wingate".into(),
                title: "WinGate 自身与加速引擎".into(),
                reason: "保障当前界面运行与网络分流的必要进程，受保护不可退出".into(),
                importance: "protected".into(),
                can_terminate: false,
            });
        }
        if keepalive_tree.contains(&proc.pid)
            || is_protected_keepalive_app(&proc.name, &proc.exe_path)
        {
            return Some(GroupMeta {
                group_id: "protected_keepalive".into(),
                title: "常驻工具与网易 UU 远程（锁定保护）".into(),
                reason: "包含 TranslucentTB、EarTrumpet 与网易 UU 远程（GameViewer 全套服务及子进程），已锁定免杀保护，绝不退出后台".into(),
                importance: "protected".into(),
                can_terminate: false,
            });
        }
        if PROTECTED_PROXY_EXES.contains(&lower_name.as_str()) {
            return Some(GroupMeta {
                group_id: "protected_proxy".into(),
                title: "本机其他代理软件核心".into(),
                reason: "当前电脑使用的代理客户端进程，避免断网风险受保护".into(),
                importance: "protected".into(),
                can_terminate: false,
            });
        }
        return Some(GroupMeta {
            group_id: "protected_windows".into(),
            title: "Windows 系统核心组件".into(),
            reason: "维持系统桌面、网络与安全防护的底层组件，受保护不可退出".into(),
            importance: "protected".into(),
            can_terminate: false,
        });
    }

    // 检查祖先链（最多 8 层）是否归属于明确的家族（例如 WorkBuddy 或 Windows 小组件派生的 node / webview2 子进程）
    let mut cur_ppid = proc.parent_pid;
    for _ in 0..8 {
        if let Some(parent) = by_pid.get(&cur_ppid) {
            let p_name = parent.name.to_lowercase();
            let p_path = parent.exe_path.to_lowercase();
            if p_name == "workbuddy.exe"
                || p_path.contains(r"\workbuddy\")
                || p_path.contains(r"\.workbuddy\")
            {
                return Some(GroupMeta {
                    group_id: "app_workbuddy".into(),
                    title: "WorkBuddy".into(),
                    reason: "WorkBuddy 主程序及其沙盒、编辑器与本地工具子进程".into(),
                    importance: "normal".into(),
                    can_terminate: true,
                });
            }
            if WIN_WIDGET_EXES.contains(&p_name.as_str()) {
                return Some(GroupMeta {
                    group_id: "unimportant_win_widgets".into(),
                    title: "Windows 小组件与资讯推送".into(),
                    reason: "任务栏天气、新闻与 WebView 渲染后台，退出不影响系统核心".into(),
                    importance: "unimportant".into(),
                    can_terminate: true,
                });
            }
            if WPS_BG_EXES.contains(&p_name.as_str()) {
                return Some(GroupMeta {
                    group_id: "unimportant_wps_bg".into(),
                    title: "WPS 延伸后台服务".into(),
                    reason: "WPS 延伸的云同步、升级及弹窗常驻服务，关闭文档后仍会驻留".into(),
                    importance: "unimportant".into(),
                    can_terminate: true,
                });
            }
            if PROTECTED_SYSTEM_EXES.contains(&p_name.as_str()) && lower_name == "msedgewebview2.exe" {
                return Some(GroupMeta {
                    group_id: "protected_windows".into(),
                    title: "Windows 系统核心组件".into(),
                    reason: "维持系统桌面、搜索与安全防护的底层组件，受保护不可退出".into(),
                    importance: "protected".into(),
                    can_terminate: false,
                });
            }
            if ASUS_SUITE_EXES.contains(&p_name.as_str()) {
                return Some(GroupMeta {
                    group_id: "app_asus_suite".into(),
                    title: "华硕奥创控制中心与灯效".into(),
                    reason: "华硕设备性能模式与神光同步控制组件，保留在日常软件列表中避免误关".into(),
                    importance: "normal".into(),
                    can_terminate: true,
                });
            }
            if cur_ppid == parent.parent_pid || parent.parent_pid <= 4 {
                break;
            }
            cur_ppid = parent.parent_pid;
        } else {
            break;
        }
    }

    // 直接匹配已知软件/不重要服务规则
    if lower_name == "workbuddy.exe"
        || lower_path.contains(r"\workbuddy\")
        || lower_path.contains(r"\.workbuddy\")
    {
        return Some(GroupMeta {
            group_id: "app_workbuddy".into(),
            title: "WorkBuddy".into(),
            reason: "WorkBuddy 主程序及其沙盒、编辑器与本地工具子进程".into(),
            importance: "normal".into(),
            can_terminate: true,
        });
    }

    if WPS_BG_EXES.contains(&lower_name.as_str())
        || ((lower_path.contains(r"\kingsoft\") || lower_path.contains(r"\wps office\"))
            && !proc.has_window
            && !WPS_MAIN_EXES.contains(&lower_name.as_str()))
    {
        return Some(GroupMeta {
            group_id: "unimportant_wps_bg".into(),
            title: "WPS 延伸后台服务".into(),
            reason: "WPS 延伸的云同步、升级及弹窗常驻服务，关闭文档后仍会驻留".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if WPS_MAIN_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: if proc.has_window {
                "app_wps_main".into()
            } else {
                "unimportant_wps_bg".into()
            },
            title: if proc.has_window {
                "WPS Office 主程序".into()
            } else {
                "WPS 延伸后台服务".into()
            },
            reason: if proc.has_window {
                "正在编辑文档的 WPS 主窗口".into()
            } else {
                "WPS 延伸的云同步、升级及弹窗常驻服务，关闭文档后仍会驻留".into()
            },
            importance: if proc.has_window {
                "normal".into()
            } else {
                "unimportant".into()
            },
            can_terminate: true,
        });
    }

    if OFFICE_BG_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "unimportant_office_bg".into(),
            title: "Microsoft Office 后台助手".into(),
            reason: "Office 自动更新与遥测预加载助手，可安全关闭".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if WIN_WIDGET_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "unimportant_win_widgets".into(),
            title: "Windows 小组件与资讯推送".into(),
            reason: "任务栏天气、新闻与小组件后台服务，可安全关闭".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if WIN_PHONE_EXES.contains(&lower_name.as_str()) && !proc.has_window {
        return Some(GroupMeta {
            group_id: "unimportant_win_phone".into(),
            title: "微软手机连接延伸后台".into(),
            reason: "未打开界面时驻留的手机互联后台进程，不用手机跨屏时可放心关闭".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if ASUS_UPDATER_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "unimportant_asus_updater".into(),
            title: "华硕软件更新推送助手".into(),
            reason: "后台检查软件更新与消息推送的辅助进程，退出不影响热键与硬件控制".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if REMOTE_CONTROL_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "app_remote_control".into(),
            title: "远程控制与串流服务".into(),
            reason: "远程桌面或远控被控端常驻进程，退出会中断远程连接，已排除在自动清理之外".into(),
            importance: "normal".into(),
            can_terminate: true,
        });
    }
    if DESKTOP_TRAY_UTILITY_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: format!("app_tray_{}", lower_name.trim_end_matches(".exe")),
            title: friendly_process_name(&proc.name),
            reason: "任务栏透明、音量混音或快捷工具托盘常驻程序，已排除在自动清理之外".into(),
            importance: "normal".into(),
            can_terminate: true,
        });
    }
    if ASUS_SUITE_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "app_asus_suite".into(),
            title: "华硕奥创控制中心与灯效".into(),
            reason: "华硕设备控制中心与神光同步组件，已排除在自动清理之外".into(),
            importance: "normal".into(),
            can_terminate: true,
        });
    }
    if NVIDIA_SUITE_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "app_nvidia_suite".into(),
            title: "NVIDIA 显卡应用与游戏叠加层".into(),
            reason: "显卡录屏叠加层（Alt+Z）与控制面板状态容器，保留在常驻软件中按需管理".into(),
            importance: "normal".into(),
            can_terminate: true,
        });
    }
    if VIDEO_CLIENT_BG_EXES.contains(&lower_name.as_str()) && !proc.has_window {
        return Some(GroupMeta {
            group_id: "unimportant_video_bg".into(),
            title: "视频客户端P2P加速驻留".into(),
            reason: "关闭视频主窗口后仍驻留上传带宽的加速进程，可安全关闭".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if ADOBE_BG_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "unimportant_adobe_bg".into(),
            title: "Adobe 后台同步与更新".into(),
            reason: "Creative Cloud 后台字体、云同步与自动更新进程".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if BAIDU_BG_EXES.contains(&lower_name.as_str())
        || (lower_name == "baidunetdisk.exe" && !proc.has_window)
    {
        return Some(GroupMeta {
            group_id: "unimportant_baidunetdisk_bg".into(),
            title: "百度网盘后台驻留".into(),
            reason: "网盘 P2P 上传与上传检测常驻后台".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if THUNDER_BG_EXES.contains(&lower_name.as_str())
        || (lower_name == "thunder.exe" && !proc.has_window)
    {
        return Some(GroupMeta {
            group_id: "unimportant_thunder_bg".into(),
            title: "迅雷后台下载平台".into(),
            reason: "关闭主界面后仍驻留联网的下载服务".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if TENCENT_BG_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "unimportant_tencent_bg".into(),
            title: "腾讯平台更新/加速驻留".into(),
            reason: "游戏或视频客户端延伸出来的后台驻留组件".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    if DEV_TELEMETRY_BG_EXES.contains(&lower_name.as_str()) {
        return Some(GroupMeta {
            group_id: "unimportant_dev_telemetry".into(),
            title: "开发工具遥测与体验反馈后台".into(),
            reason: "后台统计反馈进程，退出不影响正常编码与软件使用".into(),
            importance: "unimportant".into(),
            can_terminate: true,
        });
    }
    None
}

/// 从可执行文件路径推导归属根目录（尽量把同一套软件及内部子模块合并为一组）
fn extract_app_root_dir(exe_path: &str) -> Option<(String, String)> {
    let norm = exe_path.trim().replace('/', "\\");
    let dir = Path::new(&norm).parent()?.to_str()?;
    let segments: Vec<&str> = dir.split('\\').filter(|s| !s.is_empty()).collect();
    if segments.len() < 3 {
        return None;
    }
    let s1 = segments[1].to_lowercase();
    if s1 == "windows" {
        return None;
    }
    if s1 == "program files" || s1 == "program files (x86)" {
        // e.g. C:\Program Files\Google\Chrome\Application -> 保留前 4 段以区分 Microsoft\Edge vs Microsoft\Office
        let take = if segments.len() >= 4 && !is_internal_subdir(segments[3]) {
            4
        } else {
            3
        };
        let root = segments[..take.min(segments.len())].join("\\");
        let label = segments[take.min(segments.len()) - 1].to_string();
        return Some((root, label));
    }
    if s1 == "users" && segments.len() >= 5 {
        let s3 = segments[3].to_lowercase();
        if s3 == "appdata" && segments.len() >= 6 {
            let s5 = segments[5].to_lowercase();
            if s5 == "programs" && segments.len() >= 7 {
                let root = segments[..7].join("\\");
                return Some((root, segments[6].to_string()));
            }
            let root = segments[..6].join("\\");
            return Some((root, segments[5].to_string()));
        }
        // 形如 C:\Users\alice\.workbuddy\...
        let root = segments[..4].join("\\");
        return Some((root, segments[3].to_string()));
    }
    let root = segments[..3].join("\\");
    Some((root, segments[2].to_string()))
}

fn is_internal_subdir(seg: &str) -> bool {
    let lower = seg.to_lowercase();
    matches!(
        lower.as_str(),
        "application" | "bin" | "resources" | "app" | "win64" | "x64" | "x86"
    ) || lower.starts_with("1.")
        || lower.starts_with("2.")
        || lower.starts_with("v1")
}

/// 仅针对文件名明确以 update / updater 结尾的纯软件后台升级检查器返回 true，绝不误判 tray / service / helper
fn is_strict_standalone_updater(lower_name: &str) -> bool {
    let stem = lower_name.trim_end_matches(".exe");
    stem.ends_with("updater")
        || stem.ends_with("update")
        || stem == "googleupdate"
        || stem == "microsoftedgeupdate"
        || stem == "braveupdate"
}

fn clean_family_label(raw: &str, fallback_exe: &str) -> String {
    if raw.contains('_') && raw.contains("__") {
        // Store package format like "OpenAI.Codex_26.1120.6357.0_x64__..."
        if let Some(pkg) = raw.split('_').next() {
            if let Some((_, short)) = pkg.split_once('.') {
                return short.to_string();
            }
            return pkg.to_string();
        }
    }
    let f = friendly_process_name(fallback_exe);
    if f.eq_ignore_ascii_case(fallback_exe.trim_end_matches(".exe")) && raw.len() >= 2 {
        raw.trim_start_matches('.').to_string()
    } else {
        f
    }
}

/// 判断给定目录列表中有哪些安全的专用目录规则可作为白名单（去掉太宽的系统目录，并用父目录去重子目录）
pub fn compact_safe_path_rules(dirs: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut cleaned: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for d in dirs {
        let s = sanitize_path_rule(&d);
        if !s.is_empty() && seen.insert(s.to_lowercase()) {
            cleaned.push(s);
        }
    }
    cleaned.sort_by_key(|d| d.len());
    let mut result: Vec<String> = Vec::new();
    for d in cleaned {
        let lower_d = d.to_lowercase();
        let covered_by_parent = result.iter().any(|parent| {
            let lp = parent.to_lowercase();
            lower_d == lp || lower_d.starts_with(&format!("{}\\", lp))
        });
        if !covered_by_parent {
            result.push(d);
        }
    }
    result
}

/// 纯函数扫描分类器：将进程原始快照 + 直连名单 + 遥测聚合为「后台管理」全景分组报告
pub fn classify_and_group_processes(
    raw_procs: &[RawProcessInfo],
    self_pid: u32,
    active_direct_apps: &[String],
    active_direct_paths: &[String],
    telemetry: &TelemetrySnapshot,
) -> BackgroundScanReport {
    let self_tree = collect_descendant_pids(self_pid, raw_procs);
    let keepalive_tree = collect_keepalive_tree_pids(raw_procs);
    let mut protected_tree = self_tree.clone();
    protected_tree.extend(keepalive_tree.iter().copied());
    let by_pid: HashMap<u32, &RawProcessInfo> =
        raw_procs.iter().map(|p| (p.pid, p)).collect();

    let direct_exe_set: HashSet<String> = active_direct_apps
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let direct_path_list: Vec<String> = active_direct_paths
        .iter()
        .map(|s| sanitize_path_rule(s).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut telemetry_speed: HashMap<String, (u64, u64, usize)> = HashMap::new();
    for tp in &telemetry.top_processes {
        let key = tp.name.to_lowercase();
        let entry = telemetry_speed.entry(key).or_default();
        entry.0 = entry.0.saturating_add(tp.down_bps);
        entry.1 = entry.1.saturating_add(tp.up_bps);
        entry.2 = entry.2.saturating_add(tp.tcp_connections);
    }

    let is_path_direct = |path: &str| -> bool {
        let lp = path.to_lowercase();
        direct_path_list
            .iter()
            .any(|rule| lp.starts_with(&format!("{}\\", rule)) || lp == *rule)
    };

    struct Bucket {
        meta: GroupMeta,
        procs: Vec<RawProcessInfo>,
    }

    let mut buckets: HashMap<String, Bucket> = HashMap::new();
    let mut unassigned: Vec<&RawProcessInfo> = Vec::new();
    let mut pid_to_group: HashMap<u32, String> = HashMap::new();

    // 第一轮：先归类受保护进程、已知不重要家族与明确家族（如 WPS、WorkBuddy 等）
    for proc in raw_procs {
        if proc.pid == 0 {
            continue;
        }
        let protected = is_protected_process(
            proc.pid,
            proc.session_id,
            &proc.name,
            &proc.exe_path,
            proc.memory_bytes,
            &protected_tree,
        );
        if let Some(meta) =
            match_known_family_meta(proc, protected, &self_tree, &keepalive_tree, &by_pid)
        {
            pid_to_group.insert(proc.pid, meta.group_id.clone());
            let bucket = buckets.entry(meta.group_id.clone()).or_insert_with(|| Bucket {
                meta,
                procs: Vec::new(),
            });
            bucket.procs.push(proc.clone());
        } else {
            unassigned.push(proc);
        }
    }

    // 第二轮：对其余第三方进程按父进程归属或安装根目录聚合
    for proc in unassigned {
        let mut inherited_group: Option<String> = None;
        let mut cur = proc.parent_pid;
        for _ in 0..6 {
            if let Some(gid) = pid_to_group.get(&cur) {
                if !gid.starts_with("protected_windows") {
                    inherited_group = Some(gid.clone());
                    break;
                }
            }
            if let Some(p) = by_pid.get(&cur) {
                if p.parent_pid <= 4 || p.parent_pid == cur {
                    break;
                }
                cur = p.parent_pid;
            } else {
                break;
            }
        }

        if let Some(gid) = inherited_group {
            if let Some(bucket) = buckets.get_mut(&gid) {
                pid_to_group.insert(proc.pid, gid);
                bucket.procs.push(proc.clone());
                continue;
            }
        }

        let (gid, title) = if let Some((root_dir, label)) = extract_app_root_dir(&proc.exe_path) {
            (
                format!("dir:{}", root_dir.to_lowercase()),
                clean_family_label(&label, &proc.name),
            )
        } else {
            let lname = proc.name.to_lowercase();
            (
                format!("exe:{}", lname),
                friendly_process_name(&proc.name),
            )
        };

        pid_to_group.insert(proc.pid, gid.clone());
        let bucket = buckets.entry(gid.clone()).or_insert_with(|| Bucket {
            meta: GroupMeta {
                group_id: gid,
                title,
                reason: String::new(),
                importance: "normal".into(),
                can_terminate: true,
            },
            procs: Vec::new(),
        });
        bucket.procs.push(proc.clone());
    }

    // 第三轮：组装每组的汇总统计、路径白名单、连接路由状态与自动不重要识别
    let mut groups: Vec<BackgroundProcessGroup> = Vec::with_capacity(buckets.len());
    let mut total_process_count = 0usize;

    for (_, mut bucket) in buckets {
        if bucket.procs.is_empty() {
            continue;
        }
        total_process_count += bucket.procs.len();

        let has_visible_window = bucket.procs.iter().any(|p| p.has_window);
        let contains_primary_app = bucket
            .procs
            .iter()
            .any(|p| PRIMARY_DESKTOP_EXES.contains(&p.name.to_lowercase().as_str()));
        if bucket.meta.can_terminate
            && !bucket.meta.group_id.starts_with("unimportant_")
            && !bucket.meta.group_id.starts_with("app_")
        {
            let all_strict_updater = bucket
                .procs
                .iter()
                .all(|p| is_strict_standalone_updater(&p.name.to_lowercase()));
            if !contains_primary_app && !has_visible_window && all_strict_updater {
                bucket.meta.importance = "unimportant".into();
                if bucket.meta.reason.is_empty() {
                    bucket.meta.reason = "独立软件自动更新检查进程，不用时可放心关闭".into();
                }
            } else if bucket.meta.reason.is_empty() {
                bucket.meta.reason = if has_visible_window {
                    if bucket.procs.len() > 1 {
                        format!("包含主体界面与 {} 个相关后台/子进程", bucket.procs.len() - 1)
                    } else {
                        "当前正在使用的桌面软件".into()
                    }
                } else {
                    "后台常驻工具或辅助组件（已排除在自动清理外，防止误杀）".into()
                };
            }
        }

        let mut pids: Vec<u32> = Vec::with_capacity(bucket.procs.len());
        let mut exe_set: BTreeSet<String> = BTreeSet::new();
        let mut exe_names: Vec<String> = Vec::new();
        let mut raw_dirs: Vec<String> = Vec::new();
        let mut unique_exes_for_telemetry: HashSet<String> = HashSet::new();
        let mut total_mem: u64 = 0;

        let mut items: Vec<BackgroundProcessItem> = Vec::with_capacity(bucket.procs.len());

        for p in &bucket.procs {
            pids.push(p.pid);
            total_mem = total_mem.saturating_add(p.memory_bytes);
            let lname = p.name.to_lowercase();
            unique_exes_for_telemetry.insert(lname.clone());

            if !SHARED_RUNTIME_HOSTS.contains(&lname.as_str())
                && exe_set.insert(lname.clone())
            {
                exe_names.push(p.name.clone());
            }
            if let Some(parent) = Path::new(&p.exe_path).parent().and_then(|d| d.to_str()) {
                raw_dirs.push(parent.to_string());
            }

            let is_direct =
                direct_exe_set.contains(&lname) || is_path_direct(&p.exe_path);
            let (spd_d, spd_u, conns) = telemetry_speed.get(&lname).copied().unwrap_or((0, 0, 0));

            items.push(BackgroundProcessItem {
                start_token: p.created.to_string(),
                pid: p.pid,
                parent_pid: p.parent_pid,
                name: p.name.clone(),
                display_name: friendly_process_name(&p.name),
                exe_path: p.exe_path.clone(),
                memory_bytes: p.memory_bytes,
                has_window: p.has_window,
                down_bps: spd_d,
                up_bps: spd_u,
                active_connections: conns,
                direct_routed: is_direct,
            });
        }

        items.sort_by(|a, b| {
            b.has_window
                .cmp(&a.has_window)
                .then_with(|| b.memory_bytes.cmp(&a.memory_bytes))
                .then_with(|| a.pid.cmp(&b.pid))
        });

        let path_rules = if bucket.meta.can_terminate {
            compact_safe_path_rules(raw_dirs)
        } else {
            Vec::new()
        };

        let mut down_bps = 0u64;
        let mut up_bps = 0u64;
        let mut active_connections = 0usize;
        let mut route_broadband = 0usize;
        let mut route_direct = 0usize;
        let mut route_proxy = 0usize;
        let mut route_bypassed_by_tun = 0usize;

        for lname in &unique_exes_for_telemetry {
            if let Some((d, u, c)) = telemetry_speed.get(lname) {
                down_bps = down_bps.saturating_add(*d);
                up_bps = up_bps.saturating_add(*u);
                active_connections = active_connections.saturating_add(*c);
            }
            if let Some(rc) = telemetry.app_routes.get(lname) {
                route_broadband = route_broadband.saturating_add(rc.broadband);
                route_direct = route_direct.saturating_add(rc.direct);
                route_proxy = route_proxy.saturating_add(rc.proxy);
                route_bypassed_by_tun = route_bypassed_by_tun.saturating_add(rc.bypassed_by_tun);
            }
        }

        // 检查整组直连覆盖状态
        let direct_hits = items.iter().filter(|i| i.direct_routed).count();
        let direct_enabled = !items.is_empty() && direct_hits == items.len();
        let direct_partial = direct_hits > 0 && direct_hits < items.len();

        groups.push(BackgroundProcessGroup {
            group_id: bucket.meta.group_id,
            title: bucket.meta.title,
            reason: bucket.meta.reason,
            importance: bucket.meta.importance,
            can_terminate: bucket.meta.can_terminate,
            has_visible_window,
            process_count: items.len(),
            total_memory_bytes: total_mem,
            down_bps,
            up_bps,
            active_connections,
            exe_names,
            path_rules,
            pids,
            direct_enabled,
            direct_partial,
            route_broadband,
            route_direct,
            route_proxy,
            route_bypassed_by_tun,
            processes: items,
        });
    }

    groups.sort_by(|a, b| {
        importance_rank(&a.importance)
            .cmp(&importance_rank(&b.importance))
            .then_with(|| (b.down_bps + b.up_bps).cmp(&(a.down_bps + a.up_bps)))
            .then_with(|| b.active_connections.cmp(&a.active_connections))
            .then_with(|| b.total_memory_bytes.cmp(&a.total_memory_bytes))
            .then_with(|| a.title.cmp(&b.title))
    });

    let unimportant_group_count = groups
        .iter()
        .filter(|g| g.importance == "unimportant")
        .count();
    let unimportant_process_count: usize = groups
        .iter()
        .filter(|g| g.importance == "unimportant")
        .map(|g| g.process_count)
        .sum();
    let unimportant_memory_bytes: u64 = groups
        .iter()
        .filter(|g| g.importance == "unimportant")
        .map(|g| g.total_memory_bytes)
        .sum();

    BackgroundScanReport {
        scanned_at: Local::now().timestamp(),
        total_process_count,
        unimportant_group_count,
        unimportant_process_count,
        unimportant_memory_bytes,
        groups,
    }
}

fn importance_rank(importance: &str) -> u8 {
    match importance {
        "unimportant" => 0,
        "normal" => 1,
        _ => 2,
    }
}

/// 根据已选入白名单的程序名（如 `WorkBuddy.exe`），自动探测其在后台正在运行的同家族专属安装目录规则，连同衍生子进程一并直连
pub fn discover_running_family_path_rules(active_exe_names: &[String]) -> Vec<String> {
    if active_exe_names.is_empty() {
        return Vec::new();
    }
    let wanted: HashSet<String> = active_exe_names
        .iter()
        .map(|s| s.trim().to_lowercase())
        .collect();
    let raw = collect_raw_processes();
    let dummy_tel = TelemetrySnapshot::default();
    let report = classify_and_group_processes(&raw, std::process::id(), active_exe_names, &[], &dummy_tel);
    let mut dirs = Vec::new();
    for g in report.groups {
        if !g.can_terminate {
            continue;
        }
        let matches_group = g
            .exe_names
            .iter()
            .any(|e| wanted.contains(&e.to_lowercase()))
            || g.processes
                .iter()
                .any(|p| wanted.contains(&p.name.to_lowercase()));
        if matches_group {
            dirs.extend(g.path_rules);
        }
    }
    compact_safe_path_rules(dirs)
}

/// 采集当前 Windows 全部活跃进程、内存与可见窗口状态
#[cfg(windows)]
pub fn collect_raw_processes() -> Vec<RawProcessInfo> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let visible_pids = collect_visible_window_pids();
    let mut list = Vec::new();

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return list;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let pid = entry.th32ProcessID;
                let parent_pid = entry.th32ParentProcessID;
                let mut session_id = 0u32;
                if pid > 4 {
                    let _ = ProcessIdToSessionId(pid, &mut session_id);
                }
                let name_end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..name_end])
                    .trim()
                    .to_string();

                let mut exe_path = String::new();
                let mut memory_bytes = 0u64;
                let mut created = 0;

                if pid > 4 {
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                    if !h.is_null() {
                        created = process_creation_time(h);
                        let mut path_buf = [0u16; 520];
                        let mut len = path_buf.len() as u32;
                        if QueryFullProcessImageNameW(h, 0, path_buf.as_mut_ptr(), &mut len) != 0
                            && len > 0
                        {
                            exe_path = String::from_utf16_lossy(&path_buf[..len as usize]);
                        }
                        let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                        if K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0 {
                            memory_bytes = pmc.WorkingSetSize as u64;
                        }
                        CloseHandle(h);
                    }
                }

                if !name.is_empty() {
                    list.push(RawProcessInfo {
                        created,
                        pid,
                        parent_pid,
                        session_id,
                        name,
                        exe_path,
                        memory_bytes,
                        has_window: visible_pids.contains(&pid),
                    });
                }

                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    list
}

#[cfg(not(windows))]
pub fn collect_raw_processes() -> Vec<RawProcessInfo> {
    Vec::new()
}

#[cfg(windows)]
fn collect_visible_window_pids() -> HashSet<u32> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 {
                let set = &mut *(lparam as *mut HashSet<u32>);
                set.insert(pid);
            }
        }
        1
    }

    let mut pids = HashSet::new();
    unsafe {
        let ptr = (&mut pids as *mut HashSet<u32>) as LPARAM;
        EnumWindows(Some(enum_proc), ptr);
    }
    pids
}

/// 即时执行一次完整后台软件/延伸服务扫描
pub fn scan_background_processes(
    active_direct_apps: &[String],
    active_direct_paths: &[String],
    telemetry: &TelemetrySnapshot,
) -> BackgroundScanReport {
    let raw = collect_raw_processes();
    classify_and_group_processes(
        &raw,
        std::process::id(),
        active_direct_apps,
        active_direct_paths,
        telemetry,
    )
}

/// 批量结束指定进程并执行两轮动态复检，返回真实残留与刷新后的扫描报告
#[cfg(windows)]
pub fn terminate_processes_and_verify(
    identities: Vec<(u32, String)>,
    exe_names: Vec<String>,
    active_direct_apps: &[String],
    active_direct_paths: &[String],
    telemetry: &TelemetrySnapshot,
) -> TerminateGroupResult {
    let self_pid = std::process::id();
    let requested: HashMap<u32, u64> = identities.into_iter().filter(|(pid, _)| *pid > 4)
        .map(|(pid, token)| (pid, token.parse().unwrap_or(0))).collect();
    let watched_exes: HashSet<String> = exe_names
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| {
            !s.is_empty()
                && !SHARED_RUNTIME_HOSTS.contains(&s.as_str())
                && !is_protected_keepalive_app(s, "")
        })
        .collect();

    let raw_before = collect_raw_processes();
    let protected_tree = collect_protected_tree_pids(self_pid, &raw_before);

    let mut targets: Vec<RawProcessInfo> = Vec::new();
    let mut skipped_protected_count = 0usize;

    for p in &raw_before {
        if !requested.contains_key(&p.pid) {
            continue;
        }
        if p.created == 0 || requested.get(&p.pid) != Some(&p.created) || is_protected_process(p.pid, p.session_id, &p.name, &p.exe_path, p.memory_bytes, &protected_tree) {
            skipped_protected_count += 1;
        } else {
            targets.push(p.clone());
        }
    }

    // 叶子进程优先退出，防止父进程在最后瞬间反复重启子进程
    let depth_of = |pid: u32| -> usize {
        let map: HashMap<u32, u32> = raw_before.iter().map(|r| (r.pid, r.parent_pid)).collect();
        let mut d = 0usize;
        let mut cur = pid;
        while d < 12 {
            let Some(&ppid) = map.get(&cur) else { break };
            if ppid == 0 || ppid == cur {
                break;
            }
            cur = ppid;
            d += 1;
        }
        d
    };
    targets.sort_by(|a, b| depth_of(b.pid).cmp(&depth_of(a.pid)));

    let requested_count = requested.len();
    for t in &targets {
        terminate_checked_pid(t.pid, Some(t.created));
    }

    // 第 1 次动态复检（等待 350ms 后查看原 PID 与同组衍生守护进程）
    if !targets.is_empty() {
        std::thread::sleep(Duration::from_millis(350));
    }
    let raw_mid = collect_raw_processes();
    let protected_tree_mid = collect_protected_tree_pids(self_pid, &raw_mid);
    // A replacement must belong to the same executable and surviving parent instance.
    // A process already present before the click is never a replacement.
    let matches_target = |p: &RawProcessInfo, snapshot: &[RawProcessInfo]| {
        if p.created == 0 { return false; }
        if requested.get(&p.pid) == Some(&p.created) {
            return targets.iter().any(|t| t.pid == p.pid && t.created == p.created);
        }
        if !watched_exes.contains(&p.name.to_lowercase()) || p.exe_path.is_empty()
            || raw_before.iter().any(|old| old.pid == p.pid && old.created == p.created) { return false; }
        let parent = raw_before.iter().find(|old| old.pid == p.parent_pid && old.created != 0);
        let same_parent = parent.is_some_and(|old| snapshot.iter().any(|now| now.pid == old.pid && now.created == old.created));
        same_parent && targets.iter().any(|t| t.session_id == p.session_id && t.parent_pid == p.parent_pid
            && t.exe_path.eq_ignore_ascii_case(&p.exe_path))
    };
    let mut needs_recheck = false;
    for p in &raw_mid {
        if matches_target(p, &raw_mid)
            && !is_protected_process(
                p.pid,
                p.session_id,
                &p.name,
                &p.exe_path,
                p.memory_bytes,
                &protected_tree_mid,
            )
        {
            // New instances are reported to the user. Only retry a process that
            // existed and was selected in the original UI snapshot.
            if requested.get(&p.pid) == Some(&p.created) {
                terminate_checked_pid(p.pid, Some(p.created));
            }
            needs_recheck = true;
        }
    }

    // 第 2 次动态复检（若第一轮存在残留或自动拉起，再等 300ms 复核）
    if needs_recheck {
        std::thread::sleep(Duration::from_millis(300));
    }
    let raw_after = collect_raw_processes();
    let protected_tree_after = collect_protected_tree_pids(self_pid, &raw_after);

    let mut remaining_pids = Vec::new();
    let mut remaining_names_set = BTreeSet::new();
    for p in &raw_after {
        if is_protected_process(
            p.pid,
            p.session_id,
            &p.name,
            &p.exe_path,
            p.memory_bytes,
            &protected_tree_after,
        ) {
            continue;
        }
        if matches_target(p, &raw_after) {
            remaining_pids.push(p.pid);
            remaining_names_set.insert(friendly_process_name(&p.name));
        }
    }
    let remaining_names: Vec<String> = remaining_names_set.into_iter().collect();

    let alive_requested = raw_after
        .iter()
        .filter(|p| {
            requested.get(&p.pid) == Some(&p.created)
                && !is_protected_process(
                    p.pid,
                    p.session_id,
                    &p.name,
                    &p.exe_path,
                    p.memory_bytes,
                    &protected_tree_after,
                )
        })
        .count();
    let eligible = targets.len();
    let terminated_count = eligible.saturating_sub(alive_requested);
    let all_exited = remaining_pids.is_empty() && skipped_protected_count == 0;

    let updated_scan = classify_and_group_processes(
        &raw_after,
        self_pid,
        active_direct_apps,
        active_direct_paths,
        telemetry,
    );

    let summary = if all_exited {
        format!(
            "已结束 {} 个进程，动态复检确认全部退出（0 个残留）",
            terminated_count
        )
    } else if remaining_pids.is_empty() && skipped_protected_count > 0 {
        format!(
            "已结束 {} 个可退出进程（另跳过 {} 个系统/代理保护进程）",
            terminated_count, skipped_protected_count
        )
    } else {
        format!(
            "已结束 {} 个进程；动态复检仍有 {} 个在运行（{}），可能具有系统服务自保或更高权限",
            terminated_count,
            remaining_pids.len(),
            remaining_names.join("、")
        )
    };

    TerminateGroupResult {
        requested_count,
        terminated_count,
        skipped_protected_count,
        remaining_pids,
        remaining_names,
        all_exited,
        summary,
        updated_scan,
    }
}

#[cfg(windows)]
fn process_creation_time(handle: windows_sys::Win32::Foundation::HANDLE) -> u64 {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
    unsafe {
        let mut times: [FILETIME; 4] = std::mem::zeroed();
        if GetProcessTimes(handle, &mut times[0], &mut times[1], &mut times[2], &mut times[3]) == 0 { return 0; }
        (u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime)
    }
}

#[cfg(windows)]
fn terminate_single_pid(pid: u32) { terminate_checked_pid(pid, None); }

#[cfg(windows)]
fn terminate_checked_pid(pid: u32, expected_creation: Option<u64>) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE,
    };

    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if !h.is_null() {
            if expected_creation.is_some_and(|t| t == 0 || t != process_creation_time(h)) { CloseHandle(h); return; }
            let _ = TerminateProcess(h, 0);
            let _ = WaitForSingleObject(h, 500);
            CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
pub fn terminate_processes_and_verify(
    _identities: Vec<(u32, String)>,
    _exe_names: Vec<String>,
    active_direct_apps: &[String],
    active_direct_paths: &[String],
    telemetry: &TelemetrySnapshot,
) -> TerminateGroupResult {
    TerminateGroupResult {
        updated_scan: scan_background_processes(active_direct_apps, active_direct_paths, telemetry),
        ..Default::default()
    }
}

/// 一键彻底卸载微软小组件与资讯流 AppX 包，并关闭任务栏小组件开关，防止后台反复唤醒
#[cfg(windows)]
pub fn uninstall_windows_widgets(
    active_direct_apps: &[String],
    active_direct_paths: &[String],
    telemetry: &TelemetrySnapshot,
) -> WidgetsUninstallResult {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let self_pid = std::process::id();
    let raw_before = collect_raw_processes();
    let self_tree = collect_descendant_pids(self_pid, &raw_before);
    let mut terminated_count = 0usize;
    for p in &raw_before {
        let lower = p.name.to_lowercase();
        if WIN_WIDGET_EXES.contains(&lower.as_str())
            && !is_protected_process(
                p.pid,
                p.session_id,
                &p.name,
                &p.exe_path,
                p.memory_bytes,
                &self_tree,
            )
        {
            terminate_single_pid(p.pid);
            terminated_count += 1;
        }
    }

    let script = r#"
$removed = @()
foreach ($pat in @('*WebExperience*', '*WidgetsPlatformRuntime*', '*StartExperiencesApp*')) {
  Get-AppxPackage $pat -ErrorAction SilentlyContinue | ForEach-Object {
    try {
      Remove-AppxPackage -Package $_.PackageFullName -ErrorAction Stop
      $removed += $_.Name
    } catch {}
  }
}
Set-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced' -Name 'TaskbarDa' -Value 0 -Type DWord -ErrorAction SilentlyContinue
$rem = @(Get-AppxPackage | Where-Object { $_.Name -match 'WebExperience|WidgetsPlatform|StartExperiences' }).Count
Write-Output ("REMOVED=" + ($removed -join ','))
Write-Output ("REMAINING=" + $rem)
"#;

    let mut removed_packages = Vec::new();
    let mut remaining_pkgs = 0usize;
    if let Ok(out) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some(rest) = line.trim().strip_prefix("REMOVED=") {
                for item in rest.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if !removed_packages.iter().any(|x| x == item) {
                        removed_packages.push(item.to_string());
                    }
                }
            } else if let Some(rest) = line.trim().strip_prefix("REMAINING=") {
                remaining_pkgs = rest.trim().parse().unwrap_or(0);
            }
        }
    }

    std::thread::sleep(Duration::from_millis(300));
    let raw_after = collect_raw_processes();
    let mut still_running = 0usize;
    for p in &raw_after {
        if WIN_WIDGET_EXES.contains(&p.name.to_lowercase().as_str()) {
            terminate_single_pid(p.pid);
            still_running += 1;
        }
    }

    let final_scan = scan_background_processes(active_direct_apps, active_direct_paths, telemetry);
    let widgets_left = final_scan
        .groups
        .iter()
        .any(|g| g.group_id == "unimportant_win_widgets");
    let all_clean = remaining_pkgs == 0 && !widgets_left && still_running == 0;

    let summary = if all_clean {
        if removed_packages.is_empty() {
            "微软小组件此前已卸载干净，复检确认 0 个小组件包与进程残留".into()
        } else {
            format!(
                "已彻底卸载 {} 个微软小组件包并结束 {} 个进程，复检确认 0 残留",
                removed_packages.len(),
                terminated_count
            )
        }
    } else {
        format!(
            "已处理微软小组件（卸载 {} 个包），但仍有部分组件被系统占用，重启电脑后生效",
            removed_packages.len()
        )
    };

    WidgetsUninstallResult {
        removed_packages,
        terminated_count,
        all_clean,
        summary,
        updated_scan: final_scan,
    }
}

#[cfg(not(windows))]
pub fn uninstall_windows_widgets(
    active_direct_apps: &[String],
    active_direct_paths: &[String],
    telemetry: &TelemetrySnapshot,
) -> WidgetsUninstallResult {
    WidgetsUninstallResult {
        all_clean: true,
        summary: "当前平台无需卸载微软小组件".into(),
        updated_scan: scan_background_processes(active_direct_apps, active_direct_paths, telemetry),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32, name: &str, path: &str, mem: u64, win: bool) -> RawProcessInfo {
        RawProcessInfo {
            created: 1,
            pid,
            parent_pid: ppid,
            session_id: if pid <= 4 { 0 } else { 1 },
            name: name.into(),
            exe_path: path.into(),
            memory_bytes: mem,
            has_window: win,
        }
    }

    fn p_s0(pid: u32, ppid: u32, name: &str, path: &str, mem: u64) -> RawProcessInfo {
        RawProcessInfo {
            created: 1,
            pid,
            parent_pid: ppid,
            session_id: 0,
            name: name.into(),
            exe_path: path.into(),
            memory_bytes: mem,
            has_window: false,
        }
    }

    #[test]
    fn groups_wps_extensions_workbuddy_and_protects_core_processes() {
        let procs = vec![
            p(4, 0, "System", "", 0, false),
            // Session 0 系统安全服务与远程底层服务即便管理员可读出完整路径也必须严格受保护
            p_s0(800, 600, "MpDefenderCoreService.exe", r"C:\ProgramData\Microsoft\Windows Defender\Platform\MpDefenderCoreService.exe", 20_000_000),
            p_s0(801, 600, "GameViewerService.exe", r"C:\Program Files\Netease\GameViewer\GameViewerService.exe", 18_000_000),
            p(1000, 500, "explorer.exe", r"C:\WINDOWS\Explorer.EXE", 300_000_000, true),
            // 华硕笔记本热键/电源核心助手在用户会话也必须受保护，严禁误杀
            p(1100, 1000, "atk-hub-service.exe", r"C:\Program Files\ATK HUB\atk-hub-service.exe", 10_000_000, false),
            // WinGate 自身 + mihomo + WebView2 必须绝对保护
            p(2000, 1000, "WinGate.exe", r"C:\apartment\wingate\WinGate.exe", 80_000_000, true),
            p(2001, 2000, "mihomo.exe", r"C:\apartment\wingate\resources\mihomo.exe", 30_000_000, false),
            p(2002, 2000, "msedgewebview2.exe", r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe", 60_000_000, false),
            // 外部代理必须绝对保护
            p(2100, 1000, "v2rayN.exe", r"D:\Tools\v2rayN\v2rayN.exe", 40_000_000, true),
            p(2101, 2100, "xray.exe", r"D:\Tools\v2rayN\xray.exe", 20_000_000, false),
            // WPS 延伸后台全家桶 -> 合并到 unimportant_wps_bg，而有窗口的 wps.exe 单独为 normal
            p(3001, 1000, "wpscloudsvr.exe", r"C:\Users\u\AppData\Local\Kingsoft\WPS Office\12.1\office6\wpscloudsvr.exe", 90_000_000, false),
            p(3002, 3001, "wpsnotify.exe", r"C:\Users\u\AppData\Local\Kingsoft\WPS Office\12.1\office6\wpsnotify.exe", 40_000_000, false),
            p(3003, 1000, "ksolaunch.exe", r"C:\Users\u\AppData\Local\Kingsoft\WPS Office\12.1\office6\ksolaunch.exe", 25_000_000, false),
            p(3004, 1000, "wps.exe", r"C:\Users\u\AppData\Local\Kingsoft\WPS Office\12.1\office6\wps.exe", 250_000_000, true),
            // WorkBuddy 家族 + 沙盒 + .workbuddy 下派生的 node.exe -> 合并到 app_workbuddy
            p(4001, 1000, "WorkBuddy.exe", r"C:\Program Files\WorkBuddy\WorkBuddy.exe", 300_000_000, true),
            p(4002, 4001, "sandbox-center.exe", r"C:\Program Files\WorkBuddy\resources\cli\sandbox-center.exe", 20_000_000, false),
            p(4003, 4002, "betterleaks.exe", r"C:\Program Files\WorkBuddy\resources\cli\betterleaks.exe", 19_000_000, false),
            p(4004, 4001, "node.exe", r"C:\Users\alice\.workbuddy\binaries\node\v22\node.exe", 85_000_000, false),
            // 小组件 + 关联 webview2 -> unimportant_win_widgets
            p(5001, 500, "WidgetBoard.exe", r"C:\Program Files\WindowsApps\Widget\WidgetBoard.exe", 35_000_000, false),
            p(5002, 5001, "msedgewebview2.exe", r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe", 90_000_000, false),
            // 最小化到托盘或暂时无顶层窗口的浏览器、任务栏美化与远控工具必须保留在 normal，不得误判为不重要后台
            p(6001, 1000, "chrome.exe", r"C:\Program Files\Google\Chrome\Application\chrome.exe", 220_000_000, false),
            p(6002, 1000, "TranslucentTB.exe", r"C:\Program Files\WindowsApps\28017CharlesMilette.TranslucentTB_2026.4.0.0_x64__v826wp6bftszj\TranslucentTB.exe", 38_000_000, false),
            p(6003, 801, "GameViewerServer.exe", r"C:\Program Files\Netease\GameViewer\bin\GameViewerServer.exe", 75_000_000, false),
            p(6004, 1000, "EarTrumpet.exe", r"C:\Program Files\WindowsApps\40459File-New-Project.EarTrumpet_2.3.0.0_x86__1sdd7yawvg6ne\EarTrumpet\EarTrumpet.exe", 35_000_000, false),
            p(6005, 6003, "conpty_bridge.exe", r"C:\Program Files\Netease\GameViewer\bin\conpty_bridge.exe", 12_000_000, false),
            p(6006, 6003, "Upgrade.exe", r"C:\Program Files\Netease\GameViewer\bin\Upgrade.exe", 14_000_000, false),
            // SearchHost 派生的 msedgewebview2 必须继承保护
            p(7001, 500, "SearchHost.exe", r"C:\Windows\SystemApps\Search\SearchHost.exe", 120_000_000, false),
            p(7002, 7001, "msedgewebview2.exe", r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe", 80_000_000, false),
        ];

        let mut tel = TelemetrySnapshot::default();
        tel.app_routes.insert(
            "workbuddy.exe".into(),
            crate::models::AppRouteCounts {
                broadband: 0,
                direct: 0,
                proxy: 3,
                bypassed_by_tun: 3,
            },
        );

        let report = classify_and_group_processes(
            &procs,
            2000,
            &["WorkBuddy.exe".into()],
            &[r"C:\Users\alice\.workbuddy".into()],
            &tel,
        );

        let wps_bg = report.groups.iter().find(|g| g.group_id == "unimportant_wps_bg").unwrap();
        assert_eq!(wps_bg.importance, "unimportant");
        assert_eq!(wps_bg.process_count, 3);
        assert!(wps_bg.can_terminate);

        let wps_main = report.groups.iter().find(|g| g.group_id == "app_wps_main").unwrap();
        assert_eq!(wps_main.importance, "normal");

        let wb = report.groups.iter().find(|g| g.group_id == "app_workbuddy").unwrap();
        assert_eq!(wb.process_count, 4);
        assert_eq!(wb.route_proxy, 3);
        assert_eq!(wb.route_bypassed_by_tun, 3);
        // node.exe 属于共享宿主名，不得混入全局 exe_names，应由目录规则精确覆盖
        assert!(!wb.exe_names.iter().any(|e| e.eq_ignore_ascii_case("node.exe")));
        assert!(wb.path_rules.iter().any(|r| r.contains(r"\.workbuddy")));
        assert!(wb.path_rules.iter().any(|r| r.contains(r"\WorkBuddy")));

        let widgets = report.groups.iter().find(|g| g.group_id == "unimportant_win_widgets").unwrap();
        assert_eq!(widgets.importance, "unimportant");
        assert_eq!(widgets.process_count, 2);

        let wingate_prot = report.groups.iter().find(|g| g.group_id == "protected_wingate").unwrap();
        assert!(!wingate_prot.can_terminate);
        assert_eq!(wingate_prot.process_count, 3); // WinGate + mihomo + 自己的 WebView2

        let proxy_prot = report.groups.iter().find(|g| g.group_id == "protected_proxy").unwrap();
        assert!(!proxy_prot.can_terminate);
        assert_eq!(proxy_prot.process_count, 2);

        let chrome = report.groups.iter().find(|g| g.exe_names.iter().any(|e| e.eq_ignore_ascii_case("chrome.exe"))).unwrap();
        assert_eq!(chrome.importance, "normal");

        // TranslucentTB、EarTrumpet 与网易 UU 远程（GameViewer 全套服务与子进程）必须全部锁定为 protected 且不可退出
        let keepalive = report.groups.iter().find(|g| g.group_id == "protected_keepalive").unwrap();
        assert_eq!(keepalive.importance, "protected");
        assert!(!keepalive.can_terminate);
        for pid in [801, 6002, 6003, 6004, 6005, 6006] {
            assert!(keepalive.pids.contains(&pid), "PID {pid} 必须归入常驻锁定保护组");
        }

        let win_prot = report.groups.iter().find(|g| g.group_id == "protected_windows").unwrap();
        assert!(win_prot.pids.contains(&7002));
        assert!(win_prot.pids.contains(&800));
        assert!(win_prot.pids.contains(&1100));

        // 验证绝对保护不可越权退出
        let prot_tree = collect_protected_tree_pids(2000, &procs);
        assert!(is_protected_process(2002, 1, "msedgewebview2.exe", "", 60_000_000, &prot_tree));
        assert!(is_protected_process(2101, 1, "xray.exe", "", 20_000_000, &prot_tree));
        assert!(is_protected_process(800, 0, "MpDefenderCoreService.exe", r"C:\ProgramData\Microsoft\Windows Defender\MpDefenderCoreService.exe", 20_000_000, &prot_tree));
        assert!(is_protected_process(1100, 1, "atk-hub-service.exe", r"C:\Program Files\ATK HUB\atk-hub-service.exe", 10_000_000, &prot_tree));
        assert!(is_protected_process(1000, 1, "explorer.exe", r"C:\WINDOWS\Explorer.EXE", 300_000_000, &prot_tree));
        assert!(is_protected_process(6002, 1, "TranslucentTB.exe", "", 38_000_000, &prot_tree));
        assert!(is_protected_process(6004, 1, "EarTrumpet.exe", "", 35_000_000, &prot_tree));
        assert!(is_protected_process(6003, 1, "GameViewerServer.exe", "", 75_000_000, &prot_tree));
        assert!(is_protected_process(6005, 1, "conpty_bridge.exe", r"C:\Program Files\Netease\GameViewer\bin\conpty_bridge.exe", 12_000_000, &prot_tree));
        assert!(is_protected_process(6006, 1, "Upgrade.exe", r"C:\Program Files\Netease\GameViewer\bin\Upgrade.exe", 14_000_000, &prot_tree));
    }

    #[cfg(windows)]
    #[test]
    fn dynamic_terminate_real_dummy_process_and_verify_zero_leftovers() {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let start = std::time::Instant::now();
        let report = scan_background_processes(&[], &[], &TelemetrySnapshot::default());
        let elapsed_ms = start.elapsed().as_millis();
        println!(
            "[实测] 后台扫描耗时={}ms 总进程={} 不重要分组={} 不重要进程={} 占内存={}MB",
            elapsed_ms,
            report.total_process_count,
            report.unimportant_group_count,
            report.unimportant_process_count,
            report.unimportant_memory_bytes / 1024 / 1024
        );
        for g in &report.groups {
            println!(
                "  [分组示例] [{}] {} ({}进程, {}MB, can_terminate={}) exes={:?}",
                g.importance,
                g.title,
                g.process_count,
                g.total_memory_bytes / 1024 / 1024,
                g.can_terminate,
                g.exe_names
            );
            for p in &g.processes {
                if is_protected_keepalive_app(&p.name, &p.exe_path) {
                    assert_eq!(g.importance, "protected", "{} 必须处于 protected 组", p.name);
                    assert!(!g.can_terminate, "{} 必须禁止退出", p.name);
                }
            }
        }
        assert!(report.total_process_count > 10);
        assert!(!report.groups.is_empty());

        // 复制 ping.exe 为临时软件独立更新程序，并用 Start-Process 脱离测试自身进程树，真实模拟一键退出与动态二次复检
        let root = std::env::temp_dir().join(format!("wingate-proc-{}", uuid::Uuid::new_v4()));
        let ping_src = Path::new(&std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()))
            .join(r"System32\PING.EXE");
        let spawn_fixture = |subdir: &str| {
            let dir = root.join(subdir);
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("wingate_dummy_updater.exe");
            std::fs::copy(&ping_src, &file).unwrap();
            let output = Command::new("powershell.exe").env("WINGATE_FIXTURE", file)
                .args(["-NoProfile", "-NonInteractive", "-Command",
                    "(Start-Process -FilePath $env:WINGATE_FIXTURE -ArgumentList '-n 25 127.0.0.1' -WindowStyle Hidden -PassThru).Id"])
                .creation_flags(CREATE_NO_WINDOW).output().unwrap();
            assert!(output.status.success());
            String::from_utf8_lossy(&output.stdout).trim().parse::<u32>().unwrap()
        };
        let detached_pid = spawn_fixture("selected");
        let unrelated_pid = spawn_fixture("unrelated");
        let before = scan_background_processes(&[], &[], &TelemetrySnapshot::default());
        let found_group = before
            .groups
            .iter()
            .find(|g| g.pids.contains(&detached_pid))
            .expect("动态扫描应当发现刚刚启动的临时后台进程");
        assert_eq!(found_group.importance, "unimportant");
        assert!(found_group.can_terminate);

        let term = terminate_processes_and_verify(
            found_group.processes.iter().filter(|p| p.pid == detached_pid).map(|p| (p.pid, p.start_token.clone())).collect(),
            vec!["wingate_dummy_updater.exe".into()],
            &[],
            &[],
            &TelemetrySnapshot::default(),
        );
        println!(
            "[实测] 动态退出校验: terminated={} all_exited={} summary={}",
            term.terminated_count, term.all_exited, term.summary
        );
        assert!(term.all_exited);
        assert!(term.terminated_count >= 1);
        assert!(term.remaining_pids.is_empty());
        assert!(!term
            .updated_scan
            .groups
            .iter()
            .any(|g| g.pids.contains(&detached_pid)));

        let survivors = collect_raw_processes();
        let unrelated = survivors.iter().find(|p| p.pid == unrelated_pid).expect("unrelated same-name process must survive");
        let stale = terminate_processes_and_verify(vec![(unrelated_pid, "0".into())], vec![],
            &[], &[], &TelemetrySnapshot::default());
        assert_eq!(stale.terminated_count, 0);
        assert!(collect_raw_processes().iter().any(|p| p.pid == unrelated_pid && p.created == unrelated.created));
        terminate_checked_pid(unrelated_pid, Some(unrelated.created));
        std::fs::remove_dir_all(root).unwrap();
    }
}
