use super::{Result, Storage};
use netpulse_common::*;
use sqlx::{QueryBuilder, Row, Sqlite};

const REPORTED: &str =
    "COALESCE(SUM(CASE WHEN measurement='flow' THEN CAST(bytes AS REAL) ELSE 0.0 END),0.0)";
const ESTIMATED:&str="COALESCE(SUM(CASE WHEN measurement='sample' THEN CAST(bytes AS REAL)*sampling_rate ELSE 0.0 END),0.0)";
fn filter<'a>(b: &mut QueryBuilder<'a, Sqlite>, q: &'a FlowQuery, from: i64, to: i64) {
    b.push(" WHERE timestamp>=")
        .push_bind(from)
        .push(" AND timestamp<")
        .push_bind(to);
    if let Some(id) = &q.exporter_id {
        b.push(" AND exporter_id=").push_bind(id);
    }
    if let Some(ip) = q.endpoint {
        let ip = ip.to_string();
        b.push(" AND (src=")
            .push_bind(ip.clone())
            .push(" OR dst=")
            .push_bind(ip)
            .push(")");
    }
    if let Some(protocol) = q.protocol {
        b.push(" AND protocol=").push_bind(protocol as i64);
    }
    if let Some(port) = q.port {
        b.push(" AND (src_port=")
            .push_bind(port as i64)
            .push(" OR dst_port=")
            .push_bind(port as i64)
            .push(")");
    }
}
impl Storage {
    pub(super) async fn init_telemetry(&self) -> Result<()> {
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS telemetry_config(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS flows(id INTEGER PRIMARY KEY,timestamp INTEGER NOT NULL,export_time INTEGER,exporter_id TEXT NOT NULL,exporter_address TEXT NOT NULL,observation_domain INTEGER NOT NULL,format TEXT NOT NULL,src TEXT NOT NULL,dst TEXT NOT NULL,src_port INTEGER,dst_port INTEGER,protocol INTEGER,bytes INTEGER NOT NULL,packets INTEGER,measurement TEXT NOT NULL,sampling_rate INTEGER,input_if INTEGER,output_if INTEGER);
    CREATE INDEX IF NOT EXISTS flows_time ON flows(timestamp);
    CREATE INDEX IF NOT EXISTS flows_exporter_time ON flows(exporter_id,timestamp);
    CREATE TABLE IF NOT EXISTS router_samples(id INTEGER PRIMARY KEY,timestamp INTEGER NOT NULL,profile_id TEXT NOT NULL,if_index INTEGER NOT NULL,data TEXT NOT NULL);
    CREATE INDEX IF NOT EXISTS router_samples_time ON router_samples(profile_id,if_index,timestamp);
    PRAGMA user_version=2;").execute(&self.pool).await?;
        Ok(())
    }
    pub async fn telemetry_config(&self) -> Result<TelemetryConfig> {
        let data: Option<String> =
            sqlx::query_scalar("SELECT data FROM telemetry_config WHERE id=1")
                .fetch_optional(&self.pool)
                .await?;
        match data {
            Some(s) => {
                let config: TelemetryConfig = serde_json::from_str(&s).map_err(|_| {
                    sqlx::Error::Protocol("Invalid stored telemetry configuration".into())
                })?;
                config.validate().map_err(sqlx::Error::Protocol)?;
                Ok(config)
            }
            None => Ok(TelemetryConfig::default()),
        }
    }
    pub async fn save_telemetry_config(&self, c: &TelemetryConfig) -> Result<()> {
        sqlx::query("INSERT INTO telemetry_config(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data").bind(serde_json::to_string(c).unwrap()).execute(&self.pool).await?;
        Ok(())
    }
    pub async fn insert_flows(&self, records: &[FlowRecord]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;
        for f in records {
            // Only normalized metadata is stored; no datagram bytes or sampled packet payloads.
            sqlx::query("INSERT INTO flows(timestamp,export_time,exporter_id,exporter_address,observation_domain,format,src,dst,src_port,dst_port,protocol,bytes,packets,measurement,sampling_rate,input_if,output_if) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(f.timestamp).bind(f.export_time).bind(&f.exporter_id).bind(&f.exporter_address).bind(f.observation_domain as i64).bind(&f.format).bind(&f.src).bind(&f.dst).bind(f.src_port.map(i64::from)).bind(f.dst_port.map(i64::from)).bind(f.protocol.map(i64::from)).bind(f.bytes.min(i64::MAX as u64) as i64).bind(f.packets.map(|n|n.min(i64::MAX as u64) as i64)).bind(&f.measurement).bind(f.sampling_rate.map(i64::from)).bind(f.input_if.map(i64::from)).bind(f.output_if.map(i64::from)).execute(&mut *tx).await?;
        }
        sqlx::query("DELETE FROM flows WHERE id<=(SELECT MAX(id)-? FROM flows)")
            .bind(FLOW_RECORD_LIMIT)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn insert_router_samples(&self, samples: &[RouterSample]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for s in samples {
            sqlx::query(
                "INSERT INTO router_samples(timestamp,profile_id,if_index,data) VALUES(?,?,?,?)",
            )
            .bind(s.timestamp)
            .bind(&s.profile_id)
            .bind(s.if_index as i64)
            .bind(serde_json::to_string(s).unwrap())
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            "DELETE FROM router_samples WHERE id<=(SELECT MAX(id)-200000 FROM router_samples)",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn router_history(&self, q: &RouterHistoryQuery) -> Result<Vec<RouterSample>> {
        let rows:Vec<String>=sqlx::query_scalar("SELECT data FROM router_samples WHERE id IN (SELECT MAX(id) FROM router_samples WHERE profile_id=? AND if_index=? AND timestamp>=? GROUP BY timestamp / ?) ORDER BY timestamp LIMIT 601").bind(&q.profile_id).bind(q.if_index as i64).bind(now()-q.seconds).bind((q.seconds/600).max(1)).fetch_all(&self.pool).await?;
        Ok(rows
            .iter()
            .filter_map(|s| serde_json::from_str(s).ok())
            .collect())
    }
    async fn flow_totals(
        connection: &mut sqlx::SqliteConnection,
        q: &FlowQuery,
        from: i64,
        to: i64,
    ) -> Result<FlowTotals> {
        let mut b=QueryBuilder::<Sqlite>::new(format!("SELECT COUNT(*) AS records,{REPORTED} AS reported_bytes,{ESTIMATED} AS estimated_sample_bytes,COALESCE(SUM(CASE WHEN measurement='sample' THEN 1 ELSE 0 END),0) AS sample_records,COALESCE(SUM(CASE WHEN sampling_rate IS NULL THEN 1 ELSE 0 END),0) AS sampling_unknown FROM flows"));
        filter(&mut b, q, from, to);
        let r = b.build().fetch_one(connection).await?;
        Ok(FlowTotals {
            records: r.get("records"),
            reported_bytes: r.get("reported_bytes"),
            estimated_sample_bytes: r.get("estimated_sample_bytes"),
            sample_records: r.get("sample_records"),
            sampling_unknown: r.get("sampling_unknown"),
        })
    }
    pub async fn flow_analytics(&self, q: &FlowQuery) -> Result<FlowAnalytics> {
        let mut tx = self.pool.begin().await?;
        let to = now() + 1;
        let from = to - q.seconds;
        let current = Self::flow_totals(&mut tx, q, from, to).await?;
        let previous = Self::flow_totals(&mut tx, q, from - q.seconds, from).await?;
        let bucket = (q.seconds + 119) / 120;
        let mut b=QueryBuilder::<Sqlite>::new(format!("SELECT (timestamp/{bucket})*{bucket} AS timestamp,{REPORTED} AS reported_bytes,{ESTIMATED} AS estimated_sample_bytes FROM flows"));
        filter(&mut b, q, from, to);
        b.push(format!(
            " GROUP BY timestamp/{bucket} ORDER BY timestamp LIMIT 121"
        ));
        let series = b
            .build()
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| FlowPoint {
                timestamp: r.get("timestamp"),
                reported_bytes: r.get("reported_bytes"),
                estimated_sample_bytes: r.get("estimated_sample_bytes"),
            })
            .collect();
        let mut b=QueryBuilder::<Sqlite>::new("SELECT address,SUM(reported_sent) AS reported_sent,SUM(reported_received) AS reported_received,SUM(estimated_sent) AS estimated_sent,SUM(estimated_received) AS estimated_received,COUNT(*) AS records FROM (SELECT src AS address,CASE WHEN measurement='flow' THEN CAST(bytes AS REAL) ELSE 0.0 END AS reported_sent,0.0 AS reported_received,CASE WHEN measurement='sample' THEN CAST(bytes AS REAL)*sampling_rate ELSE 0.0 END AS estimated_sent,0.0 AS estimated_received FROM flows");
        filter(&mut b, q, from, to);
        b.push(" UNION ALL SELECT dst AS address,0.0,CASE WHEN measurement='flow' THEN CAST(bytes AS REAL) ELSE 0.0 END,0.0,CASE WHEN measurement='sample' THEN CAST(bytes AS REAL)*sampling_rate ELSE 0.0 END FROM flows");
        filter(&mut b, q, from, to);
        b.push(") GROUP BY address ORDER BY reported_sent+reported_received+estimated_sent+estimated_received DESC,address LIMIT 20");
        let endpoints = b
            .build()
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| EndpointTraffic {
                address: r.get("address"),
                reported_sent: r.get("reported_sent"),
                reported_received: r.get("reported_received"),
                estimated_sent: r.get("estimated_sent"),
                estimated_received: r.get("estimated_received"),
                records: r.get("records"),
            })
            .collect();
        let mut b=QueryBuilder::<Sqlite>::new(format!("SELECT protocol,{REPORTED} AS reported_bytes,{ESTIMATED} AS estimated_sample_bytes,COUNT(*) AS records FROM flows"));
        filter(&mut b, q, from, to);
        b.push(" GROUP BY protocol ORDER BY reported_bytes+estimated_sample_bytes DESC LIMIT 32");
        let protocols = b
            .build()
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| ProtocolTraffic {
                protocol: r.get::<Option<i64>, _>("protocol").map(|n| n as u8),
                reported_bytes: r.get("reported_bytes"),
                estimated_sample_bytes: r.get("estimated_sample_bytes"),
                records: r.get("records"),
            })
            .collect();
        let mut b=QueryBuilder::<Sqlite>::new(format!("SELECT src,dst,protocol,{REPORTED} AS reported_bytes,{ESTIMATED} AS estimated_sample_bytes,COUNT(*) AS records FROM flows"));
        filter(&mut b, q, from, to);
        b.push(" GROUP BY src,dst,protocol ORDER BY reported_bytes+estimated_sample_bytes DESC,src,dst LIMIT 20");
        let conversations = b
            .build()
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| Conversation {
                src: r.get("src"),
                dst: r.get("dst"),
                protocol: r.get::<Option<i64>, _>("protocol").map(|n| n as u8),
                reported_bytes: r.get("reported_bytes"),
                estimated_sample_bytes: r.get("estimated_sample_bytes"),
                records: r.get("records"),
            })
            .collect();
        let mut b = QueryBuilder::<Sqlite>::new("SELECT * FROM flows");
        filter(&mut b, q, from, to);
        b.push(" ORDER BY timestamp DESC,id DESC LIMIT ")
            .push_bind(q.limit)
            .push(" OFFSET ")
            .push_bind(q.offset);
        let records = b
            .build()
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| FlowRecord {
                timestamp: r.get("timestamp"),
                export_time: r.get("export_time"),
                exporter_id: r.get("exporter_id"),
                exporter_address: r.get("exporter_address"),
                observation_domain: r.get::<i64, _>("observation_domain") as u32,
                format: r.get("format"),
                src: r.get("src"),
                dst: r.get("dst"),
                src_port: r.get::<Option<i64>, _>("src_port").map(|v| v as u16),
                dst_port: r.get::<Option<i64>, _>("dst_port").map(|v| v as u16),
                protocol: r.get::<Option<i64>, _>("protocol").map(|v| v as u8),
                bytes: r.get::<i64, _>("bytes") as u64,
                packets: r.get::<Option<i64>, _>("packets").map(|v| v as u64),
                measurement: r.get("measurement"),
                sampling_rate: r.get::<Option<i64>, _>("sampling_rate").map(|v| v as u32),
                input_if: r.get::<Option<i64>, _>("input_if").map(|v| v as u32),
                output_if: r.get::<Option<i64>, _>("output_if").map(|v| v as u32),
            })
            .collect();
        let retained =
            sqlx::query("SELECT COUNT(*) AS records,MIN(timestamp) AS oldest FROM flows")
                .fetch_one(&mut *tx)
                .await?;
        let change = (previous.reported_bytes > 0.0).then(|| {
            (current.reported_bytes - previous.reported_bytes) / previous.reported_bytes * 100.0
        });
        tx.commit().await?;
        Ok(FlowAnalytics {
            from,
            to,
            bucket_secs: bucket,
            matched_records: current.records,
            current,
            previous,
            reported_change_pct: change,
            series,
            endpoints,
            protocols,
            conversations,
            records,
            retained_records: retained.get("records"),
            retained_since: retained.get("oldest"),
            record_limit: FLOW_RECORD_LIMIT,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[tokio::test]
    async fn analytics_keep_samples_separate_and_filter_before_aggregation() {
        let db = Storage::open(Path::new(":memory:")).await.unwrap();
        let config = TelemetryConfig::default();
        db.save_telemetry_config(&config).await.unwrap();
        let mut f = FlowRecord {
            timestamp: now(),
            export_time: None,
            exporter_id: "a".into(),
            exporter_address: "127.0.0.1:1234".into(),
            observation_domain: 0,
            format: "netflow5".into(),
            src: "192.0.2.1".into(),
            dst: "198.51.100.2".into(),
            src_port: Some(50000),
            dst_port: Some(443),
            protocol: Some(6),
            bytes: 1000,
            packets: Some(10),
            measurement: "flow".into(),
            sampling_rate: Some(1),
            input_if: None,
            output_if: None,
        };
        db.insert_flows(&[f.clone()]).await.unwrap();
        f.timestamp = now() - 400;
        f.bytes = 500;
        db.insert_flows(&[f.clone()]).await.unwrap();
        f.timestamp = now();
        f.measurement = "sample".into();
        f.format = "sflow5".into();
        f.bytes = 100;
        f.sampling_rate = Some(100);
        db.insert_flows(&[f.clone()]).await.unwrap();
        let q = FlowQuery {
            seconds: 300,
            exporter_id: Some("a".into()),
            ..Default::default()
        };
        let a = db.flow_analytics(&q).await.unwrap();
        assert_eq!(a.current.records, 2);
        assert_eq!(a.current.reported_bytes, 1000.0);
        assert_eq!(a.reported_change_pct, Some(100.0));
        assert_eq!(a.current.estimated_sample_bytes, 10000.0);
        assert_eq!(
            a.endpoints
                .iter()
                .find(|e| e.address == "192.0.2.1")
                .unwrap()
                .reported_sent,
            1000.0
        );
        assert_eq!(
            db.flow_analytics(&FlowQuery {
                port: Some(53),
                ..q.clone()
            })
            .await
            .unwrap()
            .current
            .records,
            0
        );
        assert_eq!(
            db.flow_analytics(&FlowQuery {
                endpoint: Some("203.0.113.1".parse().unwrap()),
                ..q
            })
            .await
            .unwrap()
            .current
            .records,
            0
        );
        db.clear_history().await.unwrap();
        assert_eq!(
            db.flow_analytics(&FlowQuery::default())
                .await
                .unwrap()
                .retained_records,
            0
        );
        assert_eq!(db.telemetry_config().await.unwrap(), config);
    }
}

#[cfg(test)]
mod upgrade_tests {
    use super::*;
    use sqlx::{sqlite::SqliteConnectOptions, Connection};
    #[tokio::test]
    async fn version_one_preferences_and_history_survive_schema_upgrade() {
        let path = std::env::temp_dir().join(format!(
            "netpulse-v1-upgrade-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut old = sqlx::SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        sqlx::raw_sql("CREATE TABLE settings(id INTEGER PRIMARY KEY,data TEXT NOT NULL); CREATE TABLE samples(id INTEGER PRIMARY KEY,timestamp INTEGER NOT NULL,interface TEXT NOT NULL,download REAL,upload REAL,latency REAL,packet_loss REAL,received INTEGER NOT NULL,transmitted INTEGER NOT NULL);").execute(&mut old).await.unwrap();
        sqlx::query("INSERT INTO settings(id,data) VALUES(1,?)")
            .bind(
                serde_json::to_string(&Settings {
                    language: "uk".into(),
                    ..Default::default()
                })
                .unwrap(),
            )
            .execute(&mut old)
            .await
            .unwrap();
        sqlx::query("INSERT INTO samples(timestamp,interface,download,received,transmitted) VALUES(?,'eth0',12.5,100,50)").bind(now()).execute(&mut old).await.unwrap();
        old.close().await.unwrap();
        let storage = Storage::open(&path).await.unwrap();
        assert_eq!(storage.settings().await.unwrap().language, "uk");
        assert_eq!(
            storage.history("eth0", 3600).await.unwrap()[0].download,
            Some(12.5)
        );
        assert!(!storage.telemetry_config().await.unwrap().collector.enabled);
        storage.pool.close().await;
        std::fs::remove_file(path).unwrap();
    }
}
