use super::*;

impl Storage {
    pub(super) async fn init_docker(&self) -> Result<()> {
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS docker_config(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS container_samples(id INTEGER PRIMARY KEY AUTOINCREMENT,container_id TEXT NOT NULL,timestamp INTEGER NOT NULL,cpu_percent REAL,memory_percent REAL,memory_usage REAL);
            CREATE INDEX IF NOT EXISTS container_samples_time ON container_samples(container_id,timestamp);
            PRAGMA user_version=6;",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn docker_config(&self) -> Result<DockerConfig> {
        let data: Option<String> = sqlx::query_scalar("SELECT data FROM docker_config WHERE id=1")
            .fetch_optional(&self.pool)
            .await?;
        let config = match data {
            Some(s) => serde_json::from_str(&s)
                .map_err(|e| sqlx::Error::Protocol(format!("Invalid docker configuration: {e}")))?,
            None => DockerConfig::default(),
        };
        validate_docker_config(&config).map_err(sqlx::Error::Protocol)?;
        Ok(config)
    }

    pub async fn save_docker_config(&self, config: &DockerConfig) -> Result<()> {
        validate_docker_config(config).map_err(sqlx::Error::Protocol)?;
        sqlx::query(
            "INSERT INTO docker_config(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
        )
        .bind(serde_json::to_string(config).unwrap())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn container_samples(
        &self,
        timestamp: i64,
        containers: &[DockerContainer],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for c in containers {
            if c.cpu_percent.is_none() && c.memory_percent.is_none() && c.memory_usage.is_none() {
                continue;
            }
            sqlx::query(
                "INSERT INTO container_samples(container_id,timestamp,cpu_percent,memory_percent,memory_usage) VALUES(?,?,?,?,?)",
            )
            .bind(&c.id)
            .bind(timestamp)
            .bind(c.cpu_percent)
            .bind(c.memory_percent)
            .bind(c.memory_usage.map(|v| v as f64))
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "DELETE FROM container_samples WHERE id <= (SELECT id FROM container_samples ORDER BY id DESC LIMIT 1 OFFSET 100000)",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn container_history(
        &self,
        q: &ContainerHistoryQuery,
    ) -> Result<Vec<ContainerHistoryPoint>> {
        let rows = sqlx::query(
            "SELECT MAX(timestamp) AS timestamp,AVG(cpu_percent) AS cpu_percent,AVG(memory_percent) AS memory_percent,AVG(memory_usage) AS memory_usage FROM container_samples WHERE container_id=? AND timestamp>=? GROUP BY timestamp/? ORDER BY timestamp LIMIT 601",
        )
        .bind(&q.container_id)
        .bind(now() - q.seconds)
        .bind((q.seconds / 600).max(1))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| ContainerHistoryPoint {
                timestamp: r.get("timestamp"),
                cpu_percent: r.get("cpu_percent"),
                memory_percent: r.get("memory_percent"),
                memory_usage: r.get("memory_usage"),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn docker_config_and_container_history_persist_and_clear() {
        let db = Storage::open(Path::new(":memory:")).await.unwrap();
        let cfg = DockerConfig {
            enabled: true,
            endpoint: Some("tcp://127.0.0.1:2375".into()),
            interval_secs: 15,
        };
        db.save_docker_config(&cfg).await.unwrap();
        assert_eq!(db.docker_config().await.unwrap(), cfg);

        let ts = (now() - 120) / 60 * 60;
        for (offset, cpu) in [(1, 10.0), (2, 30.0)] {
            db.container_samples(
                ts + offset,
                &[DockerContainer {
                    id: "abcdef123456".into(),
                    name: "web".into(),
                    image: "nginx".into(),
                    state: "running".into(),
                    status: "Up".into(),
                    created: ts,
                    ports: vec![],
                    cpu_percent: Some(cpu),
                    memory_usage: Some(1024),
                    memory_limit: Some(4096),
                    memory_percent: Some(25.0),
                    net_rx_bytes: None,
                    net_tx_bytes: None,
                    block_read_bytes: None,
                    block_write_bytes: None,
                    pids: None,
                }],
            )
            .await
            .unwrap();
        }
        let history = db
            .container_history(&ContainerHistoryQuery {
                container_id: "abcdef123456".into(),
                seconds: 3600,
            })
            .await
            .unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].cpu_percent, Some(20.0));

        db.clear_history().await.unwrap();
        assert!(db
            .container_history(&ContainerHistoryQuery {
                container_id: "abcdef123456".into(),
                seconds: 3600,
            })
            .await
            .unwrap()
            .is_empty());
        assert_eq!(db.docker_config().await.unwrap(), cfg);
    }
}
