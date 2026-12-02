use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

use anyhow::{anyhow, Context, Result};
use serde_yaml::{Mapping, Value};

use crate::config::parser::{format_protocol_badge, infer_region};
use crate::models::{GatewayMode, PersonalRule, ProxyNode, SceneBinding};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const AUTO_FASTEST_GROUP: &str = "自动选最快";
pub const SCENE_DAILY_GROUP: &str = "日常海外网页";
pub const SCENE_STREAMING_GROUP: &str = "流媒体看剧";
pub const SCENE_GAMING_GROUP: &str = "游戏联机";
pub const SCENE_AI_GROUP: &str = "AI 与办公工具";

/// 微信 Windows 全系列进程名（覆盖经典版、微信 4.0 新架构 Weixin.exe、小程序及内置浏览器）
pub const WECHAT_DIRECT_PROCESSES: &[&str] = &[
    "WeChat.exe",
    "Weixin.exe",
    "WeChatAppEx.exe",
    "WeChatPlayer.exe",
    "WeChatUtility.exe",
    "WeChatBrowser.exe",
    "WeChatOCR.exe",
];

/// QQ / TIM Windows 全系列进程名（覆盖经典 QQ、QQNT、安全登录与 TIM）
pub const QQ_DIRECT_PROCESSES: &[&str] = &[
    "QQ.exe",
    "QQNT.exe",
    "QQScLauncher.exe",
    "QQProtect.exe",
    "TIM.exe",
    "QQUrlMgr.exe",
];

/// WorkBuddy 全系列主程序与沙盒工具进程名（子目录中的 node.exe 由目录规则自动覆盖）
pub const WORKBUDDY_DIRECT_PROCESSES: &[&str] = &[
    "WorkBuddy.exe",
    "WorkBuddyAI.exe",
    "workbuddy-editor-sdk-supervisor.exe",
    "WorkBuddyShareTarget.exe",
    "sandbox-center.exe",
    "betterleaks.exe",
    "sandbox-cli.exe",
    "editor_sdk.exe",
];

/// Microsoft Edge 独有进程名（公共 helper 如 notification_helper.exe 通过 Microsoft\Edge\Application 目录正则精确覆盖，避免与 Chrome 混淆）
pub const EDGE_DIRECT_PROCESSES: &[&str] = &[
    "msedge.exe",
    "msedge_proxy.exe",
    "msedge_pwa_launcher.exe",
    "pwahelper.exe",
    "MicrosoftEdgeUpdate.exe",
];

/// 豆包桌面端独有进程名（通用辅助进程由 AppData\Local\Doubao 等目录规则覆盖）
pub const DOUBAO_DIRECT_PROCESSES: &[&str] = &[
    "Doubao.exe",
    "Doubao_proxy.exe",
    "Doubao_browser_proxy.exe",
    "DoubaoLinkRouter.exe",
];

/// 豆包工作（DoubaoWork）独有进程名（aha_doctor / file_utils_host / ghelper 等由专属目录规则覆盖，避免误匹配普通版豆包）
pub const DOUBAOWORK_DIRECT_PROCESSES: &[&str] = &[
    "DoubaoWork.exe",
    "DoubaoWork_proxy.exe",
    "DoubaoWork_browser_proxy.exe",
];

/// Qoder（含国际版 / 中文版）独有进程与扩展组件名
pub const QODER_DIRECT_PROCESSES: &[&str] = &[
    "Qoder.exe",
    "Qoder CN.exe",
    "Qoder Launcher.exe",
    "Qoder CN Launcher.exe",
    "QoderPluginJob.exe",
    "QoderComputerUse.exe",
    "qoder-fast-update-trust.exe",
    "appshot_bare_modifier_monitor.exe",
    "qmind-context-hook.exe",
    "qoder-context-hook.exe",
];

const WECHAT_DIRECT_DOMAINS: &[&str] = &[
    "+.weixin.qq.com",
    "+.wx.qq.com",
    "+.wechat.com",
    "+.servicewechat.com",
    "+.weixinbridge.com",
    "+.tenpay.com",
    "+.qpic.cn",
    "+.qlogo.cn",
];

const QQ_DIRECT_DOMAINS: &[&str] = &[
    "+.qq.com",
    "+.gtimg.cn",
    "+.gtimg.com",
    "+.idqqimg.com",
    "+.qpic.cn",
    "+.qlogo.cn",
    "+.myapp.com",
    "localhost.ptlogin2.qq.com",
];

/// 规范化自定义进程名，仅保留合法的文件名片段，防止规则注入
pub fn sanitize_process_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    let base = trimmed
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or("")
        .trim();
    if base.is_empty() || base.encode_utf16().count() > 255 ||
        base.chars().any(|c| c.is_control() || r#"<>:"|?*,"#.contains(c)) {
        return String::new();
    }
    base.to_string()
}

/// 规范化目录路径规则（用于将软件及其延伸子进程目录整体加入直连白名单，严防误放行系统目录）
pub fn sanitize_path_rule(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .replace('/', "\\");
    let clean = trimmed.trim_end_matches('\\').trim().to_string();
    let len = clean.chars().count();
    if !(4..=260).contains(&len)
        || clean.chars().any(|c| c.is_control() || "<>|?*,".contains(c))
    {
        return String::new();
    }
    let lower = clean.to_lowercase();
    let segments: Vec<&str> = lower.split('\\').filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return String::new();
    }
    if matches!(segments[1], "windows" | "programdata") && segments.len() <= 2 {
        return String::new();
    }
    if matches!(segments[1], "program files" | "program files (x86)") && segments.len() <= 2 {
        return String::new();
    }
    if segments[1] == "users" && segments.len() <= 3 {
        return String::new();
    }
    clean
}

/// 将 Windows 目录前缀转换为精确安全的 mihomo `PROCESS-PATH-REGEX` 表达式
pub fn path_rule_to_mihomo_regex(dir: &str) -> String {
    let mut escaped = String::with_capacity(dir.len() * 2 + 12);
    escaped.push_str("(?i)^");
    for ch in dir.chars() {
        match ch {
            '\\' | '/' => escaped.push_str(r"(\\|/)"),
            '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            _ => escaped.push(ch),
        }
    }
    escaped.push_str(r"(\\|/)");
    escaped
}

/// 根据设置汇总所有需要强制走本地宽带直连的进程名列表（不走任何代理）
pub fn collect_direct_whitelist_processes(
    enabled: bool,
    bypass_wechat: bool,
    bypass_qq: bool,
    bypass_edge: bool,
    bypass_workbuddy: bool,
    custom: &[String],
) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_unique = |name: &str| {
        let clean = sanitize_process_name(name);
        if clean.is_empty() {
            return;
        }
        let lower = clean.to_lowercase();
        if seen.insert(lower) {
            out.push(clean);
        }
    };

    if bypass_wechat {
        for p in WECHAT_DIRECT_PROCESSES {
            push_unique(p);
        }
    }
    if bypass_qq {
        for p in QQ_DIRECT_PROCESSES {
            push_unique(p);
        }
    }
    if bypass_edge {
        for p in EDGE_DIRECT_PROCESSES {
            push_unique(p);
        }
    }
    if bypass_workbuddy {
        for p in WORKBUDDY_DIRECT_PROCESSES {
            push_unique(p);
        }
    }
    for p in custom {
        push_unique(p);
    }
    out
}

/// 合成运行期配置所需的控制平面参数
#[derive(Debug, Clone)]
pub struct SynthesisParams {
    pub mixed_port: u16,
    pub mode: GatewayMode,
    pub controller_port: u16,
    pub controller_secret: String,
    pub personal_rules: Vec<PersonalRule>,
    pub force_tun: bool,
    pub family_routes: crate::models::FamilyRoutes,
    pub physical_interface: Option<String>,
    pub dns_port: u16,
    /// 强制不走代理、始终直连本地网卡的应用进程白名单
    pub direct_whitelist_processes: Vec<String>,
    /// 强制直连的软件安装目录列表（自动涵盖软件延伸子进程）
    pub direct_whitelist_path_rules: Vec<String>,
    /// 强接管虚拟网卡下是否对微信核心域名放行国内 DNS 解析
    pub bypass_wechat_dns: bool,
    /// 强接管虚拟网卡下是否对 QQ 核心域名放行国内 DNS 解析
    pub bypass_qq_dns: bool,
}

/// 强制接管本机已有代理端口（如 v2rayN 10808）的虚拟网卡合成参数
#[derive(Debug, Clone)]
pub struct ForcePortTakeoverParams {
    pub grouped: bool,
    pub family_routes: crate::models::FamilyRoutes,
    pub use_system_proxy: bool,
    pub target_port: u16,
    /// "socks5" 或 "http"
    pub target_protocol: String,
    pub owner_process_name: Option<String>,
    pub physical_interface: Option<String>,
    pub mixed_port: u16,
    pub controller_port: u16,
    pub controller_secret: String,
    pub dns_port: u16,
    /// 强制不走代理、始终直连本地网卡的应用进程白名单
    pub direct_whitelist_processes: Vec<String>,
    /// 强制直连的软件安装目录列表（自动涵盖软件延伸子进程）
    pub direct_whitelist_path_rules: Vec<String>,
    /// 强接管虚拟网卡下是否对微信核心域名放行国内 DNS 解析
    pub bypass_wechat_dns: bool,
    /// 强接管虚拟网卡下是否对 QQ 核心域名放行国内 DNS 解析
    pub bypass_qq_dns: bool,
}

/// 三层合成完成后提取的视图元数据
#[derive(Debug, Clone)]
pub struct SynthesizedMeta {
    pub primary_group: String,
    pub scenes: Vec<SceneBinding>,
    pub nodes: Vec<ProxyNode>,
}

/// 确保运行目录中具备随包分发的 geoip/geosite/country.mmdb 与官方签名 wintun.dll
pub fn ensure_geo_files(resources_dir: &Path, runtime_dir: &Path) -> Result<()> {
    std::fs::create_dir_all(runtime_dir)
        .with_context(|| format!("创建核心运行目录失败: {}", runtime_dir.display()))?;

    for filename in ["country.mmdb", "geoip.dat", "geosite.dat", "wintun.dll"] {
        let src = resources_dir.join(filename);
        let dst = runtime_dir.join(filename);
        if src.exists() && !dst.exists() {
            std::fs::copy(&src, &dst)
                .with_context(|| format!("复制运行组件 {} 失败", filename))?;
        }
    }
    Ok(())
}

/// 执行三层无损配置合成：
/// - Layer 1: 读取用户原始订阅 YAML（只读，永不原地覆写）
/// - Layer 2: 注入用户的“网站打不开一键修复”个人直连/加速规则
/// - Layer 3: 注入单设备分流规则、场景分组与网关必需控制字段
pub fn synthesize_runtime_yaml(
    raw_subscription_yaml: Option<&str>,
    params: &SynthesisParams,
    has_geosite: bool,
) -> Result<(String, SynthesizedMeta)> {
    let mut root: Mapping = match raw_subscription_yaml {
        Some(raw) if !raw.trim().is_empty() => {
            let parsed: Value = serde_yaml::from_str(raw)
                .map_err(|_| anyhow!("订阅配置格式无法解析，已保留原可用配置"))?;
            parsed
                .as_mapping()
                .cloned()
                .ok_or_else(|| anyhow!("订阅配置结构无效，已保留原可用配置"))?
        }
        _ => Mapping::new(),
    };

    // 1. 提取 Layer 1 的真实代理节点列表
    let mut nodes: Vec<ProxyNode> = Vec::new();
    let mut proxy_names: Vec<String> = Vec::new();
    if let Some(seq) = root
        .get(Value::String("proxies".into()))
        .and_then(|v| v.as_sequence())
    {
        for item in seq {
            if let Some(m) = item.as_mapping() {
                if let Some(name) = m
                    .get(Value::String("name".into()))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                {
                    let proto_raw = m
                        .get(Value::String("type".into()))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let (region_code, region_name, flag) = infer_region(name);
                    proxy_names.push(name.to_string());
                    nodes.push(ProxyNode {
                        name: name.to_string(),
                        protocol: format_protocol_badge(proto_raw),
                        region_code: region_code.into(),
                        region_name: region_name.into(),
                        flag: flag.into(),
                        latency_ms: None,
                        tested: false,
                        alive: true,
                    });
                }
            }
        }
    }

    // 2. 处理代理分组与四大生活场景绑定（无损保留 Layer 1 已有分组）
    let mut groups: Vec<Value> = root
        .get(Value::String("proxy-groups".into()))
        .and_then(|v| v.as_sequence())
        .cloned()
        .unwrap_or_default();

    let mut existing_group_names: HashSet<String> = groups
        .iter()
        .filter_map(|g| {
            g.as_mapping()
                .and_then(|m| m.get(Value::String("name".into())))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .collect();

    // 定位主选择分组：优先匹配原始订阅中的第一个 select 分组；没有则创建“日常海外网页”
    let primary_group = find_matching_select_group(
        &groups,
        &["节点选择", "代理", "手动选择", "选择节点", "PROXY", "SELECT", "默认"],
    )
    .or_else(|| first_select_group(&groups))
    .unwrap_or_else(|| {
        let mut options = Vec::new();
        if existing_group_names.contains(AUTO_FASTEST_GROUP) {
            options.push(AUTO_FASTEST_GROUP.to_string());
        }
        options.extend(proxy_names.iter().cloned());
        if options.is_empty() {
            options.push("DIRECT".to_string());
        }
        let g = build_select_group(SCENE_DAILY_GROUP, &options);
        groups.insert(0, Value::Mapping(g));
        existing_group_names.insert(SCENE_DAILY_GROUP.into());
        SCENE_DAILY_GROUP.to_string()
    });

    // 为四大生活场景绑定对应分组（优先复用原始订阅自带的同类分组，缺失时按需注入轻量分组）
    let mut injected_scene_rules: Vec<String> = Vec::new();
    let mut scenes: Vec<SceneBinding> = Vec::new();

    // 场景 1：日常海外网页 -> 绑定主选择分组
    let daily_opts = extract_group_options(&groups, &primary_group);
    let daily_selected = daily_opts
        .first()
        .cloned()
        .unwrap_or_else(|| "DIRECT".into());
    scenes.push(SceneBinding {
        scene_id: "daily".into(),
        label: "日常海外网页".into(),
        description: "浏览海外资讯、搜索与常见网站".into(),
        group_name: primary_group.clone(),
        selected: daily_selected,
        options: daily_opts,
    });

    if !proxy_names.is_empty() {
        // 场景 2：流媒体看剧
        let stream_group = match find_matching_select_group(
            &groups,
            &["流媒体", "国外媒体", "视频", "NETFLIX", "YOUTUBE", "DISNEY", "MEDIA", "STREAM"],
        ) {
            Some(found) => found,
            None => {
                let opts = build_scene_options(&primary_group, &proxy_names, true);
                if !existing_group_names.contains(SCENE_STREAMING_GROUP) {
                    groups.push(Value::Mapping(build_select_group(
                        SCENE_STREAMING_GROUP,
                        &opts,
                    )));
                    existing_group_names.insert(SCENE_STREAMING_GROUP.into());
                }
                if has_geosite {
                    injected_scene_rules
                        .push(format!("GEOSITE,netflix,{}", SCENE_STREAMING_GROUP));
                    injected_scene_rules
                        .push(format!("GEOSITE,youtube,{}", SCENE_STREAMING_GROUP));
                    injected_scene_rules
                        .push(format!("GEOSITE,disney,{}", SCENE_STREAMING_GROUP));
                } else {
                    injected_scene_rules
                        .push(format!("DOMAIN-SUFFIX,netflix.com,{}", SCENE_STREAMING_GROUP));
                    injected_scene_rules
                        .push(format!("DOMAIN-SUFFIX,youtube.com,{}", SCENE_STREAMING_GROUP));
                    injected_scene_rules
                        .push(format!("DOMAIN-SUFFIX,disneyplus.com,{}", SCENE_STREAMING_GROUP));
                }
                SCENE_STREAMING_GROUP.to_string()
            }
        };
        let stream_opts = extract_group_options(&groups, &stream_group);
        scenes.push(SceneBinding {
            scene_id: "streaming".into(),
            label: "流媒体看剧".into(),
            description: "Netflix、YouTube、Disney+ 等高清观影".into(),
            group_name: stream_group,
            selected: stream_opts.first().cloned().unwrap_or_default(),
            options: stream_opts,
        });

        // 场景 3：游戏联机
        let gaming_group = match find_matching_select_group(
            &groups,
            &["游戏", "GAME", "STEAM", "NINTENDO", "PLAYSTATION", "XBOX"],
        ) {
            Some(found) => found,
            None => {
                let opts = build_scene_options(&primary_group, &proxy_names, true);
                if !existing_group_names.contains(SCENE_GAMING_GROUP) {
                    groups.push(Value::Mapping(build_select_group(
                        SCENE_GAMING_GROUP,
                        &opts,
                    )));
                    existing_group_names.insert(SCENE_GAMING_GROUP.into());
                }
                injected_scene_rules
                    .push(format!("DOMAIN-SUFFIX,steampowered.com,{}", SCENE_GAMING_GROUP));
                injected_scene_rules
                    .push(format!("DOMAIN-SUFFIX,nintendo.net,{}", SCENE_GAMING_GROUP));
                injected_scene_rules
                    .push(format!("DOMAIN-SUFFIX,playstation.net,{}", SCENE_GAMING_GROUP));
                SCENE_GAMING_GROUP.to_string()
            }
        };
        let gaming_opts = extract_group_options(&groups, &gaming_group);
        scenes.push(SceneBinding {
            scene_id: "gaming".into(),
            label: "游戏联机".into(),
            description: "Switch、PS5、Steam 等低延迟联机".into(),
            group_name: gaming_group,
            selected: gaming_opts.first().cloned().unwrap_or_default(),
            options: gaming_opts,
        });

        // 场景 4：AI 与办公工具
        let ai_group = match find_matching_select_group(
            &groups,
            &["AI", "OPENAI", "CHATGPT", "CLAUDE", "COPILOT", "办公", "学术"],
        ) {
            Some(found) => found,
            None => {
                let opts = build_scene_options(&primary_group, &proxy_names, false);
                if !existing_group_names.contains(SCENE_AI_GROUP) {
                    groups.push(Value::Mapping(build_select_group(SCENE_AI_GROUP, &opts)));
                    existing_group_names.insert(SCENE_AI_GROUP.into());
                }
                if has_geosite {
                    injected_scene_rules.push(format!("GEOSITE,openai,{}", SCENE_AI_GROUP));
                    injected_scene_rules.push(format!("GEOSITE,anthropic,{}", SCENE_AI_GROUP));
                } else {
                    injected_scene_rules
                        .push(format!("DOMAIN-SUFFIX,openai.com,{}", SCENE_AI_GROUP));
                    injected_scene_rules
                        .push(format!("DOMAIN-SUFFIX,chatgpt.com,{}", SCENE_AI_GROUP));
                    injected_scene_rules
                        .push(format!("DOMAIN-SUFFIX,claude.ai,{}", SCENE_AI_GROUP));
                }
                injected_scene_rules
                    .push(format!("DOMAIN-SUFFIX,github.com,{}", SCENE_AI_GROUP));
                SCENE_AI_GROUP.to_string()
            }
        };
        let ai_opts = extract_group_options(&groups, &ai_group);
        scenes.push(SceneBinding {
            scene_id: "ai_office".into(),
            label: "AI 与办公工具".into(),
            description: "ChatGPT、Claude、GitHub 等常用工具".into(),
            group_name: ai_group,
            selected: ai_opts.first().cloned().unwrap_or_default(),
            options: ai_opts,
        });
    }

    root.insert(Value::String("proxy-groups".into()), Value::Sequence(groups));

    // 3. 合成三层分流规则（优先级：应用强制直连白名单 > Layer 3 设备专属规则 > Layer 2 个人网站修复规则 > 场景补全规则 > Layer 1 原始订阅规则）
    let existing_rules: Vec<Value> = root
        .get(Value::String("rules".into()))
        .and_then(|v| v.as_sequence())
        .cloned()
        .unwrap_or_default();

    let mut final_rules: Vec<Value> = Vec::new();
    if !params.family_routes.is_empty() {
        append_lan_rules(&mut final_rules);
        for (family, route) in &params.family_routes {
            let target = if *route == crate::models::FamilyRoute::Proxy { primary_group.as_str() } else { "DIRECT" };
            for matcher in family.matchers() {
                final_rules.push(Value::String(format!("{matcher},{target}")));
                if *route == crate::models::FamilyRoute::Proxy {
                    final_rules.push(Value::String(format!("{matcher},REJECT")));
                }
            }
        }
    }

    // 最高优先级：用户开启的“应用强制本地直连白名单”（例如微信、QQ、以及软件专属目录子进程，绝不走代理）
    for proc_name in &params.direct_whitelist_processes {
        let clean = sanitize_process_name(proc_name);
        if !clean.is_empty() {
            final_rules.push(Value::String(format!("PROCESS-NAME,{},DIRECT", clean)));
        }
    }
    for dir in &params.direct_whitelist_path_rules {
        let clean = sanitize_path_rule(dir);
        if !clean.is_empty() {
            final_rules.push(Value::String(format!(
                "PROCESS-PATH-REGEX,{},DIRECT",
                path_rule_to_mihomo_regex(&clean)
            )));
        }
    }

    // 关键细节：mihomo 的 `mode: global` 会跳过全部 `rules:`！
    // 因此当处于全流量强接管（force_tun）或「全部加速 + 应用直连白名单」时，
    // 改用 `mode: rule` + `[白名单 DIRECT, 局域网 DIRECT, MATCH,<主线路>]`，
    // 既保证除白名单外 100% 流量强制走代理，又确保微信 / QQ 始终严格走本地直连！
    let use_rule_for_global_with_whitelist = params.force_tun
        || (params.mode == GatewayMode::Global && (!params.direct_whitelist_processes.is_empty() || !params.family_routes.is_empty()));

    if use_rule_for_global_with_whitelist {
        for lan_rule in [
            "DOMAIN-SUFFIX,local,DIRECT",
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
            "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve",
            "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve",
            "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve",
            "IP-CIDR,169.254.0.0/16,DIRECT,no-resolve",
        ] {
            final_rules.push(Value::String(lan_rule.into()));
        }
        final_rules.push(Value::String(format!("MATCH,{}", primary_group)));
    } else {
        // Layer 2：用户“网站打不开一键修复”个人规则
        for rule in &params.personal_rules {
            let domain = sanitize_domain(&rule.domain);
            if domain.is_empty() {
                continue;
            }
            let target = if rule.action == "direct" {
                "DIRECT".to_string()
            } else {
                primary_group.clone()
            };
            final_rules.push(Value::String(format!("DOMAIN-SUFFIX,{},{}", domain, target)));
        }

        // 轻量场景补全规则（仅在订阅未自带对应场景分组时追加）
        for sr in injected_scene_rules {
            final_rules.push(Value::String(sr));
        }

        if existing_rules.is_empty() {
            // 当用户导入纯节点订阅（无自带规则）时，自动补齐内置国内直连 + 海外智能分流规则
            let default_rules = if has_geosite {
                vec![
                    "DOMAIN-SUFFIX,local,DIRECT".to_string(),
                    "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve".to_string(),
                    "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve".to_string(),
                    "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve".to_string(),
                    "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve".to_string(),
                    "GEOSITE,cn,DIRECT".to_string(),
                    "GEOIP,CN,DIRECT,no-resolve".to_string(),
                    format!("MATCH,{}", primary_group),
                ]
            } else {
                vec![
                    "DOMAIN-SUFFIX,local,DIRECT".to_string(),
                    "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve".to_string(),
                    "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve".to_string(),
                    "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve".to_string(),
                    "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve".to_string(),
                    "GEOIP,CN,DIRECT,no-resolve".to_string(),
                    format!("MATCH,{}", primary_group),
                ]
            };
            for r in default_rules {
                final_rules.push(Value::String(r));
            }
        } else {
            final_rules.extend(existing_rules);
        }
    }
    root.insert(Value::String("rules".into()), Value::Sequence(final_rules));

    // 4. Layer 3 强接管网关关键字段（遵循 OpenSurge 理念：保护本地控制面安全，避免原始订阅污染端口或暴露公网）
    root.remove(Value::String("port".into()));
    root.remove(Value::String("socks-port".into()));
    root.remove(Value::String("redir-port".into()));
    root.remove(Value::String("tproxy-port".into()));
    root.remove(Value::String("external-ui".into()));

    root.insert(
        Value::String("mixed-port".into()),
        Value::Number(params.mixed_port.into()),
    );
    root.insert(Value::String("allow-lan".into()), Value::Bool(false));
    root.insert(
        Value::String("bind-address".into()),
        Value::String("127.0.0.1".into()),
    );
    let effective_mihomo_mode = if use_rule_for_global_with_whitelist {
        "rule"
    } else {
        params.mode.to_mihomo_mode()
    };
    root.insert(
        Value::String("mode".into()),
        Value::String(effective_mihomo_mode.into()),
    );
    root.insert(
        Value::String("log-level".into()),
        Value::String("warning".into()),
    );
    root.insert(Value::String("ipv6".into()), Value::Bool(false));
    root.insert(
        Value::String("external-controller".into()),
        Value::String(format!("127.0.0.1:{}", params.controller_port)),
    );
    root.insert(
        Value::String("secret".into()),
        Value::String(params.controller_secret.clone()),
    );
    root.insert(Value::String("geodata-mode".into()), Value::Bool(has_geosite));
    root.insert(Value::String("geo-auto-update".into()), Value::Bool(false));
    root.insert(
        Value::String("find-process-mode".into()),
        Value::String("strict".into()),
    );

    if params.force_tun {
        if let Some(iface) = params
            .physical_interface
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            root.insert(
                Value::String("interface-name".into()),
                Value::String(iface.to_string()),
            );
        }
        root.insert(
            Value::String("dns".into()),
            Value::Mapping(build_takeover_dns_map(
                params.dns_port,
                params.bypass_wechat_dns,
                params.bypass_qq_dns,
            )),
        );
        root.insert(
            Value::String("tun".into()),
            Value::Mapping(build_takeover_tun_map(params.physical_interface.is_none())),
        );
    } else {
        let mut tun_map = Mapping::new();
        tun_map.insert("enable".into(), Value::Bool(false));
        root.insert(Value::String("tun".into()), Value::Mapping(tun_map));
    }

    // 确保开启统一连接统计
    let mut profile_map = Mapping::new();
    profile_map.insert("store-selected".into(), Value::Bool(true));
    profile_map.insert("store-fake-ip".into(), Value::Bool(false));
    root.insert(Value::String("profile".into()), Value::Mapping(profile_map));

    let rendered = serde_yaml::to_string(&Value::Mapping(root))
        .context("序列化运行期配置失败")?;

    Ok((
        rendered,
        SynthesizedMeta {
            primary_group,
            scenes,
            nodes,
        },
    ))
}

/// 生成「全局强制接管外部本地代理端口」的无环路配置：
/// 让本机所有软件、浏览器、UDP/WebRTC 与域名解析流量 100% 经虚拟网卡转发到指定本地端口（如 127.0.0.1:10808），
/// 同时放行目标代理程序自身与内网回环，确保不发生路由死循环。
pub fn synthesize_force_port_takeover_yaml(params: &ForcePortTakeoverParams) -> Result<String> {
    let mut root = Mapping::new();
    let proxy_name = "本地强接管出口";

    root.insert("mixed-port".into(), Value::Number(params.mixed_port.into()));
    root.insert("allow-lan".into(), Value::Bool(false));
    root.insert("bind-address".into(), Value::String("127.0.0.1".into()));
    root.insert("mode".into(), Value::String("rule".into()));
    root.insert("log-level".into(), Value::String("warning".into()));
    root.insert("ipv6".into(), Value::Bool(params.grouped));
    root.insert(
        "external-controller".into(),
        Value::String(format!("127.0.0.1:{}", params.controller_port)),
    );
    root.insert("secret".into(), Value::String(params.controller_secret.clone()));
    root.insert("find-process-mode".into(), Value::String("strict".into()));
    root.insert("geo-auto-update".into(), Value::Bool(false));

    let has_iface = params
        .physical_interface
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some();

    if let Some(iface) = params.physical_interface.as_deref().filter(|s| !params.use_system_proxy && !s.trim().is_empty()) {
        root.insert("interface-name".into(), Value::String(iface.to_string()));
    }

    if !params.use_system_proxy {
        let direct_dns = |family, fallback| params.family_routes.get(&family)
            .map_or(fallback, |route| *route == crate::models::FamilyRoute::Direct);
        root.insert(
            "dns".into(),
            Value::Mapping(build_takeover_dns_map(
                params.dns_port,
                direct_dns(crate::models::AppFamily::Wechat, params.bypass_wechat_dns),
                direct_dns(crate::models::AppFamily::Qq, params.bypass_qq_dns),
            )),
        );
        let mut tun = build_takeover_tun_map(!has_iface);
        if params.grouped {
            tun.insert("inet6-address".into(), Value::Sequence(vec!["fdfe:dcba:9876::1/126".into()]));
        }
        root.insert("tun".into(), Value::Mapping(tun));
    }

    let mut proxy = Mapping::new();
    proxy.insert("name".into(), Value::String(proxy_name.into()));
    let proto = if params.target_protocol.eq_ignore_ascii_case("http") {
        "http"
    } else {
        "socks5"
    };
    proxy.insert("type".into(), Value::String(proto.into()));
    proxy.insert("server".into(), Value::String("127.0.0.1".into()));
    proxy.insert("port".into(), Value::Number(params.target_port.into()));
    if proto == "socks5" {
        proxy.insert("udp".into(), Value::Bool(true));
    }
    let mut outbounds = vec![Value::Mapping(proxy)];
    let direct_target = if params.use_system_proxy {
        let iface = params.physical_interface.as_deref().filter(|s| !s.trim().is_empty())
            .context("未找到可用于直连的无线或有线网卡")?;
        let mut direct = Mapping::new();
        direct.insert("name".into(), "本地宽带".into());
        direct.insert("type".into(), "direct".into());
        direct.insert("ip-version".into(), "ipv4".into());
        direct.insert("interface-name".into(), iface.into());
        outbounds.push(Value::Mapping(direct));
        "本地宽带"
    } else { "DIRECT" };
    root.insert("proxies".into(), Value::Sequence(outbounds));

    let mut rules: Vec<Value> = Vec::new();
    // 1. 严防路由死循环：目标端口占用程序及常见代理核心直出真实物理网卡
    let mut bypass_procs: Vec<String> = vec![
        "xray.exe".into(),
        "v2ray.exe".into(),
        "v2rayN.exe".into(),
        "sing-box.exe".into(),
        "clash.exe".into(),
        "clash-verge.exe".into(),
        "mihomo.exe".into(),
    ];
    // In system-proxy mode WinGate's own website IP check must follow the default app route.
    if !params.use_system_proxy && !params.grouped { bypass_procs.push("WinGate.exe".into()); }
    if let Some(owner) = params
        .owner_process_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !bypass_procs.iter().any(|p| p.eq_ignore_ascii_case(owner)) {
            bypass_procs.insert(0, owner.to_string());
        }
    }
    for name in &bypass_procs {
        rules.push(Value::String(format!("PROCESS-NAME,{name},{direct_target}")));
    }
    if params.grouped || !params.family_routes.is_empty() {
        // LAN requests and the upstream core must never be forwarded back through the upstream.
        append_lan_rules(&mut rules);
        for (family, route) in &params.family_routes {
            let target = match route {
                crate::models::FamilyRoute::Proxy => proxy_name,
                crate::models::FamilyRoute::Direct => direct_target,
            };
            for matcher in family.matchers() {
                rules.push(Value::String(format!("{matcher},{target}")));
                // An HTTP outbound cannot carry UDP. Prevent a skipped proxy rule from falling through to DIRECT.
                if *route == crate::models::FamilyRoute::Proxy && proto == "http" {
                    rules.push(Value::String(format!("{matcher},REJECT")));
                }
            }
        }
    }
    // 2. 注入用户开启的“应用本地直连白名单”（例如微信、QQ，强制走物理网卡直连、绝不经过代理端口）
    for proc_name in &params.direct_whitelist_processes {
        let clean = sanitize_process_name(proc_name);
        if !clean.is_empty() && !bypass_procs.iter().any(|p| p.eq_ignore_ascii_case(&clean)) {
            rules.push(Value::String(format!("PROCESS-NAME,{clean},{direct_target}")));
        }
    }
    let mut seen_dirs = HashSet::new();
    for dir in &params.direct_whitelist_path_rules {
        let clean = sanitize_path_rule(dir);
        if !clean.is_empty() && seen_dirs.insert(clean.to_lowercase()) {
            rules.push(Value::String(format!(
                "PROCESS-PATH-REGEX,{},{}",
                path_rule_to_mihomo_regex(&clean),
                direct_target
            )));
        }
    }

    if params.grouped {
        // Programs already using the manual proxy enter the mixed port. Raw sockets enter through TUN.
        rules.push(Value::String(format!("IN-PORT,{},{proxy_name}", params.mixed_port)));
        rules.push(Value::String("MATCH,DIRECT".into()));
    } else {
        append_lan_rules(&mut rules);
        rules.push(Value::String(format!("MATCH,{proxy_name}")));
    }
    root.insert("rules".into(), Value::Sequence(rules));

    serde_yaml::to_string(&Value::Mapping(root)).context("生成强制接管运行配置失败")
}


impl crate::models::AppFamily {
    pub(crate) fn process_names(&self) -> Vec<&str> {
        use crate::models::AppFamily::*;
        match self {
            Program(name) => vec![name.as_str()],
            Openai => vec![
                "ChatGPT.exe",
                "codex.exe",
                "codex-app-server.exe",
                "codex-code-mode-host.exe",
                "codex-computer-use-swift.exe",
                "codex-windows-sandbox-service.exe",
                "codex-command-runner.exe",
                "node_repl.exe",
            ],
            // 仅匹配 Chrome 独有进程名；通用 helper 由 Google\Chrome\Application 与 GoogleUpdater 目录规则精确命中，避免误抢占 Edge 同名进程
            Chrome => vec![
                "chrome.exe",
                "chrome_proxy.exe",
                "chrome_pwa_launcher.exe",
            ],
            Antigravity => vec!["Antigravity.exe", "language_server.exe"],
            Wps => crate::windows::procman::WPS_MAIN_EXES.iter().chain(crate::windows::procman::WPS_BG_EXES).copied().collect(),
            Edge => EDGE_DIRECT_PROCESSES.to_vec(),
            Wechat => WECHAT_DIRECT_PROCESSES.to_vec(),
            Qq => QQ_DIRECT_PROCESSES.to_vec(),
            Workbuddy => WORKBUDDY_DIRECT_PROCESSES.to_vec(),
            Doubao => DOUBAO_DIRECT_PROCESSES.to_vec(),
            Doubaowork => DOUBAOWORK_DIRECT_PROCESSES.to_vec(),
            Qoder => QODER_DIRECT_PROCESSES.to_vec(),
        }
    }

    pub(crate) fn path_patterns(&self) -> Vec<String> {
        use crate::models::AppFamily::*;
        // 仅在专属安装目录内匹配共享辅助进程（node、pwsh、WebView 等），避免误伤无关工具
        let subdirs: &[&str] = match self {
            Program(_) => &[],
            Openai => &[
                r"WindowsApps[\\/]+OpenAI\.(?:Codex|ChatGPT|CodexPrimaryRuntime)[^\\/]*",
                r"\.codex",
                r"node_modules[\\/]@openai[\\/]codex(?:-win32-[^\\/]+)?",
                r"Programs[\\/](?:ChatGPT|Codex)",
            ],
            Chrome => &[
                r"Google[\\/]Chrome[\\/]Application",
                r"Google[\\/]GoogleUpdater",
            ],
            Antigravity => &[
                r"Programs[\\/]antigravity",
                r"\.gemini[\\/]antigravity",
                r"\.gemini[\\/]config[\\/]plugins",
            ],
            Wps => &[r"Kingsoft[\\/](?:WPS Office|WPSOFF~1)"],
            Edge => &[
                r"Microsoft[\\/]Edge[\\/]Application",
                r"Microsoft[\\/]EdgeUpdate",
            ],
            Wechat => &[r"Tencent[\\/](?:WeChat|Weixin)"],
            Qq => &[r"Tencent[\\/](?:QQ|QQNT|TIM)"],
            Workbuddy => &[
                r"(?:Programs|Program Files)[\\/]WorkBuddy(?:AI)?",
                r"\.workbuddy",
                r"@genieworkbuddy-desktop-updater",
            ],
            Doubao => &[
                r"AppData[\\/]Local[\\/]Doubao",
                r"AppData[\\/]Local[\\/]DoubaoLinkRouter",
                r"AppData[\\/]Local[\\/]aha_doctor[\\/]Doubao",
                r"AppData[\\/]Roaming[\\/]Doubao",
            ],
            Doubaowork => &[
                r"AppData[\\/]Local[\\/]DoubaoWork",
                r"AppData[\\/]Local[\\/]aha_doctor[\\/]DoubaoWork",
                r"AppData[\\/]Roaming[\\/]DoubaoWork",
            ],
            Qoder => &[
                r"Programs[\\/]Qoder(?:\s+CN)?",
                r"AppData[\\/]Local[\\/]Qoder(?:\s+CN)?",
                r"AppData[\\/]Local[\\/]qoder(?:-cn)?-updater",
                r"AppData[\\/]Roaming[\\/](?:Qoder|com\.qoder(?:cn)?\.app\.stable)",
                r"\.qoder",
            ],
        };
        subdirs.iter().map(|dir| format!(r"(?i)[\\/]{dir}[\\/]")).collect()
    }

    fn matchers(&self) -> Vec<String> {
        self.process_names().into_iter().map(|n| format!("PROCESS-NAME,{n}"))
            .chain(self.path_patterns().into_iter().map(|p| format!("PROCESS-PATH-REGEX,{p}"))).collect()
    }
}

fn append_lan_rules(rules: &mut Vec<Value>) {
    for lan_rule in [
        "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
        "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve",
        "IP-CIDR,172.16.0.0/12,DIRECT,no-resolve",
        "IP-CIDR,192.168.0.0/16,DIRECT,no-resolve",
        "IP-CIDR,169.254.0.0/16,DIRECT,no-resolve",
        "IP-CIDR6,::1/128,DIRECT,no-resolve",
        "IP-CIDR6,fc00::/7,DIRECT,no-resolve",
        "IP-CIDR6,fe80::/10,DIRECT,no-resolve",
    ] {
        rules.push(Value::String(lan_rule.into()));
    }
}

fn build_takeover_dns_map(
    dns_port: u16,
    bypass_wechat_dns: bool,
    bypass_qq_dns: bool,
) -> Mapping {
    let mut dns = Mapping::new();
    dns.insert("enable".into(), Value::Bool(true));
    dns.insert(
        "listen".into(),
        Value::String(format!("127.0.0.1:{}", dns_port)),
    );
    dns.insert("enhanced-mode".into(), Value::String("fake-ip".into()));
    dns.insert("fake-ip-range".into(), Value::String("198.18.0.1/16".into()));

    let mut fake_ip_filter: Vec<Value> = vec![
        Value::String("*.lan".into()),
        Value::String("*.local".into()),
        Value::String("+.msftconnecttest.com".into()),
        Value::String("+.msftncsi.com".into()),
    ];
    let mut policy_map = Mapping::new();
    let mut seen_domains: HashSet<&str> = HashSet::new();
    let cn_dns = Value::Sequence(vec![
        Value::String("119.29.29.29".into()),
        Value::String("223.5.5.5".into()),
    ]);

    if bypass_wechat_dns {
        for &d in WECHAT_DIRECT_DOMAINS {
            if seen_domains.insert(d) {
                fake_ip_filter.push(Value::String(d.into()));
                policy_map.insert(Value::String(d.into()), cn_dns.clone());
            }
        }
    }
    if bypass_qq_dns {
        for &d in QQ_DIRECT_DOMAINS {
            if seen_domains.insert(d) {
                fake_ip_filter.push(Value::String(d.into()));
                policy_map.insert(Value::String(d.into()), cn_dns.clone());
            }
        }
    }

    dns.insert("fake-ip-filter".into(), Value::Sequence(fake_ip_filter));
    if !policy_map.is_empty() {
        dns.insert("nameserver-policy".into(), Value::Mapping(policy_map));
    }
    dns.insert(
        "nameserver".into(),
        Value::Sequence(vec![
            Value::String("1.1.1.1".into()),
            Value::String("8.8.8.8".into()),
        ]),
    );
    // 让匹配本地直连名单的软件域名优先走干净的国内 DNS，避免受海外 DNS 超时或污染影响
    dns.insert(
        "direct-nameserver".into(),
        Value::Sequence(vec![
            Value::String("223.5.5.5".into()),
            Value::String("119.29.29.29".into()),
        ]),
    );
    dns.insert(
        "proxy-server-nameserver".into(),
        Value::Sequence(vec![Value::String("223.5.5.5".into())]),
    );
    dns
}

fn build_takeover_tun_map(auto_detect: bool) -> Mapping {
    let mut tun = Mapping::new();
    tun.insert("enable".into(), Value::Bool(true));
    tun.insert("device".into(), Value::String("WinGateTakeover".into()));
    tun.insert("stack".into(), Value::String("mixed".into()));
    tun.insert("auto-route".into(), Value::Bool(true));
    tun.insert("auto-detect-interface".into(), Value::Bool(auto_detect));
    tun.insert("strict-route".into(), Value::Bool(true));
    tun.insert(
        "dns-hijack".into(),
        Value::Sequence(vec![
            Value::String("any:53".into()),
            Value::String("tcp://any:53".into()),
        ]),
    );
    tun
}

/// 运行期配置预校验与事务式原子写入：
/// 必须通过 `mihomo -t -d <runtime_dir> -f runtime.candidate.yaml` 校验，失败则立刻回滚保留原配置
pub fn validate_and_commit_runtime_config(
    mihomo_bin: &Path,
    runtime_dir: &Path,
    candidate_yaml: &str,
) -> Result<std::path::PathBuf> {
    let final_path = runtime_dir.join("runtime.yaml");
    validate_runtime_candidate(mihomo_bin, runtime_dir, candidate_yaml, Some(&final_path))?;
    Ok(final_path)
}

pub(crate) fn validate_runtime_candidate(
    mihomo_bin: &Path,
    runtime_dir: &Path,
    candidate_yaml: &str,
    destination: Option<&Path>,
) -> Result<()> {
    std::fs::create_dir_all(runtime_dir)
        .with_context(|| format!("创建运行期目录失败: {}", runtime_dir.display()))?;

    let candidate_path = runtime_dir.join(format!("runtime.{}.yaml", uuid::Uuid::new_v4()));

    std::fs::write(&candidate_path, candidate_yaml).context("写入待校验配置失败")?;

    let mut cmd = Command::new(mihomo_bin);
    cmd.arg("-t")
        .arg("-d")
        .arg(runtime_dir)
        .arg("-f")
        .arg(&candidate_path);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let result = (|| {
        let output = cmd.output()
            .map_err(|_| anyhow!("无法启动内置加速核心进行配置检查，请确认程序文件完整"))?;
        anyhow::ensure!(output.status.success(), "这份订阅配置存在不兼容内容，已保留原来的可用线路");
        if let Some(path) = destination {
            std::fs::rename(&candidate_path, path).context("提交运行期配置失败")?;
        }
        Ok(())
    })();
    if candidate_path.exists() { let _ = std::fs::remove_file(&candidate_path); }
    result
}

pub fn sanitize_domain(raw: &str) -> String {
    let s = raw.trim().to_lowercase();
    let without_scheme = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(&s);
    let host_port = without_scheme.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    host.trim_matches('.').to_string()
}

fn build_select_group(name: &str, options: &[String]) -> Mapping {
    let mut m = Mapping::new();
    m.insert("name".into(), Value::String(name.into()));
    m.insert("type".into(), Value::String("select".into()));
    m.insert(
        "proxies".into(),
        Value::Sequence(options.iter().cloned().map(Value::String).collect()),
    );
    m
}

fn build_scene_options(
    primary_group: &str,
    proxy_names: &[String],
    include_direct: bool,
) -> Vec<String> {
    let mut opts = vec![primary_group.to_string()];
    for n in proxy_names {
        if !opts.contains(n) {
            opts.push(n.clone());
        }
    }
    if include_direct && !opts.iter().any(|x| x == "DIRECT") {
        opts.push("DIRECT".to_string());
    }
    opts
}

fn find_matching_select_group(groups: &[Value], keywords: &[&str]) -> Option<String> {
    for g in groups {
        let Some(m) = g.as_mapping() else { continue };
        let gtype = m
            .get(Value::String("type".into()))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !gtype.eq_ignore_ascii_case("select") {
            continue;
        }
        let Some(name) = m
            .get(Value::String("name".into()))
            .and_then(|v| v.as_str())
        else {
            continue;
        };
        let upper = name.to_uppercase();
        for kw in keywords {
            if upper.contains(&kw.to_uppercase()) || name.contains(kw) {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn first_select_group(groups: &[Value]) -> Option<String> {
    for g in groups {
        let Some(m) = g.as_mapping() else { continue };
        let gtype = m
            .get(Value::String("type".into()))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if gtype.eq_ignore_ascii_case("select") {
            if let Some(name) = m
                .get(Value::String("name".into()))
                .and_then(|v| v.as_str())
            {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn extract_group_options(groups: &[Value], group_name: &str) -> Vec<String> {
    for g in groups {
        let Some(m) = g.as_mapping() else { continue };
        let name = m
            .get(Value::String("name".into()))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if name == group_name {
            if let Some(seq) = m
                .get(Value::String("proxies".into()))
                .and_then(|v| v.as_sequence())
            {
                return seq
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect();
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn standalone_tun_config_preserves_vless_grpc_and_does_not_replace_running_config() -> Result<()> {
        let link = "vless://00000000-0000-4000-8000-000000000001@example.org:443?type=grpc&serviceName=test&security=reality&fp=chrome&sni=example.org&pbk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA#test";
        let (raw, _) = crate::config::parser::normalize_subscription_content(link)?;
        let mut params = sample_params();
        params.force_tun = true;
        params.physical_interface = Some("WLAN".into());
        let (yaml, meta) = synthesize_runtime_yaml(Some(&raw), &params, false)?;
        let cfg: Value = serde_yaml::from_str(&yaml)?;
        assert_eq!(cfg["tun"]["device"], "WinGateTakeover");
        assert_eq!(cfg["tun"]["enable"].as_bool(), Some(true));
        assert_eq!(cfg["interface-name"], "WLAN");
        assert_eq!(cfg["mode"], "rule");
        assert_eq!(meta.scenes[0].selected, "test");
        assert_eq!(cfg["proxies"][0]["grpc-opts"]["grpc-service-name"], "test");
        assert_eq!(cfg["proxies"][0]["reality-opts"]["support-x25519mlkem768"].as_bool(), Some(true));
        let core = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources/mihomo.exe");
        if cfg!(windows) && core.is_file() {
            let dir = std::env::temp_dir().join(format!("wingate_candidate_{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir)?;
            let live = dir.join("runtime.yaml");
            std::fs::write(&live, "mixed-port: 10080")?;
            let result = validate_runtime_candidate(&core, &dir, &yaml, None);
            let preserved = std::fs::read_to_string(&live)?;
            std::fs::remove_dir_all(dir)?;
            result?;
            assert_eq!(preserved, "mixed-port: 10080");
        }
        Ok(())
    }

    fn sample_params() -> SynthesisParams {
        SynthesisParams {
            mixed_port: 7897,
            mode: GatewayMode::Smart,
            controller_port: 19090,
            controller_secret: "testsecret123456".into(),
            personal_rules: vec![PersonalRule {
                id: "1".into(),
                domain: "https://Example.com/path".into(),
                action: "direct".into(),
                created_at: 1,
            }],
            family_routes: Default::default(),
            force_tun: false,
            physical_interface: None,
            dns_port: 1053,
            direct_whitelist_processes: collect_direct_whitelist_processes(true, true, true, true, true, &[]),
            direct_whitelist_path_rules: vec![r"C:\Users\demo\.workbuddy".into()],
            bypass_wechat_dns: true,
            bypass_qq_dns: true,
        }
    }

    #[test]
    fn test_three_layer_synthesis_and_real_mihomo_validation() {
        let raw_sub = r#"
proxies:
  - name: "日本高速 01"
    type: ss
    server: 198.51.100.10
    port: 8388
    cipher: aes-256-gcm
    password: "demo-password"
  - name: "新加坡看剧 02"
    type: trojan
    server: 198.51.100.20
    port: 443
    password: "demo-password"
"#;

        let resources_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        let mihomo_bin = resources_dir.join("mihomo.exe");
        let runtime_dir =
            std::env::temp_dir().join(format!("wingate_synth_test_{}", uuid::Uuid::new_v4()));

        ensure_geo_files(&resources_dir, &runtime_dir).unwrap();
        let has_geosite = runtime_dir.join("geosite.dat").exists();

        let (yaml, meta) =
            synthesize_runtime_yaml(Some(raw_sub), &sample_params(), has_geosite).unwrap();
        assert_eq!(meta.nodes.len(), 2);
        assert!(!yaml.contains("url-test"));
        assert_eq!(meta.scenes[0].selected, "日本高速 01");
        assert!(yaml.contains("PROCESS-NAME,WeChat.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,Weixin.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,QQ.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,QQNT.exe,DIRECT"));
        assert!(yaml.contains("DOMAIN-SUFFIX,example.com,DIRECT"));
        assert!(yaml.contains("external-controller: 127.0.0.1:19090"));

        // 验证「全部加速 + 微信/QQ 白名单」自动切为 rule + MATCH，确保白名单绝不被 global 模式绕过
        let mut global_params = sample_params();
        global_params.mode = GatewayMode::Global;
        let (global_yaml, _) =
            synthesize_runtime_yaml(Some(raw_sub), &global_params, has_geosite).unwrap();
        assert!(global_yaml.contains("mode: rule"));
        assert!(global_yaml.contains("PROCESS-NAME,WeChat.exe,DIRECT"));
        assert!(global_yaml.contains("PROCESS-NAME,QQ.exe,DIRECT"));
        assert!(global_yaml.contains(&format!("MATCH,{}", meta.primary_group)));

        if mihomo_bin.exists() {
            // 1. 合法配置应通过真实 mihomo -t 校验并写入 runtime.yaml
            let committed =
                validate_and_commit_runtime_config(&mihomo_bin, &runtime_dir, &yaml).unwrap();
            assert!(committed.exists());

            // 1b. 全部加速 + 微信/QQ 白名单配置也必须通过真实 mihomo -t 校验
            let committed_global =
                validate_and_commit_runtime_config(&mihomo_bin, &runtime_dir, &global_yaml)
                    .unwrap();
            assert!(committed_global.exists());

            // 2. 故意传入非法配置，必须校验失败且保留原有的 runtime.yaml（事务回滚保障）
            let broken_yaml = "proxies:\n  - name: broken\n    type: unknown_bad_proto\n";
            let err =
                validate_and_commit_runtime_config(&mihomo_bin, &runtime_dir, broken_yaml);
            assert!(err.is_err());
            let still_valid = std::fs::read_to_string(&committed).unwrap();
            assert!(still_valid.contains("日本高速 01"));
        }

        let _ = std::fs::remove_dir_all(&runtime_dir);
    }

    #[test]
    fn external_tun_uses_a_physical_ipv4_outbound_for_edge_only_when_selected() {
        let mut p = ForcePortTakeoverParams {
            grouped: false,            family_routes: Default::default(),
            use_system_proxy: true, target_port: 10808, target_protocol: "socks5".into(),
            owner_process_name: None, physical_interface: Some("WLAN".into()), mixed_port: 7897,
            controller_port: 19090, controller_secret: "test".into(), dns_port: 1053,
            direct_whitelist_processes: collect_direct_whitelist_processes(true, false, false, true, false, &[]),
            direct_whitelist_path_rules: vec![r"C:\Program Files\WorkBuddy".into()],
            bypass_wechat_dns: false, bypass_qq_dns: false,
        };
        let yaml: Value = serde_yaml::from_str(&synthesize_force_port_takeover_yaml(&p).unwrap()).unwrap();
        assert!(yaml.get("tun").is_none());
        assert!(yaml.get("interface-name").is_none());
        let direct = &yaml["proxies"][1];
        assert_eq!(direct["interface-name"].as_str(), Some("WLAN"));
        assert_eq!(direct["ip-version"].as_str(), Some("ipv4"));
        let rules = yaml["rules"].as_sequence().unwrap();
        assert!(rules.iter().any(|r| r.as_str() == Some("PROCESS-NAME,msedge.exe,本地宽带")));
        assert!(rules.iter().any(|r| r.as_str().is_some_and(|s| s.starts_with("PROCESS-PATH-REGEX,") && s.contains("WorkBuddy") && s.ends_with(",本地宽带"))));
        assert!(!rules.iter().any(|r| r.as_str() == Some("PROCESS-NAME,WinGate.exe,本地宽带")));
        assert_eq!(rules.last().unwrap().as_str(), Some("MATCH,本地强接管出口"));
        p.direct_whitelist_processes.clear();
        p.direct_whitelist_path_rules.clear();
        assert!(!synthesize_force_port_takeover_yaml(&p).unwrap().contains("msedge.exe"));
        p.physical_interface = None;
        assert!(synthesize_force_port_takeover_yaml(&p).is_err());
    }

    #[test]
    fn grouped_routes_validate_with_mihomo_and_keep_unknown_traffic_on_its_original_ingress() -> Result<()> {
        use crate::models::{AppFamily::*, FamilyRoute::*};
        let resources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        let dir = std::env::temp_dir().join(format!("wingate-groups-{}", uuid::Uuid::new_v4()));
        ensure_geo_files(&resources, &dir)?;
        let mut params = ForcePortTakeoverParams {
            grouped: true,
            family_routes: [
                (Openai, Proxy),
                (Chrome, Proxy),
                (Antigravity, Proxy),
                (Wps, Direct),
                (Edge, Proxy),
                (Doubao, Direct),
                (Doubaowork, Direct),
                (Qoder, Direct),
                (Program("cursor.exe".into()), Proxy),
            ].into_iter().collect(),
            use_system_proxy: false, target_port: 10808, target_protocol: "socks5".into(),
            owner_process_name: Some("xray.exe".into()), physical_interface: None, mixed_port: 17897,
            controller_port: 19095, controller_secret: "test".into(), dns_port: 11053,
            direct_whitelist_processes: vec!["msedge.exe".into()], direct_whitelist_path_rules: vec![],
            bypass_wechat_dns: false, bypass_qq_dns: false,
        };
        for protocol in ["http", "socks5"] {
            params.target_protocol = protocol.into();
            let yaml = synthesize_force_port_takeover_yaml(&params)?;
            validate_and_commit_runtime_config(&resources.join("mihomo.exe"), &dir, &yaml)?;
            let config: Value = serde_yaml::from_str(&yaml)?;
            assert_eq!(config["tun"]["enable"].as_bool(), Some(true));
            let rules: Vec<_> = config["rules"].as_sequence().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
            let index = |rule: &str| rules.iter().position(|r| *r == rule).unwrap();
            assert!(index("PROCESS-NAME,xray.exe,DIRECT") < index("PROCESS-NAME,codex.exe,本地强接管出口"));
            assert!(index("IP-CIDR,127.0.0.0/8,DIRECT,no-resolve") < index("PROCESS-NAME,ChatGPT.exe,本地强接管出口"));
            assert!(index("PROCESS-NAME,msedge.exe,本地强接管出口") < index("PROCESS-NAME,msedge.exe,DIRECT"));
            assert!(index("PROCESS-NAME,wpscloudsvr.exe,DIRECT") < index("IN-PORT,17897,本地强接管出口"));
            assert!(rules.contains(&"PROCESS-NAME,chrome.exe,本地强接管出口"));
            assert!(!rules.contains(&"PROCESS-NAME,notification_helper.exe,本地强接管出口"));
            assert!(!rules.contains(&"PROCESS-NAME,elevation_service.exe,本地强接管出口"));
            assert!(rules.contains(&"PROCESS-NAME,Antigravity.exe,本地强接管出口"));
            assert!(rules.contains(&"PROCESS-NAME,language_server.exe,本地强接管出口"));
            assert!(rules.contains(&"PROCESS-NAME,Doubao.exe,DIRECT"));
            assert!(rules.contains(&"PROCESS-NAME,DoubaoWork.exe,DIRECT"));
            assert!(rules.contains(&"PROCESS-NAME,Qoder.exe,DIRECT"));
            assert!(rules.contains(&"PROCESS-NAME,Qoder CN.exe,DIRECT"));
            assert!(rules.contains(&"PROCESS-NAME,cursor.exe,本地强接管出口"));
            assert_eq!(rules.last(), Some(&"MATCH,DIRECT"));
            assert_eq!(rules.contains(&"PROCESS-NAME,codex.exe,REJECT"), protocol == "http");
        }
        let openai_paths = regex::RegexSet::new(Openai.path_patterns())?;
        assert!(openai_paths.is_match(r"C:\Program Files\WindowsApps\OpenAI.Codex_1.2_x64__abc\app\resources\node.exe"));
        assert!(openai_paths.is_match(r"C:\Program Files\WindowsApps\OpenAI.CodexPrimaryRuntime.v26-1130-87-0_26.1130.87.0_x64__3k8sg7r9htsxt\dependencies\node\bin\node.exe"));
        assert!(openai_paths.is_match(r"C:\Users\htto5\.codex\plugins\.plugin-appserver\codex-command-runner.exe"));
        assert!(!openai_paths.is_match(r"C:\Program Files\nodejs\node.exe"));
        let ag_paths = regex::RegexSet::new(Antigravity.path_patterns())?;
        assert!(ag_paths.is_match(r"C:\Users\htto5\AppData\Local\Programs\antigravity\resources\bin\language_server.exe"));
        assert!(ag_paths.is_match(r"C:\Users\htto5\.gemini\antigravity\plugin_data\gdrive\bin\gdrive-1015343799.exe"));
        assert!(!ag_paths.is_match(r"C:\Windows\System32\cmd.exe"));
        let chrome_paths = regex::RegexSet::new(Chrome.path_patterns())?;
        assert!(chrome_paths.is_match(r"C:\Program Files\Google\Chrome\Application\158.0.8127.89\notification_helper.exe"));
        assert!(!chrome_paths.is_match(r"C:\Program Files (x86)\Microsoft\Edge\Application\158.0.4370.45\notification_helper.exe"));
        let edge_paths = regex::RegexSet::new(Edge.path_patterns())?;
        assert!(edge_paths.is_match(r"C:\Program Files (x86)\Microsoft\Edge\Application\158.0.4370.45\notification_helper.exe"));
        assert!(edge_paths.is_match(r"C:\Program Files (x86)\Microsoft\EdgeUpdate\1.3.323.19\MicrosoftEdgeUpdate.exe"));
        assert!(!edge_paths.is_match(r"C:\Windows\System32\cmd.exe"));
        let wb_paths = regex::RegexSet::new(Workbuddy.path_patterns())?;
        assert!(wb_paths.is_match(r"C:\Program Files\WorkBuddy\WorkBuddy.exe"));
        assert!(wb_paths.is_match(r"C:\Program Files\WorkBuddyAI\WorkBuddyAI.exe"));
        assert!(wb_paths.is_match(r"C:\Users\htto5\AppData\Local\@genieworkbuddy-desktop-updater\installer.exe"));
        let doubao_paths = regex::RegexSet::new(Doubao.path_patterns())?;
        assert!(doubao_paths.is_match(r"C:\Users\htto5\AppData\Local\Doubao\Application\app\aha_doctor\aha_doctor.exe"));
        assert!(doubao_paths.is_match(r"C:\Users\htto5\AppData\Local\DoubaoLinkRouter\bin\2.38.20\DoubaoLinkRouter.exe"));
        assert!(!doubao_paths.is_match(r"C:\Users\htto5\AppData\Local\DoubaoWork\Application\app\DoubaoWork.exe"));
        let dw_paths = regex::RegexSet::new(Doubaowork.path_patterns())?;
        assert!(dw_paths.is_match(r"C:\Users\htto5\AppData\Local\DoubaoWork\Application\app\DoubaoWork.exe"));
        assert!(dw_paths.is_match(r"C:\Users\htto5\AppData\Local\aha_doctor\DoubaoWork\aha.exe"));
        assert!(!dw_paths.is_match(r"C:\Users\htto5\AppData\Local\Doubao\Application\Doubao.exe"));
        let qoder_paths = regex::RegexSet::new(Qoder.path_patterns())?;
        assert!(qoder_paths.is_match(r"C:\Users\htto5\AppData\Local\Programs\Qoder\Qoder.exe"));
        assert!(qoder_paths.is_match(r"C:\Users\htto5\AppData\Local\Programs\Qoder CN\Qoder CN.exe"));
        assert!(qoder_paths.is_match(r"C:\Users\htto5\.qoder\bin\qoder-computer-use\QoderComputerUse.exe"));
        assert!(!qoder_paths.is_match(r"C:\Windows\System32\cmd.exe"));
        assert!(regex::RegexSet::new(Wps.path_patterns())?.is_match(r"C:\Kingsoft\WPS Office\12\office6\helper.exe"));
        assert!(regex::RegexSet::new(Wps.path_patterns())?.is_match(r"C:\Users\htto5\AppData\Local\Kingsoft\WPSOFF~1\1210~1.296\office6\wps.exe"));
        params.family_routes.clear();
        assert!(!synthesize_force_port_takeover_yaml(&params)?.contains("PROCESS-NAME,codex.exe"));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn test_force_port_takeover_yaml_passes_real_mihomo_validation() {
        let resources_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        let mihomo_bin = resources_dir.join("mihomo.exe");
        let runtime_dir =
            std::env::temp_dir().join(format!("wingate_takeover_test_{}", uuid::Uuid::new_v4()));
        ensure_geo_files(&resources_dir, &runtime_dir).unwrap();

        let whitelist = collect_direct_whitelist_processes(
            true,
            true,
            true,
            true,
            true,
            &["C:\\Apps\\baidunetdisk.exe".into()],
        );
        let yaml = synthesize_force_port_takeover_yaml(&ForcePortTakeoverParams {
            grouped: false,            family_routes: Default::default(),
            use_system_proxy: false,
            target_port: 10808,
            target_protocol: "socks5".into(),
            owner_process_name: Some("v2rayN.exe".into()),
            physical_interface: None,
            mixed_port: 17897,
            controller_port: 19095,
            controller_secret: "takeovertestsecret".into(),
            dns_port: 11053,
            direct_whitelist_processes: whitelist,
            direct_whitelist_path_rules: vec![r"C:\Program Files\WorkBuddy".into(), r"C:\Users\htto5\.workbuddy".into()],
            bypass_wechat_dns: true,
            bypass_qq_dns: true,
        })
        .unwrap();

        assert!(yaml.contains("device: WinGateTakeover"));
        assert!(yaml.contains("PROCESS-NAME,v2rayN.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,WeChat.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,Weixin.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,QQ.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,QQNT.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-NAME,baidunetdisk.exe,DIRECT"));
        assert!(yaml.contains("PROCESS-PATH-REGEX,"));
        // 确认过宽的系统目录会被自动拒绝，不会误放行系统目录
        assert!(sanitize_path_rule(r"C:\Users\htto5").is_empty());
        assert!(sanitize_path_rule(r"C:\Program Files").is_empty());
        assert!(sanitize_path_rule(r"C:\Windows").is_empty());
        assert!(yaml.contains("+.weixin.qq.com"));
        assert!(yaml.contains("+.qq.com"));
        assert!(yaml.contains("nameserver-policy:"));
        assert!(yaml.contains("MATCH,本地强接管出口"));

        if mihomo_bin.exists() {
            let committed =
                validate_and_commit_runtime_config(&mihomo_bin, &runtime_dir, &yaml).unwrap();
            assert!(committed.exists());
        }
        let _ = std::fs::remove_dir_all(&runtime_dir);
    }
}
