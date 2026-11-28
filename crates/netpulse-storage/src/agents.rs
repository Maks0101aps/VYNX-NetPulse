use super::*;

impl Storage {
    pub(super) async fn init_agents(&self) -> Result<()> {
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS agent_config(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS agent_samples(id INTEGER PRIMARY KEY AUTOINCREMENT,agent_id TEXT NOT NULL,timestamp INTEGER NOT NULL,cpu_percent REAL,memory_percent REAL,swap_percent REAL);
            CREATE INDEX IF NOT EXISTS agent_samples_time ON agent_samples(agent_id,timestamp);
            PRAGMA user_version=5;",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn agent_config(&self) -> Result<AgentReceiverConfig> {
        let data: Option<String> = sqlx::query_scalar("SELECT data FROM agent_config WHERE id=1")
            .fetch_optional(&self.pool)
            .await?;
        let config = match data {
            Some(s) => serde_json::from_str(&s)
                .map_err(|e| sqlx::Error::Protocol(format!("Invalid agent configuration: {e}")))?,
            None => AgentReceiverConfig::default(),
        };
        validate_agent_config(&config).map_err(sqlx::Error::Protocol)?;
        Ok(config)
    }

    pub async fn save_agent_config(&self, config: &AgentReceiverConfig) -> Result<()> {
        validate_agent_config(config).map_err(sqlx::Error::Protocol)?;
        sqlx::query(
            "INSERT INTO agent_config(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
        )
        .bind(serde_json::to_string(config).unwrap())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn agent_sample(&self, agent_id: &str, s: &HostSample) -> Result<()> {
        let swap = s
            .swap_total
            .zip(s.swap_used)
            .and_then(|(t, u)| t.checked_sub(u).map(|a| (t, a)));
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO agent_samples(agent_id,timestamp,cpu_percent,memory_percent,swap_percent) VALUES(?,?,?,?,?)",
        )
        .bind(agent_id)
        .bind(s.timestamp)
        .bind(s.cpu_percent)
        .bind(capacity_percent(s.memory_total, s.memory_available))
        .bind(capacity_percent(swap.map(|v| v.0), swap.map(|v| v.1)))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM agent_samples WHERE id <= (SELECT id FROM agent_samples ORDER BY id DESC LIMIT 1 OFFSET 100000)",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn agent_history(&self, q: &AgentHistoryQuery) -> Result<Vec<HostHistoryPoint>> {
        let rows = sqlx::query(
            "SELECT MAX(timestamp) AS timestamp,AVG(cpu_percent) AS cpu_percent,AVG(memory_percent) AS memory_percent,AVG(swap_percent) AS swap_percent FROM agent_samples WHERE agent_id=? AND timestamp>=? GROUP BY timestamp/? ORDER BY timestamp LIMIT 601",
        )
        .bind(&q.agent_id)
        .bind(now() - q.seconds)
        .bind((q.seconds / 600).max(1))
        .fetch_all(&self.pool)
        .await?;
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

    #[tokio::test]
    async fn agent_config_and_history_persist_and_clear_cleanly() {
        let db = Storage::open(Path::new(":memory:")).await.unwrap();
        let config = AgentReceiverConfig {
            enabled: true,
            bind: "127.0.0.1:8751".parse().unwrap(),
            agents: vec![AgentConfig {
                id: "node-1".into(),
                name: "Node 1".into(),
                allowed_ip: None,
                enabled: true,
                token_hash: Some("deadbeef".into()),
                token_prefix: Some("npag_123".into()),
            }],
        };
        db.save_agent_config(&config).await.unwrap();
        assert_eq!(db.agent_config().await.unwrap(), config);

        let ts = (now() - 120) / 60 * 60;
        for (offset, cpu) in [(1, Some(20.0)), (2, Some(60.0))] {
            db.agent_sample(
                "node-1",
                &HostSample {
                    timestamp: ts + offset,
                    hostname: Some("node-1".into()),
                    os: Some("Linux".into()),
                    uptime_secs: Some(10),
                    logical_cpus: 2,
                    cpu_percent: cpu,
                    memory_total: Some(100),
                    memory_available: Some(40),
                    swap_total: Some(0),
                    swap_used: Some(0),
                    disks: vec![],
                    disks_truncated: false,
                },
            )
            .await
            .unwrap();
        }

        let history = db
            .agent_history(&AgentHistoryQuery {
                agent_id: "node-1".into(),
                seconds: 3600,
            })
            .await
            .unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].cpu_percent, Some(40.0));
        assert_eq!(history[0].memory_percent, Some(60.0));

        db.clear_history().await.unwrap();
        assert!(db
            .agent_history(&AgentHistoryQuery {
                agent_id: "node-1".into(),
                seconds: 3600,
            })
            .await
            .unwrap()
            .is_empty());
        assert_eq!(db.agent_config().await.unwrap(), config);
    }
}
