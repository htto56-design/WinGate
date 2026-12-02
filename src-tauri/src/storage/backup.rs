use std::{fs::File, io::Read, path::Path};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::synthesizer::{sanitize_path_rule, sanitize_process_name};
use crate::models::AppSettings;

const FORMAT: &str = "WinGate-AppRoutes";
const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoutingBackup {
    format: String,
    version: u32,
    enabled: bool,
    edge: bool,
    wechat: bool,
    qq: bool,
    workbuddy: bool,
    processes: Vec<String>,
    directories: Vec<String>,
    paused_processes: Vec<String>,
    #[serde(default)]
    family_routes: Option<crate::models::FamilyRoutes>,
}

impl RoutingBackup {
    pub fn from_settings(s: &AppSettings) -> Self {
        Self {
            format: FORMAT.into(),
            version: 1,
            enabled: s.direct_app_whitelist_enabled,
            edge: s.bypass_edge,
            wechat: s.bypass_wechat,
            qq: s.bypass_qq,
            workbuddy: s.bypass_workbuddy,
            processes: s.custom_direct_processes.clone(),
            directories: s.custom_direct_path_rules.clone(),
            paused_processes: s.paused_direct_processes.clone(),
            family_routes: Some(s.family_routes.clone()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json")),
            "请选择 .json 文件"
        );
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "分流配置超过 2 MB，无法导出"
        );
        super::write_atomic(path, &bytes)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "备份文件超过 2 MB");
        let backup: Self = serde_json::from_slice(&bytes).context("无法识别这份软件分流备份")?;
        ensure!(
            backup.format == FORMAT && backup.version == 1,
            "不支持此备份格式或版本"
        );
        for name in backup.processes.iter().chain(&backup.paused_processes) {
            ensure!(
                !name.is_empty() && sanitize_process_name(name) == *name,
                "备份包含无效的程序名"
            );
        }
        for path in &backup.directories {
            ensure!(
                !path.is_empty() && sanitize_path_rule(path) == *path,
                "备份包含无效的目录规则"
            );
        }
        Ok(backup)
    }

    pub fn apply(self, settings: &mut AppSettings) {
        settings.direct_app_whitelist_enabled = self.enabled;
        settings.bypass_edge = self.edge;
        settings.bypass_wechat = self.wechat;
        settings.bypass_qq = self.qq;
        settings.bypass_workbuddy = self.workbuddy;
        settings.custom_direct_processes = self.processes;
        settings.custom_direct_path_rules = self.directories;
        settings.paused_direct_processes = self.paused_processes;
        if let Some(routes) = self.family_routes { settings.family_routes = routes; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_only_routing_and_reject_invalid_backups() -> Result<()> {
        let file = std::env::temp_dir().join(format!("wingate-{}.json", uuid::Uuid::new_v4()));
        let original = AppSettings {
            family_routes: [(crate::models::AppFamily::Openai, crate::models::FamilyRoute::Proxy)].into_iter().collect(),
            bypass_edge: false,
            custom_direct_processes: vec!["Reader.exe".into()],
            paused_direct_processes: vec!["Paused.exe".into()],
            custom_direct_path_rules: vec![r"C:\Apps\Reader".into()],
            ..Default::default()
        };
        let mut restored = AppSettings {
            mixed_port: 12345,
            ..Default::default()
        };
        let mut backup = RoutingBackup::from_settings(&original);
        backup.save(&file)?;
        RoutingBackup::load(&file)?.apply(&mut restored);
        assert_eq!(restored.mixed_port, 12345);
        assert_eq!(
            serde_json::to_value(RoutingBackup::from_settings(&restored))?,
            serde_json::to_value(&backup)?
        );
        let mut legacy = serde_json::to_value(&backup)?;
        legacy.as_object_mut().unwrap().remove("familyRoutes");
        std::fs::write(&file, serde_json::to_vec(&legacy)?)?;
        RoutingBackup::load(&file)?.apply(&mut restored);
        assert_eq!(restored.family_routes, original.family_routes);
        backup.version = 2;
        backup.save(&file)?;
        assert!(RoutingBackup::load(&file).is_err());
        backup.version = 1;
        backup.directories.push(r"C:\Windows".into());
        backup.save(&file)?;
        assert!(RoutingBackup::load(&file).is_err());
        std::fs::remove_file(file)?;
        Ok(())
    }
}
