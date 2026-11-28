use super::*;
impl Storage {
    pub(super) async fn init_alerts(&self) -> Result<()> {
        sqlx::raw_sql("CREATE TABLE IF NOT EXISTS alert_config(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS alert_events(id INTEGER PRIMARY KEY AUTOINCREMENT,timestamp INTEGER NOT NULL,data TEXT NOT NULL);
        CREATE INDEX IF NOT EXISTS alert_events_time ON alert_events(timestamp);
        PRAGMA user_version=4;").execute(&self.pool).await?;
        Ok(())
    }
    pub async fn alert_rules(&self) -> Result<Vec<AlertRule>> {
        let data: Option<String> = sqlx::query_scalar("SELECT data FROM alert_config WHERE id=1")
            .fetch_optional(&self.pool)
            .await?;
        let rules = match data {
            Some(s) => serde_json::from_str(&s)
                .map_err(|e| sqlx::Error::Protocol(format!("Invalid alert configuration: {e}")))?,
            None => Vec::new(),
        };
        validate_alert_rules(&rules).map_err(sqlx::Error::Protocol)?;
        Ok(rules)
    }
    /// Configuration and cancellation events commit together; events keep their original rule names.
    pub async fn save_alert_changes(
        &self,
        rules: Option<&[AlertRule]>,
        events: &[AlertEvent],
    ) -> Result<Vec<AlertEvent>> {
        if rules.is_none() && events.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(rules) = rules {
            validate_alert_rules(rules).map_err(sqlx::Error::Protocol)?;
        }
        let mut tx = self.pool.begin().await?;
        if let Some(rules) = rules {
            sqlx::query("INSERT INTO alert_config(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data").bind(serde_json::to_string(rules).unwrap()).execute(&mut *tx).await?;
        }
        let mut stored = Vec::new();
        for event in events {
            let id = sqlx::query("INSERT INTO alert_events(timestamp,data) VALUES(?,?)")
                .bind(event.timestamp)
                .bind(serde_json::to_string(event).unwrap())
                .execute(&mut *tx)
                .await?
                .last_insert_rowid();
            let mut event = event.clone();
            event.id = id;
            stored.push(event);
        }
        sqlx::query("DELETE FROM alert_events WHERE id <= (SELECT id FROM alert_events ORDER BY id DESC LIMIT 1 OFFSET 10000)").execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(stored)
    }
    pub async fn alert_history(&self, q: &AlertHistoryQuery) -> Result<Vec<AlertEvent>> {
        let rows = sqlx::query(
            "SELECT id,data FROM alert_events WHERE (? IS NULL OR id < ?) ORDER BY id DESC LIMIT ?",
        )
        .bind(q.before_id)
        .bind(q.before_id)
        .bind(q.limit)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                let mut e: AlertEvent = serde_json::from_str(r.get::<&str, _>("data"))
                    .map_err(|e| sqlx::Error::Protocol(e.to_string()))?;
                e.id = r.get("id");
                Ok(e)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn history_uses_stable_cursors_and_preserves_original_rule_context() {
        let db = Storage::open(Path::new(":memory:")).await.unwrap();
        let rule = AlertRule {
            id: "capacity".into(),
            name: "Original disk name".into(),
            enabled: true,
            metric: AlertMetric::Disk,
            mount: Some("/data".into()),
            threshold: 90.0,
            recovery: 80.0,
            duration_secs: 5,
        };
        let events: Vec<_> = (0..103)
            .map(|_| AlertEvent {
                id: 0,
                timestamp: now(),
                rule_id: rule.id.clone(),
                name: rule.name.clone(),
                metric: rule.metric.clone(),
                mount: rule.mount.clone(),
                transition: "firing".into(),
                value: Some(91.0),
                threshold: rule.threshold,
                recovery: rule.recovery,
            })
            .collect();
        db.save_alert_changes(Some(std::slice::from_ref(&rule)), &events)
            .await
            .unwrap();
        let first = db
            .alert_history(&AlertHistoryQuery::default())
            .await
            .unwrap();
        assert_eq!(first.len(), 50);
        let second = db
            .alert_history(&AlertHistoryQuery {
                before_id: Some(first.last().unwrap().id),
                limit: 100,
            })
            .await
            .unwrap();
        assert_eq!(second.len(), 53);
        assert!(second.iter().all(|e| e.id < first.last().unwrap().id));
        let mut changed = rule;
        changed.name = "Changed name".into();
        db.save_alert_changes(Some(&[changed.clone()]), &[])
            .await
            .unwrap();
        assert_eq!(
            db.alert_history(&AlertHistoryQuery::default())
                .await
                .unwrap()[0]
                .name,
            "Original disk name"
        );
        assert_eq!(
            db.alert_history(&AlertHistoryQuery::default())
                .await
                .unwrap()[0]
                .mount
                .as_deref(),
            Some("/data")
        );
        db.clear_history().await.unwrap();
        let inserted = db.save_alert_changes(None, &events[..1]).await.unwrap();
        assert!(inserted[0].id > first[0].id);
        assert_eq!(db.alert_rules().await.unwrap(), vec![changed]);
        sqlx::query("UPDATE alert_events SET timestamp=?")
            .bind(now() - 8 * 86400)
            .execute(&db.pool)
            .await
            .unwrap();
        db.cleanup(7).await.unwrap();
        assert!(db
            .alert_history(&AlertHistoryQuery::default())
            .await
            .unwrap()
            .is_empty());
    }
}
