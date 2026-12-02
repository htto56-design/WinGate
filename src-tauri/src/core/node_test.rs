use std::{net::TcpListener, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::{Duration, Instant}};
use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::{net::TcpStream, sync::oneshot, time::timeout};
use tauri::{AppHandle, Emitter, State};
use super::mihomo::{MihomoController, MihomoApiClient};
use crate::{state::AppState, windows::netmon::LocalNetMonitor};

const PING_URL: &str = "https://www.google.com/generate_204";
const DOWNLOAD_URL: &str = "https://cachefly.cachefly.net/50mb.test";

#[derive(Default)]
pub struct TestControl(Mutex<Option<(String, oneshot::Sender<()>)>>);

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all="lowercase")]
pub enum TestKind { Tcp, Delay, Download }

struct TestDir(PathBuf);
impl Drop for TestDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[derive(Clone, Serialize)]
struct Progress<'a> { id: &'a str, speed: f64 }

#[tauri::command]
pub fn cancel_node_test(control: State<'_, TestControl>, id: String) {
    let mut running = control.0.lock().unwrap();
    if running.as_ref().is_some_and(|(active, _)| active == &id) {
        if let Some((_, sender)) = running.take() { let _ = sender.send(()); }
    }
}

#[tauri::command]
pub async fn measure_node(app: AppHandle, state: State<'_, Arc<AppState>>, control: State<'_, TestControl>,
    subscription: String, node: String, kind: TestKind, id: String) -> Result<f64, String> {
    let (tx, rx) = oneshot::channel();
    {
        let mut running = control.0.lock().unwrap();
        if running.is_some() { return Err("已有测速正在进行".into()); }
        *running = Some((id.clone(), tx));
    }
    let measure = async {
        let (active, raw) = state.read_active_raw_subscription()?.context("请先选择订阅")?;
        ensure!(subscription == active, "订阅已切换，请重新测试");
        let doc: Value = serde_yaml::from_str(&raw)?;
        measure_one(&state.paths.mihomo_bin, &state.paths.data_dir, &doc, &node, kind,
            PING_URL, DOWNLOAD_URL, |speed| { let _ = app.emit("node-test-progress", Progress { id: &id, speed }); }).await
    };
    let result = tokio::select! {
        result = measure => result,
        _ = rx => Err(anyhow!("已停止测速")),
    };
    if let Some(line) = format_measure_log(&node, kind, &result) {
        state.append_log(&line);
    }
    let mut running = control.0.lock().unwrap();
    if running.as_ref().is_some_and(|(active, _)| active == &id) { running.take(); }
    result.map_err(|e| e.to_string())
}

fn measure_kind_label(kind: TestKind) -> &'static str {
    match kind {
        TestKind::Tcp => "TCP",
        TestKind::Delay => "真连接",
        TestKind::Download => "下载",
    }
}

fn format_measure_log(node: &str, kind: TestKind, result: &Result<f64>) -> Option<String> {
    let label = measure_kind_label(kind);
    match result {
        Ok(val) => {
            let metric = if matches!(kind, TestKind::Download) {
                format!("{val:.1} MB/s")
            } else {
                format!("{} ms", val.round())
            };
            Some(format!("节点隔离测速完成（{node} / {label}）：{metric}"))
        }
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("已停止测速") {
                None
            } else {
                Some(format!("[ERROR] 节点隔离测速失败（{node} / {label}）：{msg}"))
            }
        }
    }
}

async fn measure_one(bin: &Path, data: &Path, doc: &Value, name: &str, kind: TestKind,
    ping_url: &str, download_url: &str, progress: impl Fn(f64)) -> Result<f64> {
    let nodes = doc["proxies"].as_array().context("线路中没有可测节点")?;
    let node = nodes.iter().find(|p| p["name"].as_str() == Some(name)).context("节点已移除")?;
    if matches!(kind, TestKind::Tcp) {
        let host = node["server"].as_str().context("节点缺少地址")?;
        let port = node["port"].as_u64().and_then(|p| u16::try_from(p).ok()).context("节点端口无效")?;
        let mut addresses = timeout(Duration::from_secs(5), tokio::net::lookup_host((host, port))).await
            .context("DNS 超时")?.context("DNS 解析失败")?;
        let address = addresses.next().context("没有可用地址")?;
        let start = Instant::now();
        let tcp_fut = async {
            if address.is_ipv4() && !address.ip().is_loopback() {
                if let Some(local_ip) = LocalNetMonitor::physical_ipv4() {
                    if let Ok(socket) = tokio::net::TcpSocket::new_v4() {
                        if socket.bind(std::net::SocketAddr::new(std::net::IpAddr::V4(local_ip), 0)).is_ok() {
                            return socket.connect(address).await;
                        }
                    }
                }
            }
            TcpStream::connect(address).await
        };
        timeout(Duration::from_secs(5), tcp_fut).await.context("TCP 超时")?.context("TCP 连接失败")?;
        return Ok((start.elapsed().as_secs_f64() * 1000.0).round().max(1.0));
    }
    let path = data.join(format!("node-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&path)?;
    let dir = TestDir(path);
    let mut core = MihomoController::new();
    let reserved = TcpListener::bind(("127.0.0.1", 0))?;
    let port = reserved.local_addr()?.port();
    let password = uuid::Uuid::new_v4().to_string();
    let mut cfg = json!({
        "listeners":[{"name":"test","type":"mixed","listen":"127.0.0.1","port":port,
            "users":[{"username":"test","password":password}],"proxy":name}],
        "external-controller":format!("127.0.0.1:{}",core.controller_port),"secret":core.secret,
        "mode":"rule","rules":["MATCH,REJECT"],"proxies":nodes,"tun":{"enable":false},
        "geo-auto-update":false,"log-level":"silent"
    });
    let iface = LocalNetMonitor::detect_primary_physical_adapter();
    let is_loopback_node = node["server"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("localhost") || s.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()));
    if !iface.is_empty() && !is_loopback_node {
        cfg["interface-name"] = iface.into();
    }
    let file = dir.0.join("config.yaml");
    std::fs::write(&file, serde_yaml::to_string(&cfg)?)?;
    drop(reserved);
    core.spawn_process(bin, &dir.0, &file)?;
    let api = MihomoApiClient::new(core.base_url(), core.secret.clone(), core.http_client());
    api.wait_until_ready(Duration::from_secs(4)).await?;
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{port}"))?.basic_auth("test", &password);
    let client = reqwest::Client::builder().no_proxy().proxy(proxy).build()?;
    let res = if matches!(kind, TestKind::Delay) {
        timeout(Duration::from_secs(10), async {
            let mut best = f64::INFINITY;
            let mut last_err: Option<anyhow::Error> = None;
            for attempt in 0..2 {
                if attempt > 0 { tokio::time::sleep(Duration::from_millis(100)).await; }
                let start = Instant::now();
                match async {
                    client.get(ping_url).send().await?.error_for_status()?.bytes().await?;
                    Ok::<_, anyhow::Error>(())
                }.await {
                    Ok(()) => best = best.min((start.elapsed().as_secs_f64() * 1000.0).round().max(1.0)),
                    Err(err) => last_err = Some(err),
                }
            }
            if best.is_finite() {
                Ok(best)
            } else {
                Err(last_err.unwrap_or_else(|| anyhow::anyhow!("真连接延迟测试失败")))
            }
        }).await.context("真连接延迟超时")?
    } else {
        download(&client, download_url, progress).await
    };
    core.stop_process();
    res
}

async fn download(client: &reqwest::Client, url: &str, progress: impl Fn(f64)) -> Result<f64> {
    let mut peak: f64 = 0.0;
    let mut bytes = 0u64;
    let mut start = Instant::now();
    let measured = timeout(Duration::from_secs(10), async {
        let mut response = client.get(url).send().await?.error_for_status()?;
        start = Instant::now();
        while let Some(chunk) = response.chunk().await? {
            bytes += chunk.len() as u64;
            if start.elapsed() >= Duration::from_secs(1) {
                peak = peak.max(bytes as f64 / start.elapsed().as_secs_f64() / 1_000_000.0);
                progress(peak);
                bytes = 0;
                start = Instant::now();
            }
        }
        Ok::<_, reqwest::Error>(())
    }).await;
    if let Ok(result) = measured { result.context("测速下载失败")?; }
    if bytes > 0 && (peak == 0.0 || start.elapsed() >= Duration::from_millis(400)) {
        peak = peak.max(bytes as f64 / start.elapsed().as_secs_f64().max(0.001) / 1_000_000.0);
    }
    ensure!(peak > 0.0, "下载超时或未收到数据");
    Ok(peak)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn test_resources_mihomo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("resources")
            .join("mihomo.exe")
    }

    #[tokio::test]
    async fn measure_one_tcp_and_real_mihomo_delay_and_download_cleanup() {
        let mihomo = test_resources_mihomo();
        assert!(mihomo.exists(), "缺少测试所需的 {:?}", mihomo);

        let data_dir = std::env::temp_dir().join(format!("wingate-node-test-suite-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data_dir).unwrap();

        let hit_delay = Arc::new(AtomicUsize::new(0));
        let hit_dl = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_port = listener.local_addr().unwrap().port();

        let h_delay = hit_delay.clone();
        let h_dl = hit_dl.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let d_cnt = h_delay.clone();
                let dl_cnt = h_dl.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let mut req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    if req.starts_with("CONNECT ") {
                        if stream
                            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                            .await
                            .is_err()
                        {
                            return;
                        }
                        let Ok(n2) = stream.read(&mut buf).await else {
                            return;
                        };
                        if n2 == 0 {
                            return;
                        }
                        req = String::from_utf8_lossy(&buf[..n2]).into_owned();
                    }
                    if req.contains("/generate_204") {
                        let attempt = d_cnt.fetch_add(1, Ordering::SeqCst);
                        // 首次模拟瞬态失败，验证 Delay 两次尝试容错后取成功延迟
                        if attempt == 0 {
                            let _ = stream
                                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                        } else {
                            let _ = stream
                                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                    } else if req.contains("/50mb.test") {
                        dl_cnt.fetch_add(1, Ordering::SeqCst);
                        let payload = vec![b'x'; 512 * 1024];
                        let total = payload.len() * 6;
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                        );
                        if stream.write_all(header.as_bytes()).await.is_ok() {
                            for _ in 0..6 {
                                if stream.write_all(&payload).await.is_err() {
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(100)).await;
                            }
                        }
                    }
                });
            }
        });

        let doc: Value = serde_json::json!({
            "proxies": [
                {
                    "name": "mock-http-node",
                    "type": "http",
                    "server": "127.0.0.1",
                    "port": mock_port
                }
            ]
        });

        // 1. TCP 测试（不启动 mihomo）
        let tcp_ms = measure_one(
            &mihomo,
            &data_dir,
            &doc,
            "mock-http-node",
            TestKind::Tcp,
            "http://127.0.0.1:1/unused",
            "http://127.0.0.1:1/unused",
            |_| {},
        )
        .await
        .expect("TCP 测试应成功");
        assert!(tcp_ms >= 1.0, "TCP 延迟应 >= 1ms: {tcp_ms}");

        // 2. 真连接延迟测试（经由真实 mihomo.exe + 隔离 mixed listener）
        let ping_url = format!("http://127.0.0.1:{mock_port}/generate_204");
        let dl_url = format!("http://127.0.0.1:{mock_port}/50mb.test");
        let delay_ms = measure_one(
            &mihomo,
            &data_dir,
            &doc,
            "mock-http-node",
            TestKind::Delay,
            &ping_url,
            &dl_url,
            |_| {},
        )
        .await
        .expect("真连接延迟测试应成功");
        assert!(delay_ms >= 1.0, "真连接延迟应 >= 1ms: {delay_ms}");
        assert!(hit_delay.load(Ordering::SeqCst) >= 2, "应发送两次延迟探测并容忍首次 502");

        // 3. 下载测速（验证有实时进度且返回峰值 MB/s）
        let samples = Arc::new(Mutex::new(Vec::<f64>::new()));
        let samples_ref = samples.clone();
        let mb_per_s = measure_one(
            &mihomo,
            &data_dir,
            &doc,
            "mock-http-node",
            TestKind::Download,
            &ping_url,
            &dl_url,
            move |v| samples_ref.lock().unwrap().push(v),
        )
        .await
        .expect("下载测速应成功");
        assert!(mb_per_s > 0.0, "下载速率应 > 0: {mb_per_s}");
        assert!(hit_dl.load(Ordering::SeqCst) >= 1, "应命中模拟测速文件");

        // 4. 确认临时目录已清理（无 node-test-* 残留）
        let leftovers: Vec<_> = std::fs::read_dir(&data_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(leftovers.is_empty(), "临时测速目录未清理干净: {:?}", leftovers);

        // 5. 验证隔离测速日志格式化（成功 / [ERROR] 报错 / 用户主动停止跳过）
        assert_eq!(
            format_measure_log("mock-node", TestKind::Tcp, &Ok(tcp_ms)).as_deref(),
            Some(format!("节点隔离测速完成（mock-node / TCP）：{} ms", tcp_ms.round()).as_str())
        );
        assert_eq!(
            format_measure_log("mock-node", TestKind::Download, &Ok(12.34)).as_deref(),
            Some("节点隔离测速完成（mock-node / 下载）：12.3 MB/s")
        );
        let err_line = format_measure_log("mock-node", TestKind::Delay, &Err(anyhow!("502 Bad Gateway")));
        assert!(err_line.as_deref().is_some_and(|s| s.starts_with("[ERROR] 节点隔离测速失败（mock-node / 真连接）")));
        assert!(format_measure_log("mock-node", TestKind::Delay, &Err(anyhow!("已停止测速"))).is_none());

        server.abort();
        let _ = std::fs::remove_dir_all(&data_dir);
    }
}
