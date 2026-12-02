use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::Local;
#[cfg(test)]
use uuid::Uuid;

use crate::models::DiagnosticLogsSnapshot;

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
    super::write_atomic(dest, &bytes)
}

fn is_error_or_warning_line(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("[error]")
        || lower.contains("error")
        || lower.contains("warn")
        || lower.contains("panic")
        || lower.contains("failed")
        || line.contains("失败")
        || line.contains("错误")
        || line.contains("异常")
        || line.contains("崩溃")
        || line.contains("中断")
        || line.contains("超时")
        || line.contains("拒绝")
        || line.contains("警告")
        || line.contains("无法")
}

/// 读取近期运行日志与报错/崩溃摘要（最新记录排在前面）
pub fn read_recent_summary(
    dir: &Path,
    max_recent: usize,
    max_errors: usize,
) -> DiagnosticLogsSnapshot {
    let _lock = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all_lines: Vec<String> = Vec::new();
    for name in [PREVIOUS, CURRENT] {
        if let Ok(raw) = fs::read(dir.join(name)) {
            let text = String::from_utf8_lossy(&raw);
            for line in text.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    all_lines.push(trimmed.to_string());
                }
            }
        }
    }

    let mut crash_lines: Vec<String> = Vec::new();
    if let Ok(raw) = fs::read(dir.join(CRASH_LOG)) {
        let text = String::from_utf8_lossy(&raw);
        for line in text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                crash_lines.push(trimmed.to_string());
            }
        }
    }

    let total_lines = all_lines.len();
    let error_lines: Vec<String> = all_lines
        .iter()
        .filter(|l| is_error_or_warning_line(l))
        .cloned()
        .collect();
    let error_count = error_lines.len();
    let crash_count = crash_lines.len();

    let recent_errors = error_lines
        .into_iter()
        .rev()
        .take(max_errors)
        .collect();
    let recent_lines = all_lines
        .into_iter()
        .rev()
        .take(max_recent)
        .collect();
    let recent_crash = crash_lines
        .into_iter()
        .rev()
        .take(max_errors.max(50))
        .collect();

    DiagnosticLogsSnapshot {
        log_path: dir.join(CURRENT).display().to_string(),
        crash_log_path: dir.join(CRASH_LOG).display().to_string(),
        total_lines,
        error_count,
        crash_count,
        recent_errors,
        recent_lines,
        crash_lines: recent_crash,
    }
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

    #[test]
    fn read_recent_summary_extracts_errors_and_crashes_newest_first() {
        let dir = std::env::temp_dir().join(format!("wingate-summary-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        write_log_line(&dir, "启动 WinGate: is_admin=true");
        write_log_line(&dir, "[ERROR] 应用软件直连名单失败：端口不可用");
        write_log_line(&dir, "分流设置已更新");
        write_crash_log(&dir, "WinGate 异常中断: test panic");

        let snap = read_recent_summary(&dir, 10, 10);
        assert_eq!(snap.total_lines, 4);
        assert_eq!(snap.error_count, 2);
        assert_eq!(snap.crash_count, 1);
        assert!(snap.recent_errors[0].contains("test panic"));
        assert!(snap.recent_errors[1].contains("端口不可用"));
        assert!(snap.recent_lines[0].contains("test panic"));
        assert!(snap.crash_lines[0].contains("test panic"));

        fs::remove_dir_all(dir).unwrap();
    }
}
