use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::Local;
use uuid::Uuid;

const CURRENT: &str = "wingate.log";
const PREVIOUS: &str = "wingate.previous.log";
const MAX_BYTES: u64 = 512 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn write_log_line(dir: &Path, message: &str) {
    let _lock = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir.join(CURRENT);
    if path.metadata().is_ok_and(|m| m.len() >= MAX_BYTES) {
        let _ = fs::rename(&path, dir.join(PREVIOUS));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{}] {}", Local::now().format("%Y-%m-%d %H:%M:%S%.3f"), message);
    }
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
}
