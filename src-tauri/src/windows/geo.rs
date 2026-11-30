use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, RwLock};

use maxminddb::{geoip2, Reader};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 离线本地 GeoIP 查询器（加载随包分发的 country.mmdb，单次查询 < 1 微秒，零网络请求）
#[derive(Default)]
pub struct OfflineGeoReader {
    reader: Option<Reader<Vec<u8>>>,
}

impl OfflineGeoReader {
    pub fn empty() -> Self {
        Self { reader: None }
    }

    pub fn load_from_paths(paths: &[&Path]) -> Self {
        for p in paths {
            if p.exists() {
                if let Ok(r) = Reader::open_readfile(p) {
                    return Self { reader: Some(r) };
                }
            }
        }
        Self { reader: None }
    }

    /// 返回 (国家代码, 中文国家/地区名, 国旗)
    pub fn lookup(&self, ip: IpAddr) -> (String, String, String) {
        if let IpAddr::V4(v4) = ip {
            if v4.is_loopback() {
                return ("LOCAL".into(), "本机回环".into(), "🔄".into());
            }
            if v4.is_private() || v4.is_link_local() {
                return ("LAN".into(), "局域网内网".into(), "🏠".into());
            }
        }

        if let Some(reader) = &self.reader {
            if let Ok(country) = reader.lookup::<geoip2::Country>(ip) {
                if let Some(code) = country.country.and_then(|c| c.iso_code) {
                    let upper = code.to_uppercase();
                    return (
                        upper.clone(),
                        country_code_to_zh(&upper).to_string(),
                        country_code_to_flag(&upper),
                    );
                }
            }
        }

        (String::new(), "公网地址".into(), "🌐".into())
    }
}

/// Windows 系统 DNS 缓存反查表（异步定时同步 `ipconfig /displaydns`，把裸 IP 精准还原为真实访问域名）
#[derive(Clone, Default)]
pub struct DnsCacheIndex {
    inner: Arc<RwLock<HashMap<Ipv4Addr, String>>>,
}

impl DnsCacheIndex {
    pub fn new() -> Self {
        let mut init = HashMap::new();
        // 预置常见公共基础服务 IP，开机首秒即可识别
        init.insert(Ipv4Addr::new(1, 1, 1, 1), "one.one.one.one".into());
        init.insert(Ipv4Addr::new(1, 0, 0, 1), "one.one.one.one".into());
        init.insert(Ipv4Addr::new(8, 8, 8, 8), "dns.google".into());
        init.insert(Ipv4Addr::new(8, 8, 4, 4), "dns.google".into());
        init.insert(Ipv4Addr::new(223, 5, 5, 5), "alidns.com".into());
        init.insert(Ipv4Addr::new(223, 6, 6, 6), "alidns.com".into());
        init.insert(Ipv4Addr::new(119, 29, 29, 29), "dnspod.cn".into());
        init.insert(Ipv4Addr::new(114, 114, 114, 114), "114dns.com".into());
        Self {
            inner: Arc::new(RwLock::new(init)),
        }
    }

    pub fn lookup(&self, ip: Ipv4Addr) -> Option<String> {
        self.inner.read().ok()?.get(&ip).cloned()
    }

    pub fn insert(&self, ip: Ipv4Addr, domain: String) {
        if let Ok(mut map) = self.inner.write() {
            if map.len() > 3000 {
                map.clear();
            }
            map.insert(ip, domain);
        }
    }

    /// 静默读取 Windows 系统 DNS 缓存，解析全部 IPv4 -> 原始查询域名映射
    #[cfg(windows)]
    pub fn refresh_from_windows_cache(&self) {
        let output = Command::new("ipconfig")
            .arg("/displaydns")
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let Ok(out) = output else { return };
        if !out.status.success() {
            return;
        }
        // 兼容 UTF-8 与常见中文 GBK 控制台输出（域名与 IPv4 均为纯 ASCII，lossy 解码不会损失域名与 IP）
        let text = String::from_utf8_lossy(&out.stdout);
        let parsed = parse_displaydns_output(&text);
        if parsed.is_empty() {
            return;
        }

        if let Ok(mut map) = self.inner.write() {
            if map.len() > 3000 {
                map.clear();
            }
            for (ip, domain) in parsed {
                map.insert(ip, domain);
            }
        }
    }

    #[cfg(not(windows))]
    pub fn refresh_from_windows_cache(&self) {}
}

/// 语言无关解析 `ipconfig /displaydns`：
/// 利用分隔线 `----` 定位每个缓存块顶部用户实际请求的域名，并将块内所有 IPv4 A 记录映射回该原始域名
pub fn parse_displaydns_output(text: &str) -> Vec<(Ipv4Addr, String)> {
    let mut results = Vec::new();
    let mut prev_non_empty = String::new();
    let mut current_domain: Option<String> = None;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.len() >= 10 && trimmed.chars().all(|c| c == '-') {
            let candidate = prev_non_empty.trim().to_lowercase();
            if is_valid_domain_token(&candidate) {
                current_domain = Some(candidate);
            } else {
                current_domain = None;
            }
            prev_non_empty.clear();
            continue;
        }

        if let Some(domain) = &current_domain {
            if let Some((_, rhs)) = trimmed.split_once(':') {
                let val = rhs.trim();
                if let Ok(ip) = val.parse::<Ipv4Addr>() {
                    if !ip.is_loopback() && !ip.is_unspecified() {
                        results.push((ip, domain.clone()));
                    }
                }
            }
        }

        prev_non_empty = trimmed.to_string();
    }

    results
}

fn is_valid_domain_token(s: &str) -> bool {
    !s.is_empty()
        && s.contains('.')
        && !s.contains(' ')
        && !s.contains(':')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
        && s.parse::<Ipv4Addr>().is_err()
}

pub fn country_code_to_flag(code: &str) -> String {
    let upper = code.trim().to_uppercase();
    if upper.len() != 2 || !upper.chars().all(|c| c.is_ascii_uppercase()) {
        return "🌐".into();
    }
    upper
        .chars()
        .filter_map(|c| char::from_u32(0x1F1E6 + (c as u32 - 'A' as u32)))
        .collect()
}

pub fn country_code_to_zh(code: &str) -> &'static str {
    match code {
        "CN" => "中国",
        "HK" => "中国香港",
        "TW" => "中国台湾",
        "MO" => "中国澳门",
        "JP" => "日本",
        "SG" => "新加坡",
        "US" => "美国",
        "KR" => "韩国",
        "GB" => "英国",
        "DE" => "德国",
        "FR" => "法国",
        "CA" => "加拿大",
        "AU" => "澳大利亚",
        "NL" => "荷兰",
        "IN" => "印度",
        "RU" => "俄罗斯",
        "TR" => "土耳其",
        "MY" => "马来西亚",
        "TH" => "泰国",
        "VN" => "越南",
        "PH" => "菲律宾",
        "ID" => "印度尼西亚",
        "IE" => "爱尔兰",
        "CH" => "瑞士",
        "SE" => "瑞典",
        "IT" => "意大利",
        "ES" => "西班牙",
        "BR" => "巴西",
        "AR" => "阿根廷",
        "AE" => "阿联酋",
        "NZ" => "新西兰",
        "FI" => "芬兰",
        "NO" => "挪威",
        "PL" => "波兰",
        _ => "海外地区",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_parse_displaydns_multilocale() {
        let sample = r#"
    www.youtube.com
    ----------------------------------------
    记录名称 . . . . . . . : www.youtube.com
    记录类型 . . . . . . . : 5
    生存时间 . . . . . . . : 120
    CNAME 记录 . . . . . . : youtube-ui.l.google.com

    记录名称 . . . . . . . : youtube-ui.l.google.com
    A (主机) 记录 . . . . : 142.250.199.78

    github.com
    ----------------------------------------
    Record Name . . . . . : github.com
    A (Host) Record . . . : 140.82.121.4
"#;
        let parsed = parse_displaydns_output(sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], (Ipv4Addr::new(142, 250, 199, 78), "www.youtube.com".into()));
        assert_eq!(parsed[1], (Ipv4Addr::new(140, 82, 121, 4), "github.com".into()));
    }

    #[test]
    fn test_offline_country_mmdb_lookup() {
        let mmdb = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("country.mmdb");
        let geo = OfflineGeoReader::load_from_paths(&[mmdb.as_path()]);
        let (code, zh, _) = geo.lookup(IpAddr::V4(Ipv4Addr::new(223, 5, 5, 5)));
        if mmdb.exists() {
            assert_eq!(code, "CN");
            assert_eq!(zh, "中国");
        }
        let (lan_code, _, _) = geo.lookup(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(lan_code, "LAN");
    }
}
