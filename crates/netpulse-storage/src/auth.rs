use super::*;

impl Storage {
    pub(super) async fn init_auth(&self) -> Result<()> {
        sqlx::raw_sql(
            "CREATE TABLE IF NOT EXISTS auth_config(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS auth_sessions(id TEXT PRIMARY KEY,token_hash TEXT NOT NULL UNIQUE,username TEXT NOT NULL,created_at INTEGER NOT NULL,last_used_at INTEGER NOT NULL,expires_at INTEGER NOT NULL,peer_ip TEXT);
            CREATE INDEX IF NOT EXISTS auth_sessions_exp ON auth_sessions(expires_at);
            CREATE TABLE IF NOT EXISTS api_tokens(id TEXT PRIMARY KEY,name TEXT NOT NULL,prefix TEXT NOT NULL,token_hash TEXT NOT NULL UNIQUE,created_at INTEGER NOT NULL,last_used_at INTEGER,expires_at INTEGER);
            PRAGMA user_version=7;",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn auth_config(&self) -> Result<AuthConfig> {
        let data: Option<String> = sqlx::query_scalar("SELECT data FROM auth_config WHERE id=1")
            .fetch_optional(&self.pool)
            .await?;
        let cfg = match data {
            Some(s) => serde_json::from_str(&s)
                .map_err(|e| sqlx::Error::Protocol(format!("Invalid auth configuration: {e}")))?,
            None => AuthConfig::default(),
        };
        validate_auth_config(&cfg).map_err(sqlx::Error::Protocol)?;
        Ok(cfg)
    }

    pub async fn save_auth_config(&self, cfg: &AuthConfig) -> Result<()> {
        validate_auth_config(cfg).map_err(sqlx::Error::Protocol)?;
        sqlx::query(
            "INSERT INTO auth_config(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
        )
        .bind(serde_json::to_string(cfg).unwrap())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn replace_auth_config(
        &self,
        cfg: &AuthConfig,
        invalidate: bool,
        keep_id: Option<&str>,
    ) -> Result<()> {
        validate_auth_config(cfg).map_err(sqlx::Error::Protocol)?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT INTO auth_config(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data").bind(serde_json::to_string(cfg).unwrap()).execute(&mut *tx).await?;
        if invalidate {
            sqlx::query("DELETE FROM auth_sessions WHERE ? IS NULL OR id != ?")
                .bind(keep_id)
                .bind(keep_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM api_tokens")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE auth_sessions SET username=?")
                .bind(&cfg.username)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
    pub async fn create_session(
        &self,
        id: &str,
        token_hash: &str,
        username: &str,
        expires_at: i64,
        peer_ip: Option<&str>,
    ) -> Result<()> {
        let ts = now();
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM auth_sessions WHERE expires_at <= ?")
            .bind(ts)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO auth_sessions(id,token_hash,username,created_at,last_used_at,expires_at,peer_ip) VALUES(?,?,?,?,?,?,?)",
        )
        .bind(id)
        .bind(token_hash)
        .bind(username)
        .bind(ts)
        .bind(ts)
        .bind(expires_at)
        .bind(peer_ip)
        .execute(&mut *tx)
        .await?;
        // Keep at most 128 active sessions, evicting the oldest.
        sqlx::query(
            "DELETE FROM auth_sessions WHERE id NOT IN (SELECT id FROM auth_sessions ORDER BY last_used_at DESC LIMIT 128)",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn lookup_session(&self, token_hash: &str) -> Result<Option<(String, String)>> {
        let ts = now();
        let row =
            sqlx::query("SELECT id,username,expires_at FROM auth_sessions WHERE token_hash=?")
                .bind(token_hash)
                .fetch_optional(&self.pool)
                .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let id: String = row.get("id");
        let expires_at: i64 = row.get("expires_at");
        if expires_at <= ts {
            sqlx::query("DELETE FROM auth_sessions WHERE id=?")
                .bind(&id)
                .execute(&self.pool)
                .await?;
            return Ok(None);
        }
        let username: String = row.get("username");
        sqlx::query("UPDATE auth_sessions SET last_used_at=? WHERE id=? AND last_used_at < ?")
            .bind(ts)
            .bind(&id)
            .bind(ts - 30)
            .execute(&self.pool)
            .await?;
        Ok(Some((id, username)))
    }

    pub async fn list_sessions(&self, current_id: Option<&str>) -> Result<Vec<SessionSummary>> {
        let ts = now();
        sqlx::query("DELETE FROM auth_sessions WHERE expires_at <= ?")
            .bind(ts)
            .execute(&self.pool)
            .await?;
        let rows = sqlx::query(
            "SELECT id,username,created_at,last_used_at,expires_at,peer_ip FROM auth_sessions ORDER BY last_used_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let id: String = r.get("id");
                SessionSummary {
                    current: current_id == Some(id.as_str()),
                    id,
                    username: r.get("username"),
                    created_at: r.get("created_at"),
                    last_used_at: r.get("last_used_at"),
                    expires_at: r.get("expires_at"),
                    peer_ip: r.get("peer_ip"),
                }
            })
            .collect())
    }

    pub async fn revoke_session(&self, id: &str) -> Result<bool> {
        let res = sqlx::query("DELETE FROM auth_sessions WHERE id=?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn revoke_other_sessions(&self, keep_id: Option<&str>) -> Result<()> {
        match keep_id {
            Some(id) => {
                sqlx::query("DELETE FROM auth_sessions WHERE id != ?")
                    .bind(id)
                    .execute(&self.pool)
                    .await?;
            }
            None => {
                sqlx::query("DELETE FROM auth_sessions")
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn create_api_token(
        &self,
        summary: &ApiTokenSummary,
        token_hash: &str,
    ) -> Result<()> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM api_tokens")
            .fetch_one(&self.pool)
            .await?;
        if count >= 16 {
            return Err(sqlx::Error::Protocol(
                "At most 16 API tokens are supported".into(),
            ));
        }
        sqlx::query(
            "INSERT INTO api_tokens(id,name,prefix,token_hash,created_at,last_used_at,expires_at) VALUES(?,?,?,?,?,?,?)",
        )
        .bind(&summary.id)
        .bind(&summary.name)
        .bind(&summary.prefix)
        .bind(token_hash)
        .bind(summary.created_at)
        .bind(summary.last_used_at)
        .bind(summary.expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn lookup_api_token(&self, token_hash: &str) -> Result<bool> {
        let ts = now();
        let row = sqlx::query("SELECT id,expires_at FROM api_tokens WHERE token_hash=?")
            .bind(token_hash)
            .fetch_optional(&self.pool)
            .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        let id: String = row.get("id");
        let expires_at: Option<i64> = row.get("expires_at");
        if expires_at.is_some_and(|exp| exp <= ts) {
            return Ok(false);
        }
        sqlx::query("UPDATE api_tokens SET last_used_at=? WHERE id=? AND (last_used_at IS NULL OR last_used_at < ?)")
            .bind(ts)
            .bind(&id)
            .bind(ts-30)
            .execute(&self.pool)
            .await?;
        Ok(true)
    }

    pub async fn list_api_tokens(&self) -> Result<Vec<ApiTokenSummary>> {
        let rows = sqlx::query(
            "SELECT id,name,prefix,created_at,last_used_at,expires_at FROM api_tokens ORDER BY created_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ApiTokenSummary {
                id: r.get("id"),
                name: r.get("name"),
                prefix: r.get("prefix"),
                created_at: r.get("created_at"),
                last_used_at: r.get("last_used_at"),
                expires_at: r.get("expires_at"),
            })
            .collect())
    }

    pub async fn revoke_api_token(&self, id: &str) -> Result<bool> {
        let res = sqlx::query("DELETE FROM api_tokens WHERE id=?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sessions_and_api_tokens_persist_and_survive_clear_history() {
        let db = Storage::open(Path::new(":memory:")).await.unwrap();
        let cfg = AuthConfig {
            enabled: true,
            username: "admin".into(),
            password_hash: Some("hash".into()),
            session_ttl_secs: 3600,
            allowed_origins: vec!["https://netpulse.local".into()],
        };
        db.save_auth_config(&cfg).await.unwrap();
        assert_eq!(db.auth_config().await.unwrap(), cfg);

        db.create_session("s1", "h1", "admin", now() + 3600, Some("127.0.0.1"))
            .await
            .unwrap();
        assert_eq!(
            db.lookup_session("h1").await.unwrap(),
            Some(("s1".into(), "admin".into()))
        );

        let token = ApiTokenSummary {
            id: "t1".into(),
            name: "CI script".into(),
            prefix: "npapi_1234".into(),
            created_at: now(),
            last_used_at: None,
            expires_at: Some(now() + 86400),
        };
        db.create_api_token(&token, "thash1").await.unwrap();
        assert!(db.lookup_api_token("thash1").await.unwrap());

        db.clear_history().await.unwrap();
        assert_eq!(db.auth_config().await.unwrap(), cfg);
        assert!(db.lookup_session("h1").await.unwrap().is_some());
        assert!(db.lookup_api_token("thash1").await.unwrap());

        assert!(db.revoke_session("s1").await.unwrap());
        assert!(db.lookup_session("h1").await.unwrap().is_none());
        assert!(db.revoke_api_token("t1").await.unwrap());
        assert!(!db.lookup_api_token("thash1").await.unwrap());
    }
}
