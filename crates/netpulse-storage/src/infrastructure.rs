use super::*;

impl Storage {
    pub(super) async fn init_infrastructure(&self) -> Result<()> {
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS host_samples(id INTEGER PRIMARY KEY,timestamp INTEGER NOT NULL,cpu_percent REAL,memory_percent REAL,swap_percent REAL);
        CREATE INDEX IF NOT EXISTS host_samples_time ON host_samples(timestamp);").execute(&self.pool).await?;
        Ok(())
    }
    pub async fn host_sample(&self, s: &HostSample) -> Result<()> {
        let swap = s
            .swap_total
            .zip(s.swap_used)
            .and_then(|(t, u)| t.checked_sub(u).map(|a| (t, a)));
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT INTO host_samples(timestamp,cpu_percent,memory_percent,swap_percent) VALUES(?,?,?,?)")
            .bind(s.timestamp).bind(s.cpu_percent)
            .bind(capacity_percent(s.memory_total,s.memory_available))
            .bind(capacity_percent(swap.map(|v|v.0),swap.map(|v|v.1)))
            .execute(&mut *tx).await?;
        sqlx::query("DELETE FROM host_samples WHERE id <= (SELECT id FROM host_samples ORDER BY id DESC LIMIT 1 OFFSET 100000)")
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn host_history(&self, seconds: i64) -> Result<Vec<HostHistoryPoint>> {
        let rows=sqlx::query("SELECT MAX(timestamp) AS timestamp,AVG(cpu_percent) AS cpu_percent,AVG(memory_percent) AS memory_percent,AVG(swap_percent) AS swap_percent FROM host_samples WHERE timestamp>=? GROUP BY timestamp/? ORDER BY timestamp LIMIT 601")
            .bind(now()-seconds).bind((seconds/600).max(1)).fetch_all(&self.pool).await?;
        Ok(rows
            .iter()
            .map(|r| HostHistoryPoint {
                timestamp: r.get("timestamp"),
                cpu_percent: r.get("cpu_percent"),
                memory_percent: r.get("memory_percent"),
                swap_percent: r.get("swap_percent"),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Connection;
    #[tokio::test]
    async fn version_two_upgrade_preserves_data_and_newer_schemas_are_rejected() {
        let path = std::env::temp_dir().join(format!(
            "netpulse-infrastructure-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db = Storage::open(&path).await.unwrap();
        db.event("test", "preserve across upgrade").await.unwrap();
        let preferences = Settings {
            language: "uk".into(),
            ..Default::default()
        };
        db.save_settings(&preferences).await.unwrap();
        // Reproduce schema 2 by removing only the newly added tables.
        sqlx::raw_sql("DROP TABLE host_samples; DROP TABLE alert_config; DROP TABLE alert_events; DROP TABLE agent_config; DROP TABLE agent_samples; DROP TABLE docker_config; DROP TABLE container_samples; DROP TABLE auth_config; DROP TABLE auth_sessions; DROP TABLE api_tokens; PRAGMA user_version=2;")
            .execute(&db.pool)
            .await
            .unwrap();
        db.pool.close().await;
        let upgraded = Storage::open(&path).await.unwrap();
        assert_eq!(upgraded.settings().await.unwrap().language, "uk");
        assert_eq!(
            upgraded.events().await.unwrap()[0].message,
            "preserve across upgrade"
        );
        assert!(upgraded.host_history(3600).await.unwrap().is_empty());
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&upgraded.pool)
            .await
            .unwrap();
        assert_eq!(version, 7);
        sqlx::query("PRAGMA user_version=99")
            .execute(&upgraded.pool)
            .await
            .unwrap();
        upgraded.pool.close().await;
        assert!(Storage::open(&path).await.is_err());
        let mut connection =
            sqlx::SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
                .await
                .unwrap();
        let version: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        assert_eq!(version, 99);
        connection.close().await.unwrap();
        std::fs::remove_file(path).unwrap();
    }
    #[tokio::test]
    async fn averages_preserve_missing_values_and_history_is_bounded_and_clearable() {
        let db = Storage::open(Path::new(":memory:")).await.unwrap();
        let timestamp = (now() - 120) / 60 * 60;
        for (offset, cpu) in [(1, None), (2, Some(25.0)), (3, Some(75.0))] {
            db.host_sample(&HostSample {
                timestamp: timestamp + offset,
                hostname: None,
                os: None,
                uptime_secs: None,
                logical_cpus: 2,
                cpu_percent: cpu,
                memory_total: Some(100),
                memory_available: Some(25),
                swap_total: Some(0),
                swap_used: Some(0),
                disks: vec![],
                disks_truncated: false,
            })
            .await
            .unwrap();
        }
        let history = db.host_history(86400).await.unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].cpu_percent, Some(50.0));
        assert_eq!(history[0].memory_percent, Some(75.0));
        assert_eq!(history[0].swap_percent, None);
        // A load-shaped batch validates the cap without a hundred thousand transactions.
        sqlx::query("WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<100005) INSERT INTO host_samples(timestamp) SELECT ? FROM seq").bind(now()).execute(&db.pool).await.unwrap();
        let s = HostSample {
            timestamp: now(),
            hostname: None,
            os: None,
            uptime_secs: None,
            logical_cpus: 0,
            cpu_percent: None,
            memory_total: None,
            memory_available: None,
            swap_total: None,
            swap_used: None,
            disks: vec![],
            disks_truncated: false,
        };
        db.host_sample(&s).await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM host_samples")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(count, 100000);
        assert!(db.host_history(7_776_000).await.unwrap().len() <= 601);
        db.clear_history().await.unwrap();
        assert!(db.host_history(86400).await.unwrap().is_empty());
        db.host_sample(&s).await.unwrap();
        sqlx::query("UPDATE host_samples SET timestamp=?")
            .bind(now() - 8 * 86400)
            .execute(&db.pool)
            .await
            .unwrap();
        db.cleanup(7).await.unwrap();
        assert!(db.host_history(7_776_000).await.unwrap().is_empty());
    }
}
