use std::collections::HashMap;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Semaphore;

use crate::models::GatewayMode;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 挑选一个本机 127.0.0.1 可用的控制端口（不暴露至局域网或公网）
pub fn pick_free_loopback_port(preferred: u16) -> u16 {
    if TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

/// 生成 32 位随机控制密钥，保障本地 API 调用安全
pub fn generate_controller_secret() -> String {
    let mut rng = rand::thread_rng();
    let bytes: [u8; 16] = rng.gen();
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// mihomo /version 返回结构
#[derive(Debug, Deserialize)]
pub struct MihomoVersion {
    pub version: String,
}

/// mihomo /proxies 单节点信息
#[derive(Debug, Deserialize)]
pub struct RawProxyInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "type")]
    pub proxy_type: String,
    #[serde(default)]
    pub now: Option<String>,
    #[serde(default)]
    pub all: Option<Vec<String>>,
    #[serde(default)]
    pub alive: Option<bool>,
    #[serde(default)]
    pub history: Vec<RawDelayHistory>,
}

#[derive(Debug, Deserialize)]
pub struct RawDelayHistory {
    #[serde(default)]
    pub delay: u32,
}

#[derive(Debug, Deserialize)]
pub struct RawProxiesResponse {
    pub proxies: HashMap<String, RawProxyInfo>,
}

/// mihomo /connections 响应结构
#[derive(Debug, Deserialize)]
pub struct RawConnectionsResponse {
    #[serde(default, rename = "downloadTotal")]
    pub download_total: u64,
    #[serde(default, rename = "uploadTotal")]
    pub upload_total: u64,
    #[serde(default)]
    pub connections: Option<Vec<RawConnectionItem>>,
}

#[derive(Debug, Deserialize)]
pub struct RawConnectionItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub upload: u64,
    #[serde(default)]
    pub download: u64,
    #[serde(default)]
    pub chains: Vec<String>,
    #[serde(default)]
    pub rule: String,
    #[serde(default, rename = "rulePayload")]
    pub rule_payload: String,
    #[serde(default)]
    pub metadata: RawConnectionMetadata,
}

#[derive(Debug, Default, Deserialize)]
pub struct RawConnectionMetadata {
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub process: String,
    #[serde(default, rename = "processPath")]
    pub process_path: String,
    #[serde(default, rename = "destinationIP")]
    pub destination_ip: String,
    #[serde(default, rename = "sourceIP")]
    pub source_ip: String,
}

impl RawConnectionItem {
    pub fn process_name(&self) -> String {
        let process_rule = self.rule.eq_ignore_ascii_case("ProcessName")
            || self.rule.eq_ignore_ascii_case("ProcessPath");
        let name = [&self.metadata.process, &self.metadata.process_path].into_iter()
            .find(|v| !v.is_empty()).map(String::as_str)
            .or_else(|| process_rule.then_some(self.rule_payload.as_str())).unwrap_or("");
        name.rsplit(['/', '\\']).next().unwrap_or("").to_lowercase()
    }
}

/// mihomo 子进程与本地 REST API 控制器
pub struct MihomoController {
    pub controller_port: u16,
    pub secret: String,
    child: Option<Child>,
    http: reqwest::Client,
}

impl MihomoController {
    pub fn new() -> Self {
        let controller_port = pick_free_loopback_port(19090);
        let secret = generate_controller_secret();
        // 严禁走系统代理，始终直连 127.0.0.1 控制端口
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(6))
            .build()
            .expect("初始化本地核心通信客户端失败");

        Self {
            controller_port,
            secret,
            child: None,
            http,
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.controller_port)
    }

    pub fn ws_traffic_url(&self) -> String {
        format!(
            "ws://127.0.0.1:{}/traffic?token={}",
            self.controller_port, self.secret
        )
    }

    pub fn http_client(&self) -> reqwest::Client {
        self.http.clone()
    }

    /// 启动内嵌 mihomo.exe 子进程（无黑框窗口）
    pub fn spawn_process(
        &mut self,
        mihomo_bin: &Path,
        runtime_dir: &Path,
        runtime_yaml: &Path,
    ) -> Result<()> {
        self.stop_process();

        if !mihomo_bin.exists() {
            return Err(anyhow!(
                "未找到内置加速核心文件，请重新安装或检查程序目录完整性"
            ));
        }

        let mut cmd = Command::new(mihomo_bin);
        cmd.arg("-d")
            .arg(runtime_dir)
            .arg("-f")
            .arg(runtime_yaml)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let child = cmd
            .spawn()
            .context("启动内置加速核心进程失败")?;
        self.child = Some(child);
        Ok(())
    }

    /// 检查子进程是否仍在存活运行
    pub fn is_alive(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) | Err(_) => {
                    self.child = None;
                    false
                }
            }
        } else {
            false
        }
    }

    /// 彻底停止并回收子进程
    pub fn stop_process(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for MihomoController {
    fn drop(&mut self) {
        self.stop_process();
    }
}

/// 轻量异步 API 客户端（可脱离锁安全并发请求 127.0.0.1 控制面）
#[derive(Clone)]
pub struct MihomoApiClient {
    base_url: String,
    secret: String,
    http: reqwest::Client,
}

impl MihomoApiClient {
    pub fn new(base_url: String, secret: String, http: reqwest::Client) -> Self {
        Self {
            base_url,
            secret,
            http,
        }
    }

    fn auth_header(&self) -> String {
        format!("Bearer {}", self.secret)
    }

    /// 等待核心控制端口就绪，返回内核版本号
    pub async fn wait_until_ready(&self, max_wait: Duration) -> Result<String> {
        let deadline = tokio::time::Instant::now() + max_wait;
        loop {
            if let Ok(ver) = self.get_version().await {
                return Ok(ver);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(anyhow!("加速核心启动超时，请点击「网络急救」后重试"));
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
    }

    pub async fn get_version(&self) -> Result<String> {
        let resp = self
            .http
            .get(format!("{}/version", self.base_url))
            .header("Authorization", self.auth_header())
            .timeout(Duration::from_secs(2))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(anyhow!("获取核心版本失败"));
        }
        let parsed: MihomoVersion = resp.json().await?;
        Ok(parsed.version)
    }

    /// 热重载运行期配置文件（不中断子进程）
    pub async fn reload_config(&self, runtime_yaml: &Path, force: bool) -> Result<()> {
        let resp = self
            .http
            .put(format!("{}/configs?force={force}", self.base_url))
            .header("Authorization", self.auth_header())
            .json(&json!({ "path": runtime_yaml.to_string_lossy() }))
            .send()
            .await
            .context("通知核心热重载配置失败")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            log::warn!("mihomo 热重载返回 {}: {}", status, text);
            return Err(anyhow!("核心应用新配置失败，已保留原状态"));
        }
        Ok(())
    }

    /// 实时切换智能分流 / 全部加速 / 暂停直连模式
    pub async fn patch_mode(&self, mode: GatewayMode) -> Result<()> {
        let resp = self
            .http
            .patch(format!("{}/configs", self.base_url))
            .header("Authorization", self.auth_header())
            .json(&json!({ "mode": mode.to_mihomo_mode() }))
            .send()
            .await
            .context("切换加速模式失败")?;
        if !resp.status().is_success() {
            return Err(anyhow!("切换加速模式未成功，请稍后重试"));
        }
        Ok(())
    }

    pub async fn get_proxies(&self) -> Result<RawProxiesResponse> {
        let resp = self
            .http
            .get(format!("{}/proxies", self.base_url))
            .header("Authorization", self.auth_header())
            .send()
            .await
            .context("读取线路列表失败")?;
        if !resp.status().is_success() {
            return Err(anyhow!("读取线路列表失败"));
        }
        Ok(resp.json().await?)
    }

    pub async fn select_proxy(&self, group: &str, node: &str) -> Result<()> {
        let encoded_group = url_path_encode(group);
        let resp = self
            .http
            .put(format!("{}/proxies/{}", self.base_url, encoded_group))
            .header("Authorization", self.auth_header())
            .json(&json!({ "name": node }))
            .send()
            .await
            .context("切换线路失败")?;
        if !resp.status().is_success() {
            return Err(anyhow!("无法切换到所选线路，请确认线路名称有效"));
        }
        Ok(())
    }

    pub async fn test_node_delay(&self, node: &str, timeout_ms: u32) -> Option<u32> {
        let encoded = url_path_encode(node);
        let url = format!(
            "{}/proxies/{}/delay?url=http%3A%2F%2Fwww.gstatic.com%2Fgenerate_204&timeout={}",
            self.base_url, encoded, timeout_ms
        );
        let resp = self
            .http
            .get(url)
            .header("Authorization", self.auth_header())
            .timeout(Duration::from_millis((timeout_ms + 1500) as u64))
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            return None;
        }
        let body: Value = resp.json().await.ok()?;
        body.get("delay")
            .and_then(|v| v.as_u64())
            .map(|d| d as u32)
            .filter(|&d| d > 0)
    }

    /// 并发测速所有线路（受控并发上限 12，避免冲击家用路由器）
    pub async fn test_all_delays(&self, node_names: Vec<String>) -> HashMap<String, Option<u32>> {
        let sem = Arc::new(Semaphore::new(12));
        let mut handles = Vec::with_capacity(node_names.len());
        for name in node_names {
            let api = self.clone();
            let permit_sem = sem.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit_sem.acquire_owned().await.ok();
                let delay = api.test_node_delay(&name, 3500).await;
                (name, delay)
            }));
        }

        let mut results = HashMap::new();
        for h in handles {
            if let Ok((name, delay)) = h.await {
                results.insert(name, delay);
            }
        }
        results
    }

    pub async fn get_connections(&self) -> Result<RawConnectionsResponse> {
        let resp = self
            .http
            .get(format!("{}/connections", self.base_url))
            .header("Authorization", self.auth_header())
            .timeout(Duration::from_secs(2))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(anyhow!("获取实时连接快照失败"));
        }
        Ok(resp.json().await?)
    }

    pub async fn reconnect_changed_apps(&self, changed: Option<&std::collections::HashSet<String>>, patterns: &[String]) -> Result<()> {
        use futures_util::{stream, StreamExt, TryStreamExt};
        let Some(names) = changed else { self.close_all_connections().await; return Ok(()); };
        if names.is_empty() && patterns.is_empty() { return Ok(()); }
        let paths = regex::RegexSet::new(patterns)?;
        let connections = self.get_connections().await?.connections.unwrap_or_default();
        stream::iter(connections.into_iter().filter(|c| names.contains(&c.process_name()) || paths.is_match(&c.metadata.process_path)))
            .map(|c| async move {
                let response = self.http.delete(format!("{}/connections/{}", self.base_url, url_path_encode(&c.id)))
                    .header("Authorization", self.auth_header()).timeout(Duration::from_secs(2)).send().await?;
                if response.status() != reqwest::StatusCode::NOT_FOUND { response.error_for_status()?; }
                Ok::<(), anyhow::Error>(())
            }).buffer_unordered(8).try_collect::<Vec<_>>().await?;
        Ok(())
    }

    pub async fn close_all_connections(&self) {
        let _ = self
            .http
            .delete(format!("{}/connections", self.base_url))
            .header("Authorization", self.auth_header())
            .timeout(Duration::from_secs(2))
            .send()
            .await;
    }
}

fn url_path_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use crate::config::synthesizer::{
        ensure_geo_files, synthesize_runtime_yaml, validate_and_commit_runtime_config,
        SynthesisParams,
    };

    /// 纯 127.0.0.1 本地闭环验证：真实启动 mihomo.exe -> 读版本 -> 切换模式 -> 切换线路 -> 热重载 -> 干净退出
    /// 绝不修改 Windows 系统代理、注册表或本机网络配置
    #[tokio::test]
    async fn test_mihomo_process_lifecycle_and_hot_reload_loopback_only() {
        let resources_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
        let mihomo_bin = resources_dir.join("mihomo.exe");
        if !mihomo_bin.exists() {
            return;
        }

        let runtime_dir =
            std::env::temp_dir().join(format!("wingate_core_test_{}", uuid::Uuid::new_v4()));
        ensure_geo_files(&resources_dir, &runtime_dir).unwrap();

        let ctrl_port = pick_free_loopback_port(29090);
        let mixed_port = pick_free_loopback_port(27897);
        let secret = generate_controller_secret();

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

        let params = SynthesisParams {
            mixed_port,
            mode: GatewayMode::Smart,
            controller_port: ctrl_port,
            controller_secret: secret.clone(),
            personal_rules: vec![],
            family_routes: Default::default(),
            force_tun: false,
            physical_interface: None,
            dns_port: 1053,
            direct_whitelist_processes: vec![],
            direct_whitelist_path_rules: vec![],
            bypass_wechat_dns: false,
            bypass_qq_dns: false,
        };
        let has_geosite = runtime_dir.join("geosite.dat").exists();
        let (yaml, meta) = synthesize_runtime_yaml(Some(raw_sub), &params, has_geosite).unwrap();
        let runtime_yaml =
            validate_and_commit_runtime_config(&mihomo_bin, &runtime_dir, &yaml).unwrap();

        let mut ctrl = MihomoController::new();
        ctrl.controller_port = ctrl_port;
        ctrl.secret = secret.clone();
        ctrl.spawn_process(&mihomo_bin, &runtime_dir, &runtime_yaml)
            .unwrap();

        let api = MihomoApiClient::new(ctrl.base_url(), ctrl.secret.clone(), ctrl.http_client());
        let ver = api.wait_until_ready(Duration::from_secs(5)).await.unwrap();
        assert!(!ver.is_empty());
        assert!(ctrl.is_alive());

        // 切换模式：智能分流 -> 全部加速 -> 智能分流
        api.patch_mode(GatewayMode::Global).await.unwrap();
        api.patch_mode(GatewayMode::Smart).await.unwrap();

        // 查询并切换地区线路
        let proxies = api.get_proxies().await.unwrap();
        assert!(proxies.proxies.contains_key(&meta.primary_group));
        api.select_proxy(&meta.primary_group, "新加坡看剧 02")
            .await
            .unwrap();
        let updated = api.get_proxies().await.unwrap();
        assert_eq!(
            updated
                .proxies
                .get(&meta.primary_group)
                .and_then(|g| g.now.as_deref()),
            Some("新加坡看剧 02")
        );

        // 热重载验证
        api.reload_config(&runtime_yaml, true).await.unwrap();

        // 干净停止并确认进程退出
        ctrl.stop_process();
        assert!(!ctrl.is_alive());

        let _ = std::fs::remove_dir_all(&runtime_dir);
    }
}
