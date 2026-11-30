use std::process::Command;
use std::time::{Duration, Instant};

use crate::models::{HealthCheckItem, HealthCheckReport, RescueStepResult};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 刷新 Windows 系统域名解析缓存（无弹窗静默执行）
pub fn flush_system_dns() -> RescueStepResult {
    #[cfg(windows)]
    {
        let output = Command::new("ipconfig")
            .arg("/flushdns")
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        match output {
            Ok(out) if out.status.success() => RescueStepResult {
                label: "刷新系统网络缓存".into(),
                ok: true,
                detail: "已清理残留的网页地址缓存".into(),
            },
            Ok(_) => RescueStepResult {
                label: "刷新系统网络缓存".into(),
                ok: false,
                detail: "系统未能完成缓存刷新，请稍后重试".into(),
            },
            Err(_) => RescueStepResult {
                label: "刷新系统网络缓存".into(),
                ok: false,
                detail: "调用系统网络工具失败".into(),
            },
        }
    }

    #[cfg(not(windows))]
    {
        RescueStepResult {
            label: "刷新系统网络缓存".into(),
            ok: true,
            detail: "非 Windows 环境已跳过".into(),
        }
    }
}

/// 探测单个目标网站的连通性与响应耗时
async fn probe_url(
    client: &reqwest::Client,
    name: &str,
    category: &str,
    url: &str,
) -> HealthCheckItem {
    let start = Instant::now();
    match client.get(url).send().await {
        Ok(resp) if resp.status().as_u16() < 500 => {
            let ms = start.elapsed().as_millis().min(9999) as u32;
            HealthCheckItem {
                name: name.to_string(),
                category: category.to_string(),
                reachable: true,
                latency_ms: Some(ms),
                detail: format!("连接正常 · {}ms", ms),
            }
        }
        Ok(resp) => HealthCheckItem {
            name: name.to_string(),
            category: category.to_string(),
            reachable: false,
            latency_ms: None,
            detail: format!("目标返回异常状态（{}）", resp.status().as_u16()),
        },
        Err(err) => {
            let detail = if err.is_timeout() {
                "连接超时，未能收到回应".to_string()
            } else {
                "无法建立连接".to_string()
            };
            HealthCheckItem {
                name: name.to_string(),
                category: category.to_string(),
                reachable: false,
                latency_ms: None,
                detail,
            }
        }
    }
}

/// 执行一键连通性体检：同时检查国内基础网络与海外加速通路，用通俗中文给出明确诊断
pub async fn run_connectivity_health_check(
    gateway_running: bool,
    mixed_port: u16,
) -> HealthCheckReport {
    // 国内检测强制直连，确保准确判断宽带本身是否正常
    let direct_client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(4))
        .user_agent("WinGate-HealthCheck/1.0")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    // 海外检测在加速开启时走本地代理端口，暂停时走直连
    let overseas_client = if gateway_running {
        let proxy_url = format!("http://127.0.0.1:{}", mixed_port);
        reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(&proxy_url).expect("构建本地检测通道失败"))
            .timeout(Duration::from_secs(5))
            .user_agent("WinGate-HealthCheck/1.0")
            .build()
            .unwrap_or_else(|_| direct_client.clone())
    } else {
        direct_client.clone()
    };

    let (cn1, cn2, intl1, intl2) = tokio::join!(
        probe_url(
            &direct_client,
            "国内网络（百度）",
            "domestic",
            "https://www.baidu.com/favicon.ico"
        ),
        probe_url(
            &direct_client,
            "国内网络（阿里云）",
            "domestic",
            "https://alidns.com"
        ),
        probe_url(
            &overseas_client,
            "海外网站（Google）",
            "overseas",
            "https://www.google.com/generate_204"
        ),
        probe_url(
            &overseas_client,
            "海外视频（YouTube）",
            "overseas",
            "https://www.youtube.com/generate_204"
        ),
    );

    let items = vec![cn1, cn2, intl1, intl2];
    let domestic_ok = items
        .iter()
        .filter(|i| i.category == "domestic")
        .any(|i| i.reachable);
    let overseas_ok = items
        .iter()
        .filter(|i| i.category == "overseas")
        .any(|i| i.reachable);

    let (diagnosis_level, diagnosis_title, diagnosis_detail) = if !domestic_ok {
        (
            "error".to_string(),
            "本地宽带或 Wi-Fi 似乎断开了".to_string(),
            "国内常用网站均无法连接，建议先检查电脑是否连上路由器，或点击上方「一键网络急救」清理系统网络状态。".to_string(),
        )
    } else if !gateway_running {
        if overseas_ok {
            (
                "healthy".to_string(),
                "当前网络直连畅通".to_string(),
                "电脑宽带正常，当前处于暂停直连状态；如需使用智能分流，可在主页开启加速。".to_string(),
            )
        } else {
            (
                "warning".to_string(),
                "本地宽带正常（加速当前已暂停）".to_string(),
                "国内网站访问顺畅。你目前暂停了加速服务，因此海外网站无法打开属于正常现象，打开主页主开关即可恢复。".to_string(),
            )
        }
    } else if overseas_ok {
        (
            "healthy".to_string(),
            "国内与海外网络均畅通无阻".to_string(),
            "本地宽带和当前加速线路都工作正常，可以放心上网。".to_string(),
        )
    } else {
        (
            "warning".to_string(),
            "本地宽带正常，但当前加速线路超时".to_string(),
            "你的电脑网络本身没问题，但当前所选的地区线路响应超时。建议前往「线路订阅」点击「自动切换到最快线路」或更新订阅。".to_string(),
        )
    };

    HealthCheckReport {
        diagnosis_level,
        diagnosis_title,
        diagnosis_detail,
        items,
    }
}
