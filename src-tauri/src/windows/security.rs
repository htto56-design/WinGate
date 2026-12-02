use std::net::IpAddr;
use std::time::Duration;

use chrono::Local;
use serde_json::Value;

use crate::models::{DnsLeakInfo, IpGeoInfo, NetworkEnvironmentReport, OpenPortInfo};
use crate::windows::geo::{country_code_to_flag, country_code_to_zh, OfflineGeoReader};
use crate::windows::netmon::LocalNetMonitor;
use crate::windows::sysproxy;

/// All exit probes below use HTTPS. In WinINet's per-protocol form the
/// left side selects the destination protocol, not the proxy transport.
fn https_probe_proxy(server: &str) -> Option<String> {
    let mut socks = None;
    for entry in server.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let endpoint = |value: &str, scheme: &str| {
            if value.contains("://") { value.to_owned() } else { format!("{scheme}://{value}") }
        };
        match entry.split_once('=') {
            Some((key, value)) if key.trim().eq_ignore_ascii_case("https") =>
                return Some(endpoint(value.trim(), "http")),
            Some((key, value)) if key.trim().eq_ignore_ascii_case("socks") =>
                socks = Some(endpoint(value.trim(), "socks4")),
            None => return Some(endpoint(entry, "http")),
            _ => {}
        }
    }
    socks
}

fn local_probe_port(proxy: &str) -> Option<u16> {
    let url = url::Url::parse(proxy).ok()?;
    let local = match url.host()? {
        url::Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    if local { url.port_or_known_default() } else { None }
}

fn build_effective_proxy_url(
    gateway_running: bool, mixed_port: u16, system_proxy: Option<&str>, proxy_owner: Option<&str>,
) -> (Option<String>, String) {
    if gateway_running {
        return (
            Some(format!("http://127.0.0.1:{}", mixed_port)),
            format!("当前由 WinGate 接管出口（端口 {}）", mixed_port),
        );
    }

    if let Some(server) = system_proxy {
        if let Some(url) = https_probe_proxy(server) {
            let owner = proxy_owner.unwrap_or("系统代理");
            return (Some(url), format!("HTTPS 检测使用{}（{}）", owner, server));
        }
        return (None, "当前手动代理仅用于其他协议，HTTPS 检测使用系统直连线路".into());
    }

    if let Some(tun_name) = LocalNetMonitor::detect_conflict_tun_adapter() {
        return (
            None,
            format!("当前电脑正通过外部代理虚拟网卡（{}）联网", tun_name),
        );
    }

    (None, "当前为电脑原生宽带直连（未启用系统代理）".to_string())
}

/// 纯客观检测当前网络环境：
/// 1. 国内直连出口 IP & 归属地 vs 当前海外/代理出口 IP & 归属地（含 Cloudflare 交叉判定）
/// 2. 域名解析（DNS）出口归属地检测
/// 3. 开放端口客观统计（不干预用户防火墙或无关系统设置）
pub async fn inspect_network_environment(
    gateway_running: bool,
    mixed_port: u16,
    open_ports: &[OpenPortInfo],
    ip_only: bool,
) -> NetworkEnvironmentReport {
    let sys_proxy_state = sysproxy::read_system_proxy().ok();
    let detected_system_proxy = sys_proxy_state
        .as_ref()
        .filter(|s| s.enabled && !s.server.trim().is_empty())
        .map(|s| s.server.trim().to_string());

    let detected_proxy_process = detected_system_proxy
        .as_deref()
        .and_then(https_probe_proxy)
        .as_deref().and_then(local_probe_port)
        .and_then(|port| {
            open_ports
                .iter()
                .find(|p| p.protocol == "TCP" && p.port == port)
                .map(|p| p.display_name.clone())
        });

    let (effective_proxy_url, route_mode_summary) =
        build_effective_proxy_url(gateway_running, mixed_port, detected_system_proxy.as_deref(), detected_proxy_process.as_deref());

    let direct_client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(7))
        .user_agent("WinGate-EnvCheck/1.0")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let effective_client = match &effective_proxy_url {
        Some(purl) => reqwest::Proxy::all(purl)
            .ok()
            .and_then(|p| {
                reqwest::Client::builder()
                    .proxy(p)
                    .timeout(Duration::from_secs(7))
                    .user_agent("WinGate-EnvCheck/1.0")
                    .build()
                    .ok()
            }),
        None => Some(direct_client.clone()),
    };

    let ((domestic_ip, domestic_response_ms), (effective_ip, cf_trace, dns_raw)) = tokio::join!(
        async {
            let Some(ip) = LocalNetMonitor::physical_ipv4() else {
                return (IpGeoInfo { detail: "未找到已连接的本地 IPv4 宽带网卡".into(), ..Default::default() }, None);
            };
            match reqwest::Client::builder().no_proxy().local_address(IpAddr::V4(ip))
                .timeout(Duration::from_secs(7)).build() {
                Ok(physical) => {
                    let (geo, trace) = tokio::join!(fetch_domestic_ip(&physical), fetch_cloudflare_trace(&physical));
                    (geo_for_site(geo, trace.ip.as_deref(), trace.country.as_deref()), trace.response_ms)
                }
                Err(err) => (IpGeoInfo { detail: format!("绑定宽带网卡失败：{err}"), ..Default::default() }, None),
            }
        },
        async {
            let Some(client) = effective_client.as_ref() else {
                return (IpGeoInfo { detail: "无法使用配置的代理检测出口".into(), ..Default::default() }, SiteTrace::default(), None);
            };
            tokio::join!(fetch_effective_geo_ip(client), fetch_cloudflare_trace(client),
                async { if ip_only { None } else { fetch_dns_exit(client).await } })
        },
    );

    let SiteTrace { ip: cloudflare_ip, country: cloudflare_country, response_ms: effective_response_ms } = cf_trace;
    let effective_ip = geo_for_site(effective_ip, cloudflare_ip.as_deref(), cloudflare_country.as_deref());
    let dns_leak = evaluate_dns_leak(dns_raw, &effective_ip, effective_proxy_url.is_some());

    let total_port_count = open_ports.len();
    let exposed_port_count = open_ports
        .iter()
        .filter(|p| p.scope == "lan_exposed")
        .count();
    let in_use_port_count = open_ports.iter().filter(|p| p.in_use).count();
    let high_risk_port_count = open_ports
        .iter()
        .filter(|p| p.risk_level == "high")
        .count();

    NetworkEnvironmentReport {
        checked_at: Local::now().timestamp(),
        route_mode_summary,
        detected_system_proxy,
        detected_proxy_process,
        domestic_ip,
        effective_ip,
        domestic_response_ms,
        effective_response_ms,
        cloudflare_country,
        cloudflare_ip,
        dns_leak,
        total_port_count,
        exposed_port_count,
        in_use_port_count,
        high_risk_port_count,
    }
}

/// Different destinations may see different public addresses. Compare both routes at the same site
/// and retain city/ISP details only if they describe the address seen there.
fn geo_for_site(geo: IpGeoInfo, ip: Option<&str>, region: Option<&str>) -> IpGeoInfo {
    let Some(ip) = ip.filter(|ip| ip.parse::<IpAddr>().is_ok()) else { return geo; };
    if geo.reachable && geo.ip == ip { return geo; }
    let code = region.unwrap_or_default();
    IpGeoInfo {
        reachable: true, ip: ip.into(), flag: country_code_to_flag(code),
        country_code: code.into(), country: country_code_to_zh(code).into(),
        source: "Cloudflare".into(), ..Default::default()
    }
}

/// 精确反查任意一组公网 IP 的归属地（国家、省市、运营商），专用于标明 WebRTC 泄露出的每个公网 IP 在哪儿
pub async fn lookup_ips_geo(
    ips: Vec<String>,
    gateway_running: bool,
    mixed_port: u16,
    offline_geo: std::sync::Arc<std::sync::RwLock<OfflineGeoReader>>,
) -> Vec<IpGeoInfo> {
    let system = sysproxy::read_system_proxy().ok().filter(|s| s.enabled && !s.server.is_empty());
    let (effective_proxy_url, _) = build_effective_proxy_url(gateway_running, mixed_port, system.as_ref().map(|s| s.server.as_str()), None);

    let direct_client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .user_agent("WinGate-GeoLookup/1.0")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let proxy_client = effective_proxy_url
        .as_deref()
        .and_then(|u| reqwest::Proxy::all(u).ok())
        .and_then(|p| {
            reqwest::Client::builder()
                .proxy(p)
                .timeout(Duration::from_secs(3))
                .user_agent("WinGate-GeoLookup/1.0")
                .build()
                .ok()
        });

    // 全部 IP 并发反查，不再逐个串行等待
    let futs = ips
        .into_iter()
        .map(|raw| raw.trim().to_string())
        .filter(|ip| !ip.is_empty())
        .take(8)
        .map(|ip| {
            let direct = direct_client.clone();
            let proxy = proxy_client.clone();
            let geo = offline_geo.clone();
            async move { lookup_single_ip_geo(&ip, &direct, proxy.as_ref(), &geo).await }
        });
    futures_util::future::join_all(futs).await
}

async fn lookup_single_ip_geo(
    ip: &str,
    direct_client: &reqwest::Client,
    proxy_client: Option<&reqwest::Client>,
    offline_geo: &std::sync::RwLock<OfflineGeoReader>,
) -> IpGeoInfo {
    // 1. 优先用当前可用通道查 ipwho.is（支持国内+海外 IP 精确省市与运营商）
    let primary = proxy_client.unwrap_or(direct_client);
    if let Ok(resp) = primary
        .get(format!("https://ipwho.is/{}?lang=zh-CN", ip))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(v) = resp.json::<Value>().await {
                if v.get("success").and_then(|x| x.as_bool()).unwrap_or(false) {
                    let country = v.get("country").and_then(|x| x.as_str()).unwrap_or("");
                    let code = v.get("country_code").and_then(|x| x.as_str()).unwrap_or("");
                    let region = v.get("region").and_then(|x| x.as_str()).unwrap_or("");
                    let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("");
                    let isp = v
                        .get("connection")
                        .and_then(|c| c.get("isp").or_else(|| c.get("org")))
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    return IpGeoInfo {
                        reachable: true,
                        ip: ip.to_string(),
                        country: country.to_string(),
                        country_code: code.to_uppercase(),
                        flag: country_code_to_flag(code),
                        region: region.to_string(),
                        city: city.to_string(),
                        isp: isp.to_string(),
                        source: "ipwho.is".into(),
                        detail: format_geo_summary(country, region, city, isp),
                    };
                }
            }
        }
    }

    // 2. 回退国内直连接口 ip.useragentinfo.com（对国内宽带 IP 省市运营商极其精准）
    if let Ok(resp) = direct_client
        .get(format!("https://ip.useragentinfo.com/json?ip={}", ip))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(v) = resp.json::<Value>().await {
                let country = v.get("country").and_then(|x| x.as_str()).unwrap_or("");
                if !country.is_empty() {
                    let province = v.get("province").and_then(|x| x.as_str()).unwrap_or("");
                    let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("");
                    let isp = v.get("isp").and_then(|x| x.as_str()).unwrap_or("");
                    let code = v.get("short_name").and_then(|x| x.as_str()).unwrap_or("");
                    return IpGeoInfo {
                        reachable: true,
                        ip: ip.to_string(),
                        country: country.to_string(),
                        country_code: code.to_uppercase(),
                        flag: country_code_to_flag(code),
                        region: province.to_string(),
                        city: city.to_string(),
                        isp: isp.to_string(),
                        source: "国内归属库".into(),
                        detail: format_geo_summary(country, province, city, isp),
                    };
                }
            }
        }
    }

    // 3. 离线 country.mmdb 兜底，保证绝不返回空白
    if let Ok(parsed_ip) = ip.parse::<IpAddr>() {
        let (code, zh, flag) = match offline_geo.read() {
            Ok(g) => g.lookup(parsed_ip),
            Err(_) => (String::new(), "未知".to_string(), "🌐".to_string()),
        };
        return IpGeoInfo {
            reachable: true,
            ip: ip.to_string(),
            country: zh.clone(),
            country_code: code,
            flag,
            region: String::new(),
            city: String::new(),
            isp: String::new(),
            source: "本地离线库".into(),
            detail: zh,
        };
    }

    IpGeoInfo {
        reachable: false,
        ip: ip.to_string(),
        flag: "🌐".into(),
        detail: "未知归属地".into(),
        ..Default::default()
    }
}

async fn fetch_domestic_ip(client: &reqwest::Client) -> IpGeoInfo {
    let f_ipip = async {
        let resp = client.get("https://myip.ipip.net/json").send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let v = resp.json::<Value>().await.ok()?;
        let data = v.get("data")?;
        let ip = data.get("ip").and_then(|x| x.as_str())?.trim();
        if ip.is_empty() {
            return None;
        }
        let locs: Vec<&str> = data
            .get("location")
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(|i| i.as_str()).collect())
            .unwrap_or_default();
        let country = locs.first().copied().unwrap_or("中国");
        let region = locs.get(1).copied().unwrap_or("");
        let city = locs.get(2).copied().unwrap_or("");
        let isp = locs.get(4).copied().unwrap_or("");
        Some(IpGeoInfo {
            reachable: true,
            ip: ip.to_string(),
            country: country.to_string(),
            country_code: if country.contains("中国") {
                "CN".into()
            } else {
                "".into()
            },
            flag: if country.contains("中国") {
                "🇨🇳".into()
            } else {
                "🌐".into()
            },
            region: region.to_string(),
            city: city.to_string(),
            isp: isp.to_string(),
            source: "IPIP 国内直连".into(),
            detail: format_geo_summary(country, region, city, isp),
        })
    };

    let f_ua = async {
        let resp = client
            .get("https://ip.useragentinfo.com/json")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let v = resp.json::<Value>().await.ok()?;
        let ip = v.get("ip").and_then(|x| x.as_str())?.trim();
        if ip.is_empty() {
            return None;
        }
        let country = v.get("country").and_then(|x| x.as_str()).unwrap_or("中国");
        let province = v.get("province").and_then(|x| x.as_str()).unwrap_or("");
        let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("");
        let isp = v.get("isp").and_then(|x| x.as_str()).unwrap_or("");
        let code = v.get("short_name").and_then(|x| x.as_str()).unwrap_or("CN");
        Some(IpGeoInfo {
            reachable: true,
            ip: ip.to_string(),
            country: country.to_string(),
            country_code: code.to_uppercase(),
            flag: country_code_to_flag(code),
            region: province.to_string(),
            city: city.to_string(),
            isp: isp.to_string(),
            source: "国内直连探测".into(),
            detail: format_geo_summary(country, province, city, isp),
        })
    };

    let (r_ipip, r_ua) = tokio::join!(f_ipip, f_ua);
    if let Some(info) = r_ipip.or(r_ua) {
        return info;
    }

    IpGeoInfo {
        reachable: false,
        detail: "暂未能获取国内直连出口地址（可能当前由外部虚拟网卡接管或网络超时）".into(),
        ..Default::default()
    }
}

async fn fetch_effective_geo_ip(client: &reqwest::Client) -> IpGeoInfo {
    let f_ipwho = async {
        let resp = client.get("https://ipwho.is/?lang=zh-CN").send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let v = resp.json::<Value>().await.ok()?;
        let ok = v.get("success").and_then(|x| x.as_bool()).unwrap_or(true);
        let ip = v.get("ip").and_then(|x| x.as_str())?.trim();
        if !ok || ip.is_empty() {
            return None;
        }
        let country = v.get("country").and_then(|x| x.as_str()).unwrap_or("");
        let code = v.get("country_code").and_then(|x| x.as_str()).unwrap_or("");
        let region = v.get("region").and_then(|x| x.as_str()).unwrap_or("");
        let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("");
        let isp = v
            .get("connection")
            .and_then(|c| c.get("isp").or_else(|| c.get("org")))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        Some(IpGeoInfo {
            reachable: true,
            ip: ip.to_string(),
            country: country.to_string(),
            country_code: code.to_uppercase(),
            flag: country_code_to_flag(code),
            region: region.to_string(),
            city: city.to_string(),
            isp: isp.to_string(),
            source: "ipwho.is".into(),
            detail: format_geo_summary(country, region, city, isp),
        })
    };

    let f_ipsb = async {
        let resp = client.get("https://api.ip.sb/geoip").send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let v = resp.json::<Value>().await.ok()?;
        let ip = v.get("ip").and_then(|x| x.as_str())?.trim();
        if ip.is_empty() {
            return None;
        }
        let country = v.get("country").and_then(|x| x.as_str()).unwrap_or("");
        let code = v.get("country_code").and_then(|x| x.as_str()).unwrap_or("");
        let region = v.get("region").and_then(|x| x.as_str()).unwrap_or("");
        let city = v.get("city").and_then(|x| x.as_str()).unwrap_or("");
        let isp = v
            .get("isp")
            .or_else(|| v.get("organization"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        Some(IpGeoInfo {
            reachable: true,
            ip: ip.to_string(),
            country: country.to_string(),
            country_code: code.to_uppercase(),
            flag: country_code_to_flag(code),
            region: region.to_string(),
            city: city.to_string(),
            isp: isp.to_string(),
            source: "ip.sb".into(),
            detail: format_geo_summary(country, region, city, isp),
        })
    };

    let (r_who, r_sb) = tokio::join!(f_ipwho, f_ipsb);
    if let Some(info) = r_who.or(r_sb) {
        return info;
    }

    IpGeoInfo {
        reachable: false,
        detail: "当前出口暂不可达，请确认网络或代理连接正常后重试".into(),
        ..Default::default()
    }
}

#[derive(Default)]
struct SiteTrace {
    ip: Option<String>,
    country: Option<String>,
    response_ms: Option<u64>,
}

fn parse_site_trace(text: &str, elapsed: Duration) -> SiteTrace {
    let field = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)).map(str::trim);
    let Some(ip) = field("ip=").and_then(|v| v.parse::<IpAddr>().ok()) else {
        return SiteTrace::default();
    };
    SiteTrace {
        ip: Some(ip.to_string()),
        country: field("loc=").map(str::to_uppercase),
        response_ms: Some(elapsed.as_millis() as u64),
    }
}

#[cfg(test)]
#[test]
fn latency_requires_a_valid_trace_and_preserves_measured_time() {
    let elapsed = Duration::from_millis(137);
    assert_eq!(parse_site_trace("ip=2001:db8::1\nloc=SG", elapsed).response_ms, Some(137));
    assert_eq!(parse_site_trace("ip=bad\nloc=SG", elapsed).response_ms, None);
    assert_eq!(parse_site_trace("<html>login</html>", elapsed).response_ms, None);
}

async fn fetch_cloudflare_trace(client: &reqwest::Client) -> SiteTrace {
    fetch_site_trace(client, "https://www.cloudflare.com/cdn-cgi/trace").await
}

async fn fetch_site_trace(client: &reqwest::Client, url: &str) -> SiteTrace {
    let started = std::time::Instant::now();
    if let Ok(resp) = client
        .get(url)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(text) = resp.text().await {
                return parse_site_trace(&text, started.elapsed());
            }
        }
    }
    SiteTrace::default()
}

#[cfg(test)]
#[tokio::test]
async fn response_timing_reuses_one_request_per_route_on_success_and_failure() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/trace", server.local_addr().unwrap());
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(2)).build().unwrap();
    let ((), (success, failure)) = tokio::join!(async {
        for status in ["200 OK", "503 Service Unavailable"] {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut request = [0; 1024];
            let n = socket.read(&mut request).await.unwrap();
            assert!(request[..n].starts_with(b"GET /trace "));
            tokio::time::sleep(Duration::from_millis(25)).await;
            let body = "ip=192.0.2.1\nloc=SG";
            let response = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    }, async {
        (fetch_site_trace(&client, &url).await, fetch_site_trace(&client, &url).await)
    });
    assert!(success.response_ms.is_some_and(|ms| ms >= 25));
    assert_eq!(failure.response_ms, None);
    assert!(tokio::time::timeout(Duration::from_millis(30), server.accept()).await.is_err());
}

async fn fetch_dns_exit(client: &reqwest::Client) -> Option<(String, String)> {
    let nonce: u32 = rand::random();
    let url = format!("https://{}.edns.ip-api.com/json", nonce);
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().await.ok()?;
    let dns = v.get("dns")?;
    let ip = dns.get("ip").and_then(|x| x.as_str())?.trim().to_string();
    let geo = dns
        .get("geo")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some((ip, geo))
}

fn evaluate_dns_leak(
    raw: Option<(String, String)>,
    effective_ip: &IpGeoInfo,
    proxy_active: bool,
) -> DnsLeakInfo {
    let Some((resolver_ip, resolver_location)) = raw else {
        return DnsLeakInfo {
            checked: false,
            resolver_ip: String::new(),
            resolver_location: String::new(),
            status: "unknown".into(),
            summary: "暂未获取到远程域名解析出口信息".into(),
        };
    };

    let loc_lower = resolver_location.to_lowercase();
    let dns_in_china = loc_lower.contains("china") || loc_lower.contains("中国");
    let exit_overseas = effective_ip.reachable
        && !effective_ip.country_code.is_empty()
        && effective_ip.country_code != "CN";

    if proxy_active && exit_overseas && dns_in_china {
        DnsLeakInfo {
            checked: true,
            resolver_ip,
            resolver_location: resolver_location.clone(),
            status: "warning".into(),
            summary: format!(
                "当前网页出口在海外，但域名解析出口位于国内（{}）",
                resolver_location
            ),
        }
    } else {
        DnsLeakInfo {
            checked: true,
            resolver_ip,
            resolver_location: resolver_location.clone(),
            status: "safe".into(),
            summary: format!(
                "域名解析出口正常：{}",
                if resolver_location.is_empty() {
                    "与当前出口一致"
                } else {
                    &resolver_location
                }
            ),
        }
    }
}

fn format_geo_summary(country: &str, region: &str, city: &str, isp: &str) -> String {
    let mut parts = Vec::new();
    for s in [country, region, city] {
        let t = s.trim();
        if !t.is_empty() && !parts.iter().any(|p: &String| p == t) {
            parts.push(t.to_string());
        }
    }
    let loc = parts.join(" ");
    if !isp.trim().is_empty() {
        format!("{} · {}", loc, isp.trim())
    } else if !loc.is_empty() {
        loc
    } else {
        "已识别位置".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proxy_port_and_flags() {
        for (server, expected) in [
            ("127.0.0.1:10808", Some("http://127.0.0.1:10808")),
            ("192.0.2.20:8080", Some("http://192.0.2.20:8080")),
            ("http=one:8000;https=two:8443", Some("http://two:8443")),
            ("HTTPS=https://[2001:db8::1]:443;http=other:80", Some("https://[2001:db8::1]:443")),
            ("socks=socks5://proxy.lan:1080", Some("socks5://proxy.lan:1080")),
            ("http=only:80", None), ("", None),
        ] {
            assert_eq!(https_probe_proxy(server).as_deref(), expected);
        }
        assert_eq!(local_probe_port("http://127.0.0.1:8080"), Some(8080));
        assert_eq!(local_probe_port("http://192.0.2.20:8080"), None);
        assert_eq!(country_code_to_flag("JP"), "🇯🇵");
        assert_eq!(country_code_to_flag("US"), "🇺🇸");
        assert_eq!(country_code_to_flag("CN"), "🇨🇳");
    }
}
