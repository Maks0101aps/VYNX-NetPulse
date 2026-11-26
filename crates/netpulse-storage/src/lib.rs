use netpulse_common::*;
use sqlx::{sqlite::{SqliteConnectOptions, SqlitePoolOptions, SqliteJournalMode}, Row, SqlitePool};
use std::{path::Path, str::FromStr};

#[derive(Clone)]
pub struct Storage { pool: SqlitePool }
type Result<T> = std::result::Result<T, sqlx::Error>;
impl Storage {
    pub async fn open(path: &Path) -> Result<Self> {
        let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?.create_if_missing(true).journal_mode(SqliteJournalMode::Wal).busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await?;
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS samples (id INTEGER PRIMARY KEY, timestamp INTEGER NOT NULL, interface TEXT NOT NULL, download REAL, upload REAL, latency REAL, packet_loss REAL, received INTEGER NOT NULL, transmitted INTEGER NOT NULL); CREATE INDEX IF NOT EXISTS samples_time ON samples(interface,timestamp); CREATE TABLE IF NOT EXISTS devices (ip TEXT NOT NULL, interface TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY(ip,interface)); CREATE TABLE IF NOT EXISTS events (id INTEGER PRIMARY KEY, timestamp INTEGER NOT NULL, kind TEXT NOT NULL, message TEXT NOT NULL); CREATE TABLE IF NOT EXISTS settings (id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL);").execute(&pool).await?;
        Ok(Self { pool })
    }
    pub async fn settings(&self) -> Result<Settings> {
        let s: Option<String> = sqlx::query_scalar("SELECT data FROM settings WHERE id=1").fetch_optional(&self.pool).await?;
        Ok(s.and_then(|s| serde_json::from_str(&s).ok()).filter(|s: &Settings| s.validate().is_ok()).unwrap_or_default())
    }
    pub async fn save_settings(&self, s: &Settings) -> Result<()> {
        sqlx::query("INSERT INTO settings(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data").bind(serde_json::to_string(s).unwrap()).execute(&self.pool).await?; Ok(())
    }
    pub async fn sample(&self, s: &Sample) -> Result<()> {
        sqlx::query("INSERT INTO samples(timestamp,interface,download,upload,latency,packet_loss,received,transmitted) VALUES(?,?,?,?,?,?,?,?)").bind(s.timestamp).bind(&s.interface).bind(s.download).bind(s.upload).bind(s.latency).bind(s.packet_loss).bind(s.received.min(i64::MAX as u64) as i64).bind(s.transmitted.min(i64::MAX as u64) as i64).execute(&self.pool).await?; Ok(())
    }
    pub async fn history(&self, interface: &str, seconds: i64) -> Result<Vec<Sample>> {
        let bucket = (seconds / 600).max(1);
        let rows = sqlx::query("SELECT MAX(timestamp) AS timestamp, AVG(download) AS download, AVG(upload) AS upload, AVG(latency) AS latency, AVG(packet_loss) AS packet_loss, MAX(received) AS received, MAX(transmitted) AS transmitted FROM samples WHERE interface=? AND timestamp>=? GROUP BY timestamp / ? ORDER BY timestamp LIMIT 601").bind(interface).bind(now()-seconds).bind(bucket).fetch_all(&self.pool).await?;
        Ok(rows.iter().map(|r| Sample { timestamp: r.get("timestamp"), interface: interface.into(), download: r.get("download"), upload: r.get("upload"), latency: r.get("latency"), packet_loss: r.get("packet_loss"), received: r.get::<i64,_>("received") as u64, transmitted: r.get::<i64,_>("transmitted") as u64 }).collect())
    }
    pub async fn devices(&self) -> Result<Vec<Device>> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT data FROM devices ORDER BY ip").fetch_all(&self.pool).await?;
        Ok(rows.iter().filter_map(|s| serde_json::from_str(s).ok()).collect())
    }
    pub async fn device(&self, d: &Device) -> Result<()> {
        sqlx::query("INSERT INTO devices(ip,interface,data) VALUES(?,?,?) ON CONFLICT(ip,interface) DO UPDATE SET data=excluded.data").bind(&d.ip).bind(&d.interface).bind(serde_json::to_string(d).unwrap()).execute(&self.pool).await?; Ok(())
    }
    pub async fn event(&self, kind: &str, message: &str) -> Result<()> {
        sqlx::query("INSERT INTO events(timestamp,kind,message) VALUES(?,?,?)").bind(now()).bind(kind).bind(message).execute(&self.pool).await?; Ok(())
    }
    pub async fn events(&self) -> Result<Vec<Event>> {
        let rows = sqlx::query("SELECT timestamp,kind,message FROM events ORDER BY id DESC LIMIT 30").fetch_all(&self.pool).await?;
        Ok(rows.iter().map(|r| Event { timestamp:r.get(0),kind:r.get(1),message:r.get(2) }).collect())
    }
    pub async fn cleanup(&self, days: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        // Average old samples into minute buckets rather than retaining one-second data forever.
        sqlx::query("CREATE TEMP TABLE aggregated AS SELECT MIN(id) AS id, MAX(timestamp) AS timestamp, interface, AVG(download) AS download, AVG(upload) AS upload, AVG(latency) AS latency, AVG(packet_loss) AS packet_loss, MAX(received) AS received, MAX(transmitted) AS transmitted FROM samples WHERE timestamp < ? GROUP BY interface,timestamp/60").bind(now()-86400).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM samples WHERE timestamp < ?").bind(now()-86400).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO samples SELECT * FROM aggregated").execute(&mut *tx).await?;
        sqlx::query("DROP TABLE aggregated").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM samples WHERE timestamp < ?").bind(now()-days*86400).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM events WHERE timestamp < ? OR id NOT IN (SELECT id FROM events ORDER BY id DESC LIMIT 10000)").bind(now()-days*86400).execute(&mut *tx).await?;
        tx.commit().await?; Ok(())
    }
    pub async fn clear_history(&self) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM samples").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM events").execute(&mut *tx).await?;
        tx.commit().await?;
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&self.pool).await?;
        sqlx::query("VACUUM").execute(&self.pool).await?; Ok(())
    }
}
