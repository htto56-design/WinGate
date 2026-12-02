use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::UNIX_EPOCH,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const FILES: [&str; 3] = ["country.mmdb", "geoip.dat", "geosite.dat"];

#[derive(Deserialize)]
pub struct Release {
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
    updated_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleFile {
    name: String,
    local_modified: Option<u64>,
    upstream_updated: Option<String>,
    status: &'static str,
}

pub async fn latest_release() -> Result<Release> {
    let client = reqwest::Client::builder()
        .user_agent("WinGate-RuleCheck")
        .timeout(std::time::Duration::from_secs(12))
        .build()?;
    client
        .get("https://api.github.com/repos/MetaCubeX/meta-rules-dat/releases/latest")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("无法读取 GitHub 发布信息")
}

fn sha256_hex(mut input: impl Read) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut buf = [0; 32 * 1024];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub fn inspect(runtime: &Path, bundled: &Path, release: Option<&Release>) -> Result<Vec<RuleFile>> {
    FILES
        .iter()
        .map(|&name| {
            let active = runtime.join(name);
            let path = if active.try_exists()? {
                active
            } else {
                bundled.join(name)
            };
            let asset =
                release.and_then(|r| r.assets.iter().find(|a| a.name.eq_ignore_ascii_case(name)));
            let mut row = RuleFile {
                name: name.into(),
                local_modified: None,
                upstream_updated: asset.map(|a| a.updated_at.clone()),
                status: "unchecked",
            };
            let meta = match fs::metadata(&path) {
                Ok(meta) => meta,
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    row.status = "missing";
                    return Ok(row);
                }
                Err(err) => return Err(err.into()),
            };
            row.local_modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            if release.is_some() {
                let digest = asset
                    .and_then(|a| a.digest.as_deref())
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
                row.status = match digest {
                    Some(expected) => {
                        if sha256_hex(fs::File::open(&path)?)?.eq_ignore_ascii_case(expected) {
                            "same"
                        } else {
                            "different"
                        }
                    }
                    None => "unknown",
                };
            }
            Ok(row)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_active_files_with_offline_release_metadata() -> Result<()> {
        let root = std::env::temp_dir().join(format!("wingate-{}", uuid::Uuid::new_v4()));
        let runtime = root.join("runtime");
        fs::create_dir_all(&runtime)?;
        fs::write(root.join(FILES[0]), b"old")?;
        fs::write(runtime.join(FILES[0]), b"current")?;
        fs::write(root.join(FILES[1]), b"other")?;
        let current = sha256_hex(&b"current"[..])?;
        let assets = FILES
            .iter()
            .map(|name| Asset {
                name: name.to_string(),
                digest: Some(format!("sha256:{current}")),
                updated_at: "2026-01-01".into(),
            })
            .collect();
        let rows = inspect(&runtime, &root, Some(&Release { assets }))?;
        assert_eq!(
            rows.iter().map(|r| r.status).collect::<Vec<_>>(),
            ["same", "different", "missing"]
        );
        assert_eq!(inspect(&runtime, &root, None)?[0].status, "unchecked");
        assert_eq!(
            inspect(&runtime, &root, Some(&Release { assets: vec![] }))?[0].status,
            "unknown"
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
