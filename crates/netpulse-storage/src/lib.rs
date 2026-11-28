mod agents;
mod alerts;
mod auth;
mod docker;
mod infrastructure;
mod telemetry;
use netpulse_common::*;
use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
    Row, SqlitePool,
};
use std::path::Path;

#[derive(Clone)]
pub struct Storage {
    pool: SqlitePool,
}
type Result<T> = std::result::Result<T, sqlx::Error>;
impl Storage {
    pub async fn open(path: &Path) -> Result<Self> {
        let opts = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await?;
        let schema: i64 = sqlx::query_scalar("PRAGMA user_version")
            .fetch_one(&pool)
            .await?;
        if schema > 7 {
            return Err(sqlx::Error::Protocol(
                "This database was created by a newer NetPulse version".into(),
            ));
        }
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS samples (id INTEGER PRIMARY KEY, timestamp INTEGER NOT NULL, interface TEXT NOT NULL, download REAL, upload REAL, latency REAL, packet_loss REAL, received INTEGER NOT NULL, transmitted INTEGER NOT NULL); CREATE INDEX IF NOT EXISTS samples_time ON samples(interface,timestamp); CREATE TABLE IF NOT EXISTS devices (ip TEXT NOT NULL, interface TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(ip,interface)); CREATE TABLE IF NOT EXISTS events (id INTEGER PRIMARY KEY, timestamp INTEGER NOT NULL, kind TEXT NOT NULL, message TEXT NOT NULL); CREATE TABLE IF NOT EXISTS diagnostics (id INTEGER PRIMARY KEY, timestamp INTEGER NOT NULL, data TEXT NOT NULL); CREATE INDEX IF NOT EXISTS diagnostics_time ON diagnostics(timestamp); CREATE TABLE IF NOT EXISTS settings (id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL);").execute(&pool).await?;
        let storage = Self { pool };
        storage.init_telemetry().await?;
        storage.init_infrastructure().await?;
        storage.init_alerts().await?;
        storage.init_agents().await?;
        storage.init_docker().await?;
        storage.init_auth().await?;
        Ok(storage)
    }
    pub async fn settings(&self) -> Result<Settings> {
        let s: Option<String> = sqlx::query_scalar("SELECT data FROM settings WHERE id=1")
            .fetch_optional(&self.pool)
            .await?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok())
            .filter(|s: &Settings| s.validate().is_ok())
            .unwrap_or_default())
    }
    pub async fn save_settings(&self, s: &Settings) -> Result<()> {
        sqlx::query("INSERT INTO settings(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data").bind(serde_json::to_string(s).unwrap()).execute(&self.pool).await?;
        Ok(())
    }
    pub async fn sample(&self, s: &Sample) -> Result<()> {
        sqlx::query("INSERT INTO samples(timestamp,interface,download,upload,latency,packet_loss,received,transmitted) VALUES(?,?,?,?,?,?,?,?)").bind(s.timestamp).bind(&s.interface).bind(s.download).bind(s.upload).bind(s.latency).bind(s.packet_loss).bind(s.received.min(i64::MAX as u64) as i64).bind(s.transmitted.min(i64::MAX as u64) as i64).execute(&self.pool).await?;
        Ok(())
    }
    pub async fn history(&self, interface: &str, seconds: i64) -> Result<Vec<Sample>> {
        let bucket = (seconds / 600).max(1);
        let rows = sqlx::query("SELECT MAX(timestamp) AS timestamp, AVG(download) AS download, AVG(upload) AS upload, AVG(latency) AS latency, AVG(packet_loss) AS packet_loss, MAX(received) AS received, MAX(transmitted) AS transmitted FROM samples WHERE interface=? AND timestamp>=? GROUP BY timestamp / ? ORDER BY timestamp LIMIT 601").bind(interface).bind(now()-seconds).bind(bucket).fetch_all(&self.pool).await?;
        Ok(rows
            .iter()
            .map(|r| Sample {
                timestamp: r.get("timestamp"),
                interface: interface.into(),
                download: r.get("download"),
                upload: r.get("upload"),
                latency: r.get("latency"),
                packet_loss: r.get("packet_loss"),
                received: r.get::<i64, _>("received") as u64,
                transmitted: r.get::<i64, _>("transmitted") as u64,
            })
            .collect())
    }
    pub async fn diagnostic(&self, d: &Diagnostic) -> Result<()> {
        sqlx::query("INSERT INTO diagnostics(timestamp,data) VALUES(?,?)")
            .bind(d.timestamp)
            .bind(serde_json::to_string(d).unwrap())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
    pub async fn latest_diagnostic(&self) -> Result<Option<Diagnostic>> {
        let s: Option<String> =
            sqlx::query_scalar("SELECT data FROM diagnostics ORDER BY id DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok()))
    }
    pub async fn diagnostic_history(&self, seconds: i64) -> Result<Vec<Diagnostic>> {
        let rows:Vec<String>=sqlx::query_scalar("SELECT data FROM (SELECT id,data,timestamp FROM diagnostics WHERE timestamp>=? ORDER BY id DESC LIMIT 600) ORDER BY timestamp,id").bind(now()-seconds).fetch_all(&self.pool).await?;
        Ok(rows
            .iter()
            .filter_map(|s| serde_json::from_str(s).ok())
            .collect())
    }
    pub async fn devices(&self) -> Result<Vec<Device>> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT data FROM devices ORDER BY ip")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .iter()
            .filter_map(|s| serde_json::from_str(s).ok())
            .collect())
    }
    pub async fn device(&self, d: &Device) -> Result<()> {
        sqlx::query("INSERT INTO devices(ip,interface,data) VALUES(?,?,?) ON CONFLICT(ip,interface) DO UPDATE SET data=excluded.data").bind(&d.ip).bind(&d.interface).bind(serde_json::to_string(d).unwrap()).execute(&self.pool).await?;
        Ok(())
    }
    pub async fn event(&self, kind: &str, message: &str) -> Result<()> {
        sqlx::query("INSERT INTO events(timestamp,kind,message) VALUES(?,?,?)")
            .bind(now())
            .bind(kind)
            .bind(message)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
    pub async fn events(&self) -> Result<Vec<Event>> {
        let rows =
            sqlx::query("SELECT timestamp,kind,message FROM events ORDER BY id DESC LIMIT 30")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .iter()
            .map(|r| Event {
                timestamp: r.get(0),
                kind: r.get(1),
                message: r.get(2),
            })
            .collect())
    }
    pub async fn cleanup(&self, days: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM container_samples WHERE timestamp < ?")
            .bind(now() - days * 86400)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM agent_samples WHERE timestamp < ?")
            .bind(now() - days * 86400)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM alert_events WHERE timestamp < ?")
            .bind(now() - days * 86400)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM host_samples WHERE timestamp < ?")
            .bind(now() - days * 86400)
            .execute(&mut *tx)
            .await?;
        // Average old samples into minute buckets rather than retaining one-second data forever.
        sqlx::query("CREATE TEMP TABLE aggregated AS SELECT MIN(id) AS id, MAX(timestamp) AS timestamp, interface, AVG(download) AS download, AVG(upload) AS upload, AVG(latency) AS latency, AVG(packet_loss) AS packet_loss, MAX(received) AS received, MAX(transmitted) AS transmitted FROM samples WHERE timestamp < ? GROUP BY interface,timestamp/60").bind(now()-86400).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM samples WHERE timestamp < ?")
            .bind(now() - 86400)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO samples SELECT * FROM aggregated")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DROP TABLE aggregated")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM samples WHERE timestamp < ?")
            .bind(now() - days * 86400)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM events WHERE timestamp < ? OR id NOT IN (SELECT id FROM events ORDER BY id DESC LIMIT 10000)").bind(now()-days*86400).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM diagnostics WHERE timestamp < ? OR id NOT IN (SELECT id FROM diagnostics ORDER BY id DESC LIMIT 10000)").bind(now()-days*86400).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM devices WHERE json_extract(data,'$.name') IS NULL AND json_extract(data,'$.last_seen') < ?").bind(now()-days*86400).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM flows WHERE timestamp < ?")
            .bind(now() - days * 86400)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM router_samples WHERE timestamp < ?")
            .bind(now() - days * 86400)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn clear_history(&self) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM container_samples")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM agent_samples")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM alert_events")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM host_samples")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM samples").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM events").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM diagnostics")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM flows").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM router_samples")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.pool)
            .await?;
        sqlx::query("VACUUM").execute(&self.pool).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn persistence_aggregation_and_clear_preserve_inventory() {
        let db = Storage::open(Path::new(":memory:")).await.unwrap();
        let s = Settings {
            language: "uk".into(),
            ..Default::default()
        };
        db.save_settings(&s).await.unwrap();
        assert_eq!(db.settings().await.unwrap().language, "uk");
        let timestamp = (now() - 90000) / 60 * 60;
        for (offset, speed) in [(1, 10.0), (2, 30.0)] {
            db.sample(&Sample {
                timestamp: timestamp + offset,
                interface: "eth0".into(),
                download: Some(speed),
                upload: None,
                latency: None,
                packet_loss: None,
                received: 100,
                transmitted: 0,
            })
            .await
            .unwrap();
        }
        db.cleanup(7).await.unwrap();
        let history = db.history("eth0", 172800).await.unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].download, Some(20.0));
        assert_eq!(history[0].upload, None);
        let d = Device {
            ip: "192.0.2.1".into(),
            interface: "eth0".into(),
            mac: None,
            name: Some("My router".into()),
            kind: None,
            manufacturer: None,
            status: "unknown".into(),
            first_seen: now(),
            last_seen: now(),
            source: "test".into(),
        };
        db.device(&d).await.unwrap();
        let probe = Diagnostic {
            target: "localhost".into(),
            timestamp: now(),
            latency: Some(1.5),
            jitter: Some(0.1),
            packet_loss: Some(0.0),
            checks: vec![],
        };
        db.diagnostic(&probe).await.unwrap();
        db.event("test", "recorded").await.unwrap();
        assert_eq!(db.diagnostic_history(3600).await.unwrap().len(), 1);
        db.clear_history().await.unwrap();
        assert!(db.history("eth0", 172800).await.unwrap().is_empty());
        assert!(db.events().await.unwrap().is_empty());
        assert!(db.latest_diagnostic().await.unwrap().is_none());
        assert_eq!(
            db.devices().await.unwrap()[0].name.as_deref(),
            Some("My router")
        );
        assert_eq!(db.settings().await.unwrap().language, "uk");
    }
}
