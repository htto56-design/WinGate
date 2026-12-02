use std::collections::HashSet;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use serde_yaml::{Mapping, Value};
use url::Url;

/// 从订阅 HTTP 响应头 Subscription-Userinfo 解析出的流量与到期信息
#[derive(Debug, Clone, Default)]
pub struct SubscriptionUserInfo {
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<i64>,
}

/// 远程订阅拉取结果
#[derive(Debug, Clone)]
pub struct FetchedSubscription {
    pub normalized_yaml: String,
    pub node_count: usize,
    pub user_info: SubscriptionUserInfo,
    pub suggested_name: Option<String>,
}

/// 解析 Subscription-Userinfo 响应头（例如: upload=123; download=456; total=1073741824; expire=1799999999）
pub fn parse_subscription_userinfo(header_val: &str) -> SubscriptionUserInfo {
    let mut info = SubscriptionUserInfo::default();
    for part in header_val.split(';') {
        let mut kv = part.trim().splitn(2, '=');
        let key = kv.next().unwrap_or("").trim().to_lowercase();
        let val = kv.next().unwrap_or("").trim();
        match key.as_str() {
            "upload" => info.upload = val.parse::<u64>().ok(),
            "download" => info.download = val.parse::<u64>().ok(),
            "total" => info.total = val.parse::<u64>().ok(),
            "expire" => info.expire = val.parse::<i64>().ok().filter(|&v| v > 0),
            _ => {}
        }
    }
    info
}

/// 尝试将订阅原文（标准 Mihomo YAML 或 Base64/明文节点链接列表）统一转换为标准 YAML
pub fn normalize_subscription_content(raw: &str) -> Result<(String, usize)> {
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return Err(anyhow!("订阅内容为空，请确认链接是否有效"));
    }

    // 1. 优先尝试按标准 YAML 解析
    if let Ok(doc) = serde_yaml::from_str::<Value>(trimmed) {
        if let Some(map) = doc.as_mapping() {
            let proxies_count = map
                .get(Value::String("proxies".into()))
                .and_then(|v| v.as_sequence())
                .map(|s| s.len())
                .unwrap_or(0);
            let has_providers = map
                .get(Value::String("proxy-providers".into()))
                .and_then(|v| v.as_mapping())
                .map(|m| !m.is_empty())
                .unwrap_or(false);

            if proxies_count > 0 || has_providers {
                return Ok((trimmed.to_string(), proxies_count));
            }
        }
    }

    // 2. 尝试 Base64 解码或明文分享链接解析（ss:// vmess:// vless:// trojan:// hysteria2://）
    let decoded_text = decode_base64_flex(trimmed).unwrap_or_else(|| trimmed.to_string());
    let proxies = parse_uri_lines(&decoded_text)?;
    if !proxies.is_empty() {
        let count = proxies.len();
        let mut root = Mapping::new();
        root.insert(Value::String("proxies".into()), Value::Sequence(proxies));
        let yaml = serde_yaml::to_string(&Value::Mapping(root))
            .context("转换订阅线路数据失败")?;
        return Ok((yaml, count));
    }

    Err(anyhow!(
        "无法识别该订阅链接的内容，请确认链接未过期且包含可用线路"
    ))
}

/// 统一解析用户粘贴或扫码得到的订阅输入：
/// 支持 http(s):// 订阅链接、sub://<base64> 扫码订阅链接，以及直接扫码得到的 ss/vmess/vless/trojan/hysteria2 节点链接
pub async fn fetch_or_parse_subscription_input(
    raw_input: &str,
    local_proxy_port: Option<u16>,
) -> Result<(FetchedSubscription, String)> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("请输入或扫描有效的订阅链接 / 节点二维码"));
    }

    // 1. 兼容 sub://<base64>#备注 扫码常见格式
    if let Some(rest) = trimmed.strip_prefix("sub://") {
        let (encoded, frag) = match rest.split_once('#') {
            Some((a, b)) => (a, Some(url_decode_lossy(b))),
            None => (rest, None),
        };
        let decoded_url = decode_base64_raw(encoded)
            .ok_or_else(|| anyhow!("无法解析该订阅二维码，请确认二维码内容完整"))?;
        let mut fetched = fetch_subscription_url(&decoded_url, local_proxy_port).await?;
        if fetched.suggested_name.is_none() {
            fetched.suggested_name = frag.filter(|s| !s.trim().is_empty());
        }
        return Ok((fetched, decoded_url.trim().to_string()));
    }

    // 2. 标准 http:// 或 https:// 远程订阅
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let fetched = fetch_subscription_url(trimmed, local_proxy_port).await?;
        return Ok((fetched, trimmed.to_string()));
    }

    // 3. 兼容直接扫码得到的单节点 / 多节点分享链接（ss:// vmess:// vless:// trojan:// hysteria2:// 等）
    let (normalized_yaml, node_count) = normalize_subscription_content(trimmed)?;
    let suggested_name = extract_first_node_name(&normalized_yaml)
        .unwrap_or_else(|| "扫码导入线路".to_string());

    Ok((
        FetchedSubscription {
            normalized_yaml,
            node_count,
            user_info: SubscriptionUserInfo::default(),
            suggested_name: Some(suggested_name),
        },
        "local://qr-import".to_string(),
    ))
}

fn extract_first_node_name(yaml: &str) -> Option<String> {
    let doc: Value = serde_yaml::from_str(yaml).ok()?;
    let seq = doc.as_mapping()?.get(Value::String("proxies".into()))?.as_sequence()?;
    seq.first()?
        .as_mapping()?
        .get(Value::String("name".into()))?
        .as_str()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 拉取远程订阅链接（支持先直连拉取，若加速正在运行且直连失败则自动经本地通道重试）
pub async fn fetch_subscription_url(
    url_str: &str,
    local_proxy_port: Option<u16>,
) -> Result<FetchedSubscription> {
    let parsed_url = Url::parse(url_str.trim())
        .map_err(|_| anyhow!("订阅链接格式不正确，请粘贴以 http:// 或 https:// 开头的完整链接"))?;
    if parsed_url.scheme() != "http" && parsed_url.scheme() != "https" {
        return Err(anyhow!("仅支持 http:// 或 https:// 订阅链接"));
    }

    let direct_client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(18))
        .user_agent("clash-verge/v2.2.3 mihomo/1.19")
        .build()
        .context("初始化订阅下载客户端失败")?;

    let resp = match direct_client.get(parsed_url.clone()).send().await {
        Ok(r) if r.status().is_success() => r,
        first_err => {
            if let Some(port) = local_proxy_port {
                let proxy_url = format!("http://127.0.0.1:{}", port);
                if let Ok(proxy) = reqwest::Proxy::all(&proxy_url) {
                    if let Ok(proxy_client) = reqwest::Client::builder()
                        .proxy(proxy)
                        .timeout(Duration::from_secs(18))
                        .user_agent("clash-verge/v2.2.3 mihomo/1.19")
                        .build()
                    {
                        proxy_client
                            .get(parsed_url.clone())
                            .send()
                            .await
                            .map_err(|_| {
                                anyhow!("无法连接到订阅地址，请检查网络或确认链接是否有效")
                            })?
                    } else {
                        return Err(anyhow!("无法连接到订阅地址，请检查网络后重试"));
                    }
                } else {
                    return Err(anyhow!("无法连接到订阅地址，请检查网络后重试"));
                }
            } else {
                match first_err {
                    Ok(r) => {
                        return Err(anyhow!(
                            "订阅服务器返回错误（状态码 {}），请检查链接是否有效",
                            r.status().as_u16()
                        ));
                    }
                    Err(_) => {
                        return Err(anyhow!("无法连接到订阅地址，请检查网络或确认链接是否正确"));
                    }
                }
            }
        }
    };

    if !resp.status().is_success() {
        return Err(anyhow!(
            "订阅服务器返回错误（状态码 {}），请确认订阅链接未失效",
            resp.status().as_u16()
        ));
    }

    let user_info = resp
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
        .map(parse_subscription_userinfo)
        .unwrap_or_default();

    let suggested_name = resp
        .headers()
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .and_then(extract_filename_from_disposition);

    let body = resp
        .text()
        .await
        .map_err(|_| anyhow!("读取订阅内容失败，请重试"))?;

    let (normalized_yaml, node_count) = normalize_subscription_content(&body)?;

    Ok(FetchedSubscription {
        normalized_yaml,
        node_count,
        user_info,
        suggested_name,
    })
}

fn extract_filename_from_disposition(header: &str) -> Option<String> {
    for part in header.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename*=").or_else(|| p.strip_prefix("FILENAME*=")) {
            let raw = rest.trim_matches('"');
            let cleaned = raw.split("''").last().unwrap_or(raw);
            let decoded = url_decode_lossy(cleaned);
            let name = decoded
                .trim_end_matches(".yaml")
                .trim_end_matches(".yml")
                .trim()
                .to_string();
            if !name.is_empty() {
                return Some(name);
            }
        } else if let Some(rest) = p.strip_prefix("filename=").or_else(|| p.strip_prefix("FILENAME=")) {
            let name = rest
                .trim_matches('"')
                .trim_end_matches(".yaml")
                .trim_end_matches(".yml")
                .trim()
                .to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn decode_base64_flex(input: &str) -> Option<String> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() < 12 {
        return None;
    }
    let engines = [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD];
    for eng in engines {
        if let Ok(bytes) = eng.decode(&cleaned) {
            if let Ok(s) = String::from_utf8(bytes) {
                if s.contains("://") {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn url_decode_lossy(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_uri_lines(text: &str) -> Result<Vec<Value>> {
    let mut vless_error = None;
    let mut result = Vec::new();
    let mut seen_names = HashSet::new();

    for (idx, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.is_empty() || !l.contains("://") {
            continue;
        }
        let parsed = if l.starts_with("ss://") {
            parse_ss_uri(l, idx + 1)
        } else if l.starts_with("trojan://") {
            parse_trojan_uri(l, idx + 1)
        } else if l.starts_with("vmess://") {
            parse_vmess_uri(l, idx + 1)
        } else if l.starts_with("vless://") {
            match parse_vless_uri(l, idx + 1) {
                Ok(node) => Some(node),
                Err(error) => {
                    vless_error = Some(error);
                    None
                }
            }
        } else if l.starts_with("hysteria2://") || l.starts_with("hy2://") {
            parse_hysteria2_uri(l, idx + 1)
        } else {
            None
        };

        if let Some(mut map) = parsed {
            let base_name = map
                .get(Value::String("name".into()))
                .and_then(|v| v.as_str())
                .unwrap_or("节点")
                .to_string();
            let mut unique = base_name.clone();
            let mut suffix = 2;
            while !seen_names.insert(unique.clone()) {
                unique = format!("{} {}", base_name, suffix);
                suffix += 1;
            }
            map.insert(Value::String("name".into()), Value::String(unique));
            result.push(Value::Mapping(map));
        }
    }
    if result.is_empty() {
        if let Some(error) = vless_error { return Err(error); }
    }
    Ok(result)
}

fn parse_ss_uri(uri: &str, idx: usize) -> Option<Mapping> {
    let rest = uri.strip_prefix("ss://")?;
    let (main_part, frag) = match rest.split_once('#') {
        Some((a, b)) => (a, url_decode_lossy(b)),
        None => (rest, format!("线路 {}", idx)),
    };
    let main_clean = main_part.split('?').next().unwrap_or(main_part);
    let (cipher, password, server, port) = if let Some((userinfo, hostport)) = main_clean.split_once('@') {
        let decoded_ui = decode_base64_raw(userinfo).unwrap_or_else(|| url_decode_lossy(userinfo));
        let (c, p) = decoded_ui.split_once(':')?;
        let (s, pt) = split_host_port(hostport)?;
        (c.to_string(), p.to_string(), s, pt)
    } else {
        let decoded = decode_base64_raw(main_clean)?;
        let (userinfo, hostport) = decoded.split_once('@')?;
        let (c, p) = userinfo.split_once(':')?;
        let (s, pt) = split_host_port(hostport)?;
        (c.to_string(), p.to_string(), s, pt)
    };

    let mut m = Mapping::new();
    m.insert("name".into(), Value::String(if frag.is_empty() { format!("线路 {}", idx) } else { frag }));
    m.insert("type".into(), Value::String("ss".into()));
    m.insert("server".into(), Value::String(server));
    m.insert("port".into(), Value::Number(port.into()));
    m.insert("cipher".into(), Value::String(cipher));
    m.insert("password".into(), Value::String(password));
    m.insert("udp".into(), Value::Bool(true));
    Some(m)
}

fn parse_trojan_uri(uri: &str, idx: usize) -> Option<Mapping> {
    let u = Url::parse(uri).ok()?;
    let host = u.host_str()?.to_string();
    let port = u.port().unwrap_or(443);
    let password = url_decode_lossy(u.username());
    if password.is_empty() {
        return None;
    }
    let name = u
        .fragment()
        .map(url_decode_lossy)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("线路 {}", idx));

    let mut m = Mapping::new();
    m.insert("name".into(), Value::String(name));
    m.insert("type".into(), Value::String("trojan".into()));
    m.insert("server".into(), Value::String(host));
    m.insert("port".into(), Value::Number(port.into()));
    m.insert("password".into(), Value::String(password));
    m.insert("udp".into(), Value::Bool(true));
    for (k, v) in u.query_pairs() {
        if k == "sni" && !v.is_empty() {
            m.insert("sni".into(), Value::String(v.into_owned()));
        } else if k == "allowInsecure" && (v == "1" || v == "true") {
            m.insert("skip-cert-verify".into(), Value::Bool(true));
        }
    }
    Some(m)
}

fn parse_vmess_uri(uri: &str, idx: usize) -> Option<Mapping> {
    let raw = uri.strip_prefix("vmess://")?;
    let decoded = decode_base64_raw(raw)?;
    let obj: serde_json::Value = serde_json::from_str(&decoded).ok()?;
    let server = obj.get("add")?.as_str()?.to_string();
    let port = obj
        .get("port")
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))? as u16;
    let uuid = obj.get("id")?.as_str()?.to_string();
    let name = obj
        .get("ps")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("线路 {}", idx));
    let aid = obj
        .get("aid")
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
        .unwrap_or(0);
    let net = obj.get("net").and_then(|v| v.as_str()).unwrap_or("tcp");
    let tls = obj.get("tls").and_then(|v| v.as_str()).unwrap_or("") == "tls";

    let mut m = Mapping::new();
    m.insert("name".into(), Value::String(name));
    m.insert("type".into(), Value::String("vmess".into()));
    m.insert("server".into(), Value::String(server));
    m.insert("port".into(), Value::Number(port.into()));
    m.insert("uuid".into(), Value::String(uuid));
    m.insert("alterId".into(), Value::Number(aid.into()));
    m.insert("cipher".into(), Value::String("auto".into()));
    m.insert("udp".into(), Value::Bool(true));
    if tls {
        m.insert("tls".into(), Value::Bool(true));
        if let Some(sni) = obj.get("sni").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            m.insert("servername".into(), Value::String(sni.to_string()));
        }
    }
    if net == "ws" {
        m.insert("network".into(), Value::String("ws".into()));
        let mut ws_opts = Mapping::new();
        if let Some(p) = obj.get("path").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            ws_opts.insert("path".into(), Value::String(p.to_string()));
        }
        if let Some(h) = obj.get("host").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            let mut headers = Mapping::new();
            headers.insert("Host".into(), Value::String(h.to_string()));
            ws_opts.insert("headers".into(), Value::Mapping(headers));
        }
        if !ws_opts.is_empty() {
            m.insert("ws-opts".into(), Value::Mapping(ws_opts));
        }
    }
    Some(m)
}

fn parse_vless_uri(uri: &str, idx: usize) -> Result<Mapping> {
    let u = Url::parse(uri).map_err(|_| anyhow!("VLESS 链接格式错误"))?;
    let host = u.host_str().context("VLESS 链接缺少服务器")?.to_string();
    let port = u.port().unwrap_or(443);
    let uuid = url_decode_lossy(u.username());
    if uuid.is_empty() {
        return Err(anyhow!("VLESS 链接缺少用户 ID"));
    }
    let name = u
        .fragment()
        .map(url_decode_lossy)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("线路 {}", idx));

    let mut m = Mapping::new();
    m.insert("name".into(), Value::String(name));
    m.insert("type".into(), Value::String("vless".into()));
    m.insert("server".into(), Value::String(host));
    m.insert("port".into(), Value::Number(port.into()));
    m.insert("uuid".into(), Value::String(uuid));
    m.insert("udp".into(), Value::Bool(true));
    let query: std::collections::HashMap<_, _> = u.query_pairs().collect();
    let get = |key: &str| query.get(key).map(|v| v.as_ref()).unwrap_or("");
    for (key, field) in [("sni", "servername"), ("fp", "client-fingerprint"), ("flow", "flow"), ("encryption", "encryption")] {
        if !get(key).is_empty() { m.insert(field.into(), get(key).into()); }
    }
    match get("security") {
        "" | "none" => {}
        "tls" | "reality" => {
            m.insert("tls".into(), true.into());
            if get("security") == "reality" {
                anyhow::ensure!(!get("pbk").is_empty(), "REALITY 节点缺少公钥，请重新复制完整的节点链接");
                let mut opts = Mapping::new();
                opts.insert("public-key".into(), get("pbk").into());
                opts.insert("support-x25519mlkem768".into(), true.into());
                if !get("sid").is_empty() { opts.insert("short-id".into(), get("sid").into()); }
                m.insert("reality-opts".into(), Value::Mapping(opts));
            }
            if !get("alpn").is_empty() {
                m.insert("alpn".into(), Value::Sequence(get("alpn").split(',').map(|s| s.trim().into()).collect()));
            }
        }
        _ => anyhow::bail!("暂不支持此 VLESS 安全协议，请导入兼容的 Mihomo YAML"),
    }
    match get("type") {
        "" | "raw" | "tcp" => {
            anyhow::ensure!(matches!(get("headerType"), "" | "none"), "暂不支持此 VLESS TCP 伪装，请导入兼容的 Mihomo YAML");
        }
        "grpc" => {
            anyhow::ensure!(matches!(get("mode"), "" | "gun"), "暂不支持此 gRPC 模式，请导入兼容的 Mihomo YAML");
            m.insert("network".into(), "grpc".into());
            let mut opts = Mapping::new();
            opts.insert("grpc-service-name".into(), get("serviceName").into());
            m.insert("grpc-opts".into(), Value::Mapping(opts));
        }
        "ws" => {
            m.insert("network".into(), "ws".into());
            let mut opts = Mapping::new();
            if !get("path").is_empty() { opts.insert("path".into(), get("path").into()); }
            if !get("host").is_empty() {
                let mut headers = Mapping::new();
                headers.insert("Host".into(), get("host").into());
                opts.insert("headers".into(), Value::Mapping(headers));
            }
            m.insert("ws-opts".into(), Value::Mapping(opts));
        }
        _ => anyhow::bail!("暂不支持此 VLESS 传输方式，请导入兼容的 Mihomo YAML"),
    }
    Ok(m)
}

fn parse_hysteria2_uri(uri: &str, idx: usize) -> Option<Mapping> {
    let normalized = uri.replace("hy2://", "hysteria2://");
    let u = Url::parse(&normalized).ok()?;
    let host = u.host_str()?.to_string();
    let port = u.port().unwrap_or(443);
    let password = url_decode_lossy(u.username());
    if password.is_empty() {
        return None;
    }
    let name = u
        .fragment()
        .map(url_decode_lossy)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("线路 {}", idx));

    let mut m = Mapping::new();
    m.insert("name".into(), Value::String(name));
    m.insert("type".into(), Value::String("hysteria2".into()));
    m.insert("server".into(), Value::String(host));
    m.insert("port".into(), Value::Number(port.into()));
    m.insert("password".into(), Value::String(password));
    for (k, v) in u.query_pairs() {
        if k == "sni" && !v.is_empty() {
            m.insert("sni".into(), Value::String(v.into_owned()));
        } else if k == "insecure" && (v == "1" || v == "true") {
            m.insert("skip-cert-verify".into(), Value::Bool(true));
        }
    }
    Some(m)
}

fn decode_base64_raw(input: &str) -> Option<String> {
    let cleaned: String = input.trim().chars().filter(|c| !c.is_whitespace()).collect();
    for eng in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
        if let Ok(bytes) = eng.decode(&cleaned) {
            if let Ok(s) = String::from_utf8(bytes) {
                return Some(s);
            }
        }
    }
    None
}

fn split_host_port(hostport: &str) -> Option<(String, u16)> {
    let (host, port_s) = hostport.rsplit_once(':')?;
    let port = port_s.trim().parse::<u16>().ok()?;
    Some((host.trim_matches(|c| c == '[' || c == ']').to_string(), port))
}

/// 根据线路名称自动推断所属国家/地区（用于按地区分组展示与国旗徽标）
pub fn infer_region(node_name: &str) -> (&'static str, &'static str, &'static str) {
    let upper = node_name.to_uppercase();
    let rules: &[(&[&str], &str, &str, &str)] = &[
        (&["香港", "HONG KONG", "HONGKONG", "🇭🇰", " HK", "HK-", "HK_", "HK0", "HK1", "HK2"], "HK", "中国香港", "🇭🇰"),
        (&["台湾", "台灣", "TAIWAN", "🇹🇼", " TW", "TW-", "TW_", "TW0", "TW1", "台北"], "TW", "中国台湾", "🇹🇼"),
        (&["日本", "JAPAN", "东京", "東京", "大阪", "TOKYO", "OSAKA", "🇯🇵", " JP", "JP-", "JP_", "JP0", "JP1"], "JP", "日本", "🇯🇵"),
        (&["新加坡", "狮城", "SINGAPORE", "🇸🇬", " SG", "SG-", "SG_", "SG0", "SG1"], "SG", "新加坡", "🇸🇬"),
        (&["美国", "美國", "UNITED STATES", "USA", "洛杉矶", "硅谷", "西雅图", "纽约", "圣何塞", "🇺🇸", " US", "US-", "US_", "US0", "US1"], "US", "美国", "🇺🇸"),
        (&["韩国", "韓國", "KOREA", "首尔", "首爾", "SEOUL", "🇰🇷", " KR", "KR-", "KR_"], "KR", "韩国", "🇰🇷"),
        (&["英国", "英國", "UNITED KINGDOM", "LONDON", "伦敦", "🇬🇧", " UK", "UK-", "GB"], "GB", "英国", "🇬🇧"),
        (&["德国", "德國", "GERMANY", "法兰克福", "FRANKFURT", "🇩🇪", " DE", "DE-"], "DE", "德国", "🇩🇪"),
        (&["法国", "法國", "FRANCE", "巴黎", "PARIS", "🇫🇷", " FR", "FR-"], "FR", "法国", "🇫🇷"),
        (&["加拿大", "CANADA", "多伦多", "温哥华", "🇨🇦", " CA", "CA-"], "CA", "加拿大", "🇨🇦"),
        (&["澳大利亚", "澳洲", "AUSTRALIA", "悉尼", "🇦🇺", " AU", "AU-"], "AU", "澳大利亚", "🇦🇺"),
        (&["荷兰", "荷蘭", "NETHERLANDS", "阿姆斯特丹", "🇳🇱", " NL", "NL-"], "NL", "荷兰", "🇳🇱"),
        (&["印度", "INDIA", "孟买", "🇮🇳", " IN", "IN-"], "IN", "印度", "🇮🇳"),
        (&["土耳其", "TURKEY", "🇹🇷", " TR", "TR-"], "TR", "土耳其", "🇹🇷"),
        (&["阿根廷", "ARGENTINA", "🇦🇷"], "AR", "阿根廷", "🇦🇷"),
        (&["俄罗斯", "俄羅斯", "RUSSIA", "🇷🇺"], "RU", "俄罗斯", "🇷🇺"),
        (&["马来西亚", "馬來西亞", "MALAYSIA", "🇲🇾"], "MY", "马来西亚", "🇲🇾"),
        (&["泰国", "泰國", "THAILAND", "🇹🇭"], "TH", "泰国", "🇹🇭"),
        (&["菲律宾", "菲律賓", "PHILIPPINES", "🇵🇭"], "PH", "菲律宾", "🇵🇭"),
        (&["越南", "VIETNAM", "🇻🇳"], "VN", "越南", "🇻🇳"),
    ];

    for &(keywords, code, zh, flag) in rules {
        for kw in keywords {
            if upper.contains(kw) || node_name.contains(kw) {
                return (code, zh, flag);
            }
        }
    }
    ("OTHER", "其他地区", "🌐")
}

/// 精简友好的协议标识
pub fn format_protocol_badge(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "ss" | "shadowsocks" => "SS".into(),
        "ssr" => "SSR".into(),
        "vmess" => "VMess".into(),
        "vless" => "VLESS".into(),
        "trojan" => "Trojan".into(),
        "hysteria" => "Hysteria".into(),
        "hysteria2" => "Hysteria2".into(),
        "tuic" => "TUIC".into(),
        "anytls" => "AnyTLS".into(),
        "wireguard" => "WG".into(),
        "socks5" => "SOCKS5".into(),
        "http" => "HTTP".into(),
        other if !other.is_empty() => other.to_uppercase(),
        _ => "标准".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vless_reality_grpc_keeps_handshake_parameters() {
        let uri = "vless://test@example.org:443?type=grpc&serviceName=a%2Fb&security=reality&sni=example.org&fp=chrome&pbk=testkey&sid=abcd";
        let (yaml, count) = normalize_subscription_content(uri).unwrap();
        let doc: Value = serde_yaml::from_str(&yaml).unwrap();
        let node = &doc["proxies"][0];
        assert_eq!(count, 1);
        assert_eq!(node["network"], "grpc");
        assert_eq!(node["grpc-opts"]["grpc-service-name"], "a/b");
        assert_eq!(node["reality-opts"]["public-key"], "testkey");
        assert_eq!(node["reality-opts"]["short-id"], "abcd");
        assert_eq!(node["reality-opts"]["support-x25519mlkem768"].as_bool(), Some(true));
        assert_eq!(node["client-fingerprint"], "chrome");
        assert!(normalize_subscription_content(&uri.replace("pbk=testkey", "pbk=")).is_err());
    }

    #[test]
    fn test_parse_userinfo_header() {
        let info = parse_subscription_userinfo(
            "upload=1073741824; download=2147483648; total=10737418240; expire=1893456000",
        );
        assert_eq!(info.upload, Some(1073741824));
        assert_eq!(info.download, Some(2147483648));
        assert_eq!(info.total, Some(10737418240));
        assert_eq!(info.expire, Some(1893456000));
    }

    #[test]
    fn test_normalize_base64_uri_subscription() {
        let uris = "ss://YWVzLTI1Ni1nY206cGFzc3dvcmQ=@1.2.3.4:8388#%E6%97%A5%E6%9C%AC%E9%AB%98%E9%80%9F01\ntrojan://secret123@5.6.7.8:443?sni=example.com#%E9%A6%99%E6%B8%AF01";
        let b64 = STANDARD.encode(uris);
        let (yaml, count) = normalize_subscription_content(&b64).unwrap();
        assert_eq!(count, 2);
        assert!(yaml.contains("日本高速01"));
        assert!(yaml.contains("香港01"));
    }

    #[test]
    fn test_infer_region() {
        assert_eq!(infer_region("日本高速 01").1, "日本");
        assert_eq!(infer_region("HK-IEPL-02").1, "中国香港");
        assert_eq!(infer_region("新加坡 流媒体").1, "新加坡");
        assert_eq!(infer_region("未知测试线").1, "其他地区");
    }

    #[tokio::test]
    async fn test_qr_direct_node_import() {
        let qr = "trojan://secret123@198.51.100.10:443?sni=example.com#%E6%97%A5%E6%9C%AC%E4%BA%8C%E7%BB%B4%E7%A0%8101";
        let (fetched, stored_url) = fetch_or_parse_subscription_input(qr, None).await.unwrap();
        assert_eq!(fetched.node_count, 1);
        assert_eq!(stored_url, "local://qr-import");
        assert_eq!(fetched.suggested_name.as_deref(), Some("日本二维码01"));
    }
}
