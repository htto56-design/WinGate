use std::path::Path;
use std::sync::Mutex;
use std::time::Duration as StdDuration;

use anyhow::{Context, Result};
use chrono::{Duration, Local};
use rusqlite::{params, Connection, OptionalExtension};

use crate::models::{
    AppSettings, DailyTrafficPoint, PersonalRule, SubscriptionItem, ThemeMode,
};

/// 轻量级本地 SQLite 存储层（内嵌 SQLite 引擎，自动保存流量与设置历史记录）
pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("创建数据库目录失败: {}", parent.display()))?;
        }
        let conn = Connection::open(db_path)
            .with_context(|| format!("打开 SQLite 数据库失败: {}", db_path.display()))?;
        // 避免并发或刚重启瞬间出现 database is locked 报错
        conn.busy_timeout(StdDuration::from_secs(5))?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");

        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS subscriptions (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                url TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                auto_update INTEGER NOT NULL DEFAULT 1,
                upload_bytes INTEGER,
                download_bytes INTEGER,
                total_bytes INTEGER,
                expire_timestamp INTEGER,
                node_count INTEGER NOT NULL DEFAULT 0,
                is_active INTEGER NOT NULL DEFAULT 0,
                last_error TEXT
            );

            CREATE TABLE IF NOT EXISTS personal_rules (
                id TEXT PRIMARY KEY,
                domain TEXT NOT NULL UNIQUE,
                action TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS daily_traffic (
                date_key TEXT NOT NULL,
                device_mac TEXT NOT NULL DEFAULT 'LOCAL',
                upload_bytes INTEGER NOT NULL DEFAULT 0,
                download_bytes INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (date_key, device_mac)
            );
            "#,
        )?;
        Ok(())
    }

    /// 退出前安全合并 WAL 日志到主数据库文件，确保全部历史流量记录完整持久化
    pub fn checkpoint_wal(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
    }

    pub fn load_settings(&self) -> Result<AppSettings> {
        let conn = self.conn.lock().expect("数据库锁异常");
        let mut settings = AppSettings::default();
        let mut has_defaults_v2 = false;
        let mut has_defaults_v3 = false;
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        for row in rows {
            let (k, v) = row?;
            match k.as_str() {
                "auto_start" => settings.auto_start = v != "false",
                "minimize_to_tray" => settings.minimize_to_tray = v != "false",
                "theme" => {
                    settings.theme = match v.as_str() {
                        "light" => ThemeMode::Light,
                        "dark" => ThemeMode::Dark,
                        _ => ThemeMode::System,
                    };
                }
                "mixed_port" => {
                    if let Ok(port) = v.parse::<u16>() {
                        if port >= 1024 {
                            settings.mixed_port = port;
                        }
                    }
                }
                "auto_update_subscriptions" => settings.auto_update_subscriptions = v != "false",
                "monitor_local_when_paused" => settings.monitor_local_when_paused = v != "false",
                "direct_app_whitelist_enabled" => {
                    settings.direct_app_whitelist_enabled = v != "false"
                }
                "bypass_wechat" => settings.bypass_wechat = v != "false",
                "bypass_edge" => settings.bypass_edge = v != "false",
                "bypass_qq" => settings.bypass_qq = v != "false",
                "bypass_workbuddy" => settings.bypass_workbuddy = v != "false",
                "family_routes" => settings.family_routes = serde_json::from_str(&v)?,
                "family_routes_defaults_v2" => has_defaults_v2 = v == "1",
                "family_routes_defaults_v3" => has_defaults_v3 = v == "1",
                "paused_direct_processes" => {
                    settings.paused_direct_processes = serde_json::from_str(&v).unwrap_or_default();
                }
                "custom_direct_processes" => {
                    if let Ok(list) = serde_json::from_str::<Vec<String>>(&v) {
                        settings.custom_direct_processes = list;
                    }
                }
                "custom_direct_path_rules" => {
                    if let Ok(list) = serde_json::from_str::<Vec<String>>(&v) {
                        settings.custom_direct_path_rules = list;
                    }
                }
                _ => {}
            }
        }
        if !has_defaults_v2 {
            for (family, route) in crate::models::default_family_routes() {
                settings.family_routes.entry(family).or_insert(route);
            }
        }
        if !has_defaults_v3 {
            for family in [
                crate::models::AppFamily::Doubao,
                crate::models::AppFamily::Doubaowork,
                crate::models::AppFamily::Qoder,
            ] {
                settings
                    .family_routes
                    .entry(family)
                    .or_insert(crate::models::FamilyRoute::Direct);
            }
            let dedup_v3 = |p: &String| {
                !matches!(
                    p.to_lowercase().as_str(),
                    "msedge_proxy.exe"
                        | "msedge_pwa_launcher.exe"
                        | "pwahelper.exe"
                        | "microsoftedgeupdate.exe"
                        | "workbuddyai.exe"
                        | "workbuddy-editor-sdk-supervisor.exe"
                        | "workbuddysharetarget.exe"
                        | "wps.exe"
                        | "wpscloudsvr.exe"
                        | "promecefpluginhost.exe"
                        | "et.exe"
                        | "wpp.exe"
                        | "wpspdf.exe"
                        | "doubao.exe"
                        | "doubao_proxy.exe"
                        | "doubao_browser_proxy.exe"
                        | "doubaolinkrouter.exe"
                        | "doubaowork.exe"
                        | "doubaowork_proxy.exe"
                        | "doubaowork_browser_proxy.exe"
                        | "aha_doctor.exe"
                        | "file_utils_host.exe"
                        | "qoder.exe"
                        | "qoder cn.exe"
                        | "qoder launcher.exe"
                        | "qoder cn launcher.exe"
                        | "appshot_bare_modifier_monitor.exe"
                )
            };
            settings.custom_direct_processes.retain(dedup_v3);
            settings.paused_direct_processes.retain(dedup_v3);
        }
        let strip_builtin_or_shared = |p: &String| {
            !matches!(
                p.to_lowercase().as_str(),
                "msedge.exe"
                    | "workbuddy.exe"
                    | "sandbox-center.exe"
                    | "betterleaks.exe"
                    | "sandbox-cli.exe"
                    | "editor_sdk.exe"
                    | "wingate.exe"
                    | "mihomo.exe"
                    | "crashpad_handler.exe"
                    | "extension-host.exe"
            )
        };
        settings.custom_direct_processes.retain(strip_builtin_or_shared);
        settings.paused_direct_processes.retain(strip_builtin_or_shared);
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let mut conn = self.conn.lock().expect("数据库锁异常");
        let tx = conn.transaction()?;
        let theme_str = match settings.theme {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        let custom_procs_json =
            serde_json::to_string(&settings.custom_direct_processes).unwrap_or_else(|_| "[]".into());
        let pairs = [
            ("auto_start", settings.auto_start.to_string()),
            ("minimize_to_tray", settings.minimize_to_tray.to_string()),
            ("theme", theme_str.to_string()),
            ("mixed_port", settings.mixed_port.to_string()),
            (
                "auto_update_subscriptions",
                settings.auto_update_subscriptions.to_string(),
            ),
            (
                "monitor_local_when_paused",
                settings.monitor_local_when_paused.to_string(),
            ),
            (
                "direct_app_whitelist_enabled",
                settings.direct_app_whitelist_enabled.to_string(),
            ),
            ("bypass_wechat", settings.bypass_wechat.to_string()),
            ("bypass_edge", settings.bypass_edge.to_string()),
            ("bypass_qq", settings.bypass_qq.to_string()),
            ("bypass_workbuddy", settings.bypass_workbuddy.to_string()),
            ("custom_direct_processes", custom_procs_json),
            ("family_routes", serde_json::to_string(&settings.family_routes)?),
            ("family_routes_defaults_v2", "1".to_string()),
            ("family_routes_defaults_v3", "1".to_string()),
            ("custom_direct_path_rules", serde_json::to_string(&settings.custom_direct_path_rules)?),
            ("paused_direct_processes", serde_json::to_string(&settings.paused_direct_processes)?),
        ];
        for (k, v) in pairs {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_meta_value(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("数据库锁异常");
        let val = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_meta_value(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn list_subscriptions(&self) -> Result<Vec<SubscriptionItem>> {
        let conn = self.conn.lock().expect("数据库锁异常");
        let mut stmt = conn.prepare(
            "SELECT id, name, url, updated_at, auto_update, upload_bytes, download_bytes,
                    total_bytes, expire_timestamp, node_count, is_active, last_error
             FROM subscriptions
             ORDER BY is_active DESC, updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SubscriptionItem {
                id: row.get(0)?,
                name: row.get(1)?,
                url: row.get(2)?,
                updated_at: row.get(3)?,
                auto_update: row.get::<_, i64>(4)? != 0,
                upload_bytes: row.get::<_, Option<i64>>(5)?.map(|v| v.max(0) as u64),
                download_bytes: row.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u64),
                total_bytes: row.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u64),
                expire_timestamp: row.get(8)?,
                node_count: row.get::<_, i64>(9)?.max(0) as usize,
                is_active: row.get::<_, i64>(10)? != 0,
                last_error: row.get(11)?,
            })
        })?;

        let mut list = Vec::new();
        for item in rows {
            list.push(item?);
        }
        Ok(list)
    }

    pub fn upsert_subscription(&self, item: &SubscriptionItem) -> Result<()> {
        let mut conn = self.conn.lock().expect("数据库锁异常");
        let tx = conn.transaction()?;
        if item.is_active {
            tx.execute("UPDATE subscriptions SET is_active = 0", [])?;
        }
        tx.execute(
            "INSERT INTO subscriptions (
                id, name, url, updated_at, auto_update, upload_bytes, download_bytes,
                total_bytes, expire_timestamp, node_count, is_active, last_error
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                url = excluded.url,
                updated_at = excluded.updated_at,
                auto_update = excluded.auto_update,
                upload_bytes = excluded.upload_bytes,
                download_bytes = excluded.download_bytes,
                total_bytes = excluded.total_bytes,
                expire_timestamp = excluded.expire_timestamp,
                node_count = excluded.node_count,
                is_active = excluded.is_active,
                last_error = excluded.last_error",
            params![
                item.id,
                item.name,
                item.url,
                item.updated_at,
                if item.auto_update { 1 } else { 0 },
                item.upload_bytes.map(|v| v as i64),
                item.download_bytes.map(|v| v as i64),
                item.total_bytes.map(|v| v as i64),
                item.expire_timestamp,
                item.node_count as i64,
                if item.is_active { 1 } else { 0 },
                item.last_error,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_active_subscription(&self, id: &str) -> Result<()> {
        let mut conn = self.conn.lock().expect("数据库锁异常");
        let tx = conn.transaction()?;
        tx.execute("UPDATE subscriptions SET is_active = 0", [])?;
        let changed = tx.execute(
            "UPDATE subscriptions SET is_active = 1 WHERE id = ?1",
            params![id],
        )?;
        anyhow::ensure!(changed == 1, "未找到对应的订阅记录");
        tx.commit()?;
        Ok(())
    }

    pub fn set_subscription_auto_update(&self, id: &str, auto_update: bool) -> Result<()> {
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute(
            "UPDATE subscriptions SET auto_update = ?1 WHERE id = ?2",
            params![if auto_update { 1 } else { 0 }, id],
        )?;
        Ok(())
    }

    pub fn set_subscription_error(&self, id: &str, err: Option<&str>) -> Result<()> {
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute(
            "UPDATE subscriptions SET last_error = ?1 WHERE id = ?2",
            params![err, id],
        )?;
        Ok(())
    }

    pub fn delete_subscription(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute("DELETE FROM subscriptions WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_personal_rules(&self) -> Result<Vec<PersonalRule>> {
        let conn = self.conn.lock().expect("数据库锁异常");
        let mut stmt = conn.prepare(
            "SELECT id, domain, action, created_at FROM personal_rules ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PersonalRule {
                id: row.get(0)?,
                domain: row.get(1)?,
                action: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        let mut list = Vec::new();
        for row in rows {
            list.push(row?);
        }
        Ok(list)
    }

    pub fn upsert_personal_rule(&self, rule: &PersonalRule) -> Result<()> {
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute(
            "INSERT INTO personal_rules (id, domain, action, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(domain) DO UPDATE SET
                action = excluded.action,
                created_at = excluded.created_at",
            params![rule.id, rule.domain, rule.action, rule.created_at],
        )?;
        Ok(())
    }

    pub fn delete_personal_rule_by_domain(&self, domain: &str) -> Result<()> {
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute(
            "DELETE FROM personal_rules WHERE domain = ?1",
            params![domain],
        )?;
        Ok(())
    }

    /// 累加今日已用流量（按自然日汇总持久化）
    pub fn add_today_traffic(&self, device_mac: &str, upload_delta: u64, download_delta: u64) -> Result<u64> {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let conn = self.conn.lock().expect("数据库锁异常");
        conn.execute(
            "INSERT INTO daily_traffic (date_key, device_mac, upload_bytes, download_bytes)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(date_key, device_mac) DO UPDATE SET
                upload_bytes = upload_bytes + excluded.upload_bytes,
                download_bytes = download_bytes + excluded.download_bytes",
            params![today, device_mac, upload_delta as i64, download_delta as i64],
        )?;
        let total: i64 = conn.query_row(
            "SELECT COALESCE(SUM(upload_bytes + download_bytes), 0) FROM daily_traffic WHERE date_key = ?1",
            params![today],
            |row| row.get(0),
        )?;
        Ok(total.max(0) as u64)
    }

    pub fn get_today_traffic_split(&self) -> Result<(u64, u64)> {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let conn = self.conn.lock().expect("数据库锁异常");
        let (up, down): (i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(upload_bytes), 0), COALESCE(SUM(download_bytes), 0)
             FROM daily_traffic WHERE date_key = ?1",
            params![today],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((up.max(0) as u64, down.max(0) as u64))
    }

    pub fn get_recent_daily_traffic(&self, days: usize) -> Result<Vec<DailyTrafficPoint>> {
        let conn = self.conn.lock().expect("数据库锁异常");
        let today = Local::now().date_naive();
        let mut points = Vec::with_capacity(days);

        for offset in (0..days).rev() {
            let day = today - Duration::days(offset as i64);
            let date_key = day.format("%Y-%m-%d").to_string();
            let label = if offset == 0 {
                "今天".to_string()
            } else if offset == 1 {
                "昨天".to_string()
            } else {
                day.format("%m/%d").to_string()
            };

            let (up, down): (i64, i64) = conn.query_row(
                "SELECT COALESCE(SUM(upload_bytes), 0), COALESCE(SUM(download_bytes), 0)
                 FROM daily_traffic WHERE date_key = ?1",
                params![date_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let upload_bytes = up.max(0) as u64;
            let download_bytes = down.max(0) as u64;
            points.push(DailyTrafficPoint {
                date_key,
                label,
                upload_bytes,
                download_bytes,
                total_bytes: upload_bytes.saturating_add(download_bytes),
            });
        }
        Ok(points)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_subscription_preserves_active_selection() {
        let db = Database::open(Path::new(":memory:")).unwrap();
        db.conn.lock().unwrap().execute(
            "INSERT INTO subscriptions (id, name, url, updated_at, is_active)
             VALUES ('first', 'first', '', 0, 1), ('second', 'second', '', 0, 0)",
            [],
        ).unwrap();
        db.set_active_subscription("second").unwrap();
        assert!(db.set_active_subscription("missing").is_err());
        let active: Vec<_> = db.list_subscriptions().unwrap().into_iter()
            .filter(|s| s.is_active).map(|s| s.id).collect();
        assert_eq!(active, ["second"]);
    }

    #[test]
    fn test_database_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("wingate_test_{}.db", uuid::Uuid::new_v4()));
        let db = Database::open(&tmp).unwrap();

        let mut settings = db.load_settings().unwrap();
        assert!(settings.auto_start);
        assert!(settings.minimize_to_tray);
        assert!(settings.direct_app_whitelist_enabled);
        assert!(settings.bypass_wechat);
        assert!(settings.bypass_qq);
        assert_eq!(settings.family_routes, crate::models::default_family_routes());
        settings.family_routes.remove(&crate::models::AppFamily::Chrome);
        settings.family_routes.remove(&crate::models::AppFamily::Doubao);
        settings.family_routes.insert(crate::models::AppFamily::Openai, crate::models::FamilyRoute::Proxy);
        settings.family_routes.insert(crate::models::AppFamily::Program("cursor.exe".into()), crate::models::FamilyRoute::Proxy);
        settings.mixed_port = 7899;
        settings.theme = ThemeMode::Dark;
        assert!(settings.bypass_edge);
        assert!(settings.bypass_workbuddy);
        settings.bypass_edge = false;
        settings.bypass_qq = false;
        settings.bypass_workbuddy = false;
        settings.custom_direct_processes = vec!["baidunetdisk.exe".into()];
        settings.custom_direct_path_rules = vec![r"C:\Program Files\WorkBuddy".into()];
        settings.paused_direct_processes = vec!["example.exe".into()];
        db.save_settings(&settings).unwrap();

        let reloaded = db.load_settings().unwrap();
        assert_eq!(reloaded.family_routes, settings.family_routes);
        assert_eq!(reloaded.mixed_port, 7899);
        assert_eq!(reloaded.theme, ThemeMode::Dark);
        assert!(reloaded.direct_app_whitelist_enabled);
        assert!(reloaded.bypass_wechat);
        assert!(!reloaded.bypass_qq);
        assert!(!reloaded.bypass_edge);
        assert!(!reloaded.bypass_workbuddy);
        assert_eq!(reloaded.custom_direct_processes, vec!["baidunetdisk.exe"]);
        assert_eq!(reloaded.custom_direct_path_rules, vec![r"C:\Program Files\WorkBuddy"]);
        assert_eq!(reloaded.paused_direct_processes, vec!["example.exe"]);

        let rule = PersonalRule {
            id: "r1".into(),
            domain: "example.com".into(),
            action: "direct".into(),
            created_at: 1000,
        };
        db.upsert_personal_rule(&rule).unwrap();
        assert_eq!(db.list_personal_rules().unwrap().len(), 1);
        db.delete_personal_rule_by_domain("example.com").unwrap();
        assert!(db.list_personal_rules().unwrap().is_empty());

        let total = db.add_today_traffic("LOCAL", 1024, 2048).unwrap();
        assert_eq!(total, 3072);
        let monthly = db.get_recent_daily_traffic(30).unwrap();
        assert_eq!(monthly.len(), 30);
        assert_eq!(monthly.last().unwrap().total_bytes, 3072);
        db.checkpoint_wal();

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }
}
