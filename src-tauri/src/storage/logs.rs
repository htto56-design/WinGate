use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::Local;
use uuid::Uuid;

const CURRENT: &str = "wingate.log";
const PREVIOUS: &str = "wingate.previous.log";
const CRASH_LOG: &str = "startup-error.log";
const MAX_BYTES: u64 = 512 * 1024;
const MAX_CRASH_BYTES: u64 = 256 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn append_line_unlocked(path: &Path, message: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{}] {}", Local::now().format("%Y-%m-%d %H:%M:%S%.3f"), message);
    }
}

fn append_rotating_log_unlocked(dir: &Path, message: &str) {
    let path = dir.join(CURRENT);
    if path.metadata().is_ok_and(|m| m.len() >= MAX_BYTES) {
        let _ = fs::rename(&path, dir.join(PREVIOUS));
    }
    append_line_unlocked(&path, message);
}

pub fn write_log_line(dir: &Path, message: &str) {
    let _lock = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    append_rotating_log_unlocked(dir, message);
}

/// 追加记录致命异常/崩溃日志到 startup-error.log，并同步写入主运行日志 wingate.log 便于统一导出
pub fn write_crash_log(dir: &Path, message: &str) {
    let _lock = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = fs::create_dir_all(dir);
    let crash_path = dir.join(CRASH_LOG);
    if crash_path.metadata().is_ok_and(|m| m.len() >= MAX_CRASH_BYTES) {
        let _ = fs::write(&crash_path, b"");
    }
    append_line_unlocked(&crash_path, message);
    append_rotating_log_unlocked(dir, message);
}

pub fn export(dir: &Path, dest: &Path) -> Result<()> {
    anyhow::ensure!(dest.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("txt")),
        "请选择 .txt 文本文件作为导出位置");
    let mut bytes = Vec::new();
    {
        let _lock = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for name in [PREVIOUS, CURRENT] {
            match fs::File::open(dir.join(name)) {
                Ok(mut f) => { f.read_to_end(&mut bytes).context("读取运行日志失败")?; }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).context("打开运行日志失败"),
            }
        }
        match fs::File::open(dir.join(CRASH_LOG)) {
            Ok(mut f) => {
                let mut crash_bytes = Vec::new();
                f.read_to_end(&mut crash_bytes).context("读取崩溃日志失败")?;
                if !crash_bytes.is_empty() {
                    if !bytes.is_empty() {
                        if !bytes.ends_with(b"\n") {
                            bytes.push(b'\n');
                        }
                        bytes.push(b'\n');
                    }
                    bytes.extend_from_slice("===== 崩溃记录 (startup-error.log) =====\n".as_bytes());
                    bytes.extend_from_slice(&crash_bytes);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("打开崩溃日志失败"),
        }
    }
    anyhow::ensure!(!bytes.is_empty(), "暂时没有可导出的运行日志");
    let parent = dest.parent().context("请选择本机文件路径")?;
    let tmp = parent.join(format!(".wingate-{}.tmp", Uuid::new_v4()));
    let mut file = fs::File::create_new(&tmp).context("无法在所选位置创建文件")?;
    let result = (|| -> Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, dest).context("无法保存日志，请检查目标文件是否被占用")
    })();
    if result.is_err() { let _ = fs::remove_file(tmp); }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_preserves_order_and_only_includes_logs() {
        let dir = std::env::temp_dir().join(format!("wingate-export-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let dest = dir.join("诊断.txt");
        fs::write(&dest, "old export").unwrap();
        assert!(export(&dir, &dest).is_err());
        assert_eq!(fs::read_to_string(&dest).unwrap(), "old export");
        fs::write(dir.join(CURRENT), "a".repeat(MAX_BYTES as usize)).unwrap();
        fs::write(dir.join("wingate.db"), "private").unwrap();
        write_log_line(&dir, "切换线路");
        export(&dir, &dest).unwrap();
        let text = fs::read_to_string(&dest).unwrap();
        assert!(text.starts_with(&"a".repeat(MAX_BYTES as usize)));
        assert!(text.ends_with("切换线路\n"));
        assert!(!text.contains("private"));
        assert!(export(&dir, &dir.join(CURRENT)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn export_includes_crash_log_and_excludes_database() {
        let dir = std::env::temp_dir().join(format!("wingate-crash-export-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let dest = dir.join("诊断含崩溃.txt");
        fs::write(dir.join("wingate.db"), "secret-db-token").unwrap();

        // 仅存在崩溃记录时也应支持正常导出
        write_crash_log(&dir, "WinGate 异常中断: panic step 1");
        write_crash_log(&dir, "WinGate 异常中断: panic step 2");
        export(&dir, &dest).unwrap();

        let text = fs::read_to_string(&dest).unwrap();
        assert!(text.contains("===== 崩溃记录 (startup-error.log) ====="));
        assert!(text.contains("panic step 1"));
        assert!(text.contains("panic step 2"));
        assert!(!text.contains("secret-db-token"));

        let crash_only = fs::read_to_string(dir.join(CRASH_LOG)).unwrap();
        assert!(crash_only.contains("panic step 1"));
        assert!(crash_only.contains("panic step 2"));

        fs::remove_dir_all(dir).unwrap();
    }
}
