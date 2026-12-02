pub mod db;
pub mod logs;

pub mod backup;
pub mod rule_files;

use std::{fs, io::Write, path::Path};
use anyhow::{Context, Result};
use uuid::Uuid;

pub(super) fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<()> {
    let parent = dest.parent().context("请选择本机文件路径")?;
    let tmp = parent.join(format!(".wingate-{}.tmp", Uuid::new_v4()));
    let mut file = fs::File::create_new(&tmp).context("无法在所选位置创建文件")?;
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, dest).context("无法保存文件，请检查目标文件是否被占用")
    })();
    if result.is_err() { let _ = fs::remove_file(tmp); }
    result
}
