use crate::Engine;
use base64::{engine::general_purpose::STANDARD_NO_PAD, Engine as _};
use netpulse_common::*;
use ring::pbkdf2;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::{
    collections::HashMap,
    net::IpAddr,
    num::NonZeroU32,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::{Mutex, RwLock, Semaphore};

const PBKDF2_ITERATIONS: u32 = 600_000;

#[derive(Debug)]
pub enum AuthError {
    Unauthorized(String),
    Forbidden(String),
    RateLimited(u64),
    BadRequest(String),
    Storage(String),
}

impl AuthError {
    pub fn message(&self) -> String {
        match self {
            Self::Unauthorized(m) | Self::Forbidden(m) | Self::BadRequest(m) | Self::Storage(m) => {
                m.clone()
            }
            Self::RateLimited(secs) => {
                format!("Too many failed login attempts; retry in {secs} seconds")
            }
        }
    }
}

struct FailRecord {
    count: u32,
    window_start: Instant,
    blocked_until: Option<Instant>,
}

#[derive(Default)]
struct RateLimiter {
    entries: HashMap<IpAddr, FailRecord>,
}

impl RateLimiter {
    fn check(&mut self, ip: IpAddr, now_inst: Instant) -> Result<(), u64> {
        let key = ip.to_canonical();
        if let Some(rec) = self.entries.get(&key) {
            if let Some(until) = rec.blocked_until {
                if until > now_inst {
                    return Err(until.saturating_duration_since(now_inst).as_secs().max(1));
                }
            }
        }
        Ok(())
    }

    fn record_failure(&mut self, ip: IpAddr, now_inst: Instant) {
        let key = ip.to_canonical();
        if self.entries.len() >= 1024 && !self.entries.contains_key(&key) {
            self.entries.retain(|_, v| {
                now_inst.saturating_duration_since(v.window_start) < Duration::from_secs(120)
            });
            if self.entries.len() >= 1024 {
                self.entries.clear();
            }
        }
        let rec = self.entries.entry(key).or_insert(FailRecord {
            count: 0,
            window_start: now_inst,
            blocked_until: None,
        });
        if now_inst.saturating_duration_since(rec.window_start) > Duration::from_secs(60) {
            rec.count = 0;
            rec.window_start = now_inst;
            rec.blocked_until = None;
        }
        rec.count = rec.count.saturating_add(1);
        if rec.count >= 5 {
            rec.blocked_until = Some(now_inst + Duration::from_secs(60));
        }
    }

    fn clear(&mut self, ip: IpAddr) {
        self.entries.remove(&ip.to_canonical());
    }
}

pub(crate) struct AuthState {
    config: RwLock<AuthConfig>,
    limiter: Mutex<RateLimiter>,
    login_work: Arc<Semaphore>,
}

impl AuthState {
    pub(crate) fn new(config: AuthConfig) -> Self {
        Self {
            config: RwLock::new(config),
            limiter: Mutex::new(RateLimiter::default()),
            login_work: Arc::new(Semaphore::new(4)),
        }
    }
}

pub fn hash_password(password: &str) -> Result<String, String> {
    validate_password_strength(password)?;
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).map_err(|e| format!("Random generator failed: {e}"))?;
    let mut dk = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(PBKDF2_ITERATIONS).unwrap(),
        &salt,
        password.as_bytes(),
        &mut dk,
    );
    Ok(format!(
        "$pbkdf2-sha256${PBKDF2_ITERATIONS}${}${}",
        STANDARD_NO_PAD.encode(salt),
        STANDARD_NO_PAD.encode(dk)
    ))
}

pub fn verify_password(stored: &str, password: &str) -> bool {
    if password.len() > 256 {
        return false;
    }
    let parts: Vec<&str> = stored.split('$').collect();
    if parts.len() != 5 || !parts[0].is_empty() || parts[1] != "pbkdf2-sha256" {
        return false;
    }
    let Ok(iterations) = parts[2].parse::<u32>() else {
        return false;
    };
    let Some(iterations) =
        NonZeroU32::new(iterations).filter(|i| (10_000..=1_000_000).contains(&i.get()))
    else {
        return false;
    };
    let Ok(salt) = STANDARD_NO_PAD.decode(parts[3]) else {
        return false;
    };
    let Ok(expected) = STANDARD_NO_PAD.decode(parts[4]) else {
        return false;
    };
    if salt.len() < 8 || expected.len() != 32 {
        return false;
    }
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iterations,
        &salt,
        password.as_bytes(),
        &expected,
    )
    .is_ok()
}

fn sha256_hex(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}

fn random_hex(bytes_len: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes_len];
    getrandom::getrandom(&mut buf).map_err(|e| format!("Random generator failed: {e}"))?;
    Ok(hex::encode(buf))
}

impl Engine {
    pub async fn is_auth_enabled(&self) -> bool {
        self.auth.config.read().await.enabled
    }

    pub async fn auth_allowed_origins(&self) -> Vec<String> {
        self.auth.config.read().await.allowed_origins.clone()
    }

    pub async fn bootstrap_auth_from_env(&self) -> Result<(), String> {
        let Ok(password) = std::env::var("NETPULSE_ADMIN_PASSWORD") else {
            return Ok(());
        };
        if password.is_empty() {
            return Ok(());
        }
        let username = std::env::var("NETPULSE_ADMIN_USER")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "admin".into());
        if !valid_username(&username) {
            return Err("NETPULSE_ADMIN_USER is invalid".into());
        }
        let _write = self.write_lock.lock().await;
        let current = self.auth.config.read().await.clone();
        if current.password_hash.is_some() && current.enabled {
            return Ok(());
        }
        let hash = tokio::task::spawn_blocking(move || hash_password(&password))
            .await
            .map_err(|e| e.to_string())??;
        let next = AuthConfig {
            enabled: true,
            username,
            password_hash: Some(hash),
            ..current
        };
        validate_auth_config(&next)?;
        self.storage
            .replace_auth_config(&next, true, None)
            .await
            .map_err(|e| e.to_string())?;
        *self.auth.config.write().await = next;
        Ok(())
    }

    pub async fn auth_status(
        &self,
        authenticated: bool,
        session_username: Option<String>,
        remote_mode: bool,
        tls_enabled: bool,
    ) -> AuthStatus {
        let cfg = self.auth.config.read().await.clone();
        let active_sessions = if authenticated || !cfg.enabled {
            self.storage
                .list_sessions(None)
                .await
                .map(|s| s.len())
                .unwrap_or(0)
        } else {
            0
        };
        AuthStatus {
            auth_enabled: cfg.enabled,
            authenticated,
            username: if cfg.enabled {
                session_username.or_else(|| authenticated.then(|| cfg.username.clone()))
            } else {
                Some(cfg.username)
            },
            has_password: cfg.password_hash.is_some(),
            remote_mode,
            tls_enabled,
            session_ttl_secs: cfg.session_ttl_secs,
            allowed_origins: if authenticated || !cfg.enabled {
                cfg.allowed_origins
            } else {
                Vec::new()
            },
            active_sessions,
        }
    }

    pub async fn login(
        &self,
        input: LoginInput,
        peer_ip: Option<IpAddr>,
    ) -> Result<(String, String, i64), AuthError> {
        if !valid_username(&input.username)
            || input.password.len() > 256
            || input.password.is_empty()
        {
            return Err(AuthError::Unauthorized(
                "Invalid username or password".into(),
            ));
        }
        let permit = self
            .auth
            .login_work
            .clone()
            .try_acquire_owned()
            .map_err(|_| AuthError::RateLimited(1))?;
        let now_inst = Instant::now();
        if let Some(ip) = peer_ip {
            let mut limiter = self.auth.limiter.lock().await;
            if let Err(retry) = limiter.check(ip, now_inst) {
                return Err(AuthError::RateLimited(retry));
            }
            // Reserve an attempt before expensive work; parallel requests cannot bypass the limit.
            limiter.record_failure(ip, now_inst);
        }

        let cfg = self.auth.config.read().await.clone();
        if !cfg.enabled {
            return Err(AuthError::BadRequest(
                "Authentication is not enabled".into(),
            ));
        }
        let Some(stored_hash) = cfg.password_hash.clone() else {
            return Err(AuthError::BadRequest(
                "Admin password is not configured".into(),
            ));
        };

        let expected_user = cfg.username.clone();
        let presented_user = input.username;
        let presented_pw = input.password;

        let ok = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let user_ok = bool::from(expected_user.as_bytes().ct_eq(presented_user.as_bytes()));
            let pw_ok = verify_password(&stored_hash, &presented_pw);
            user_ok && pw_ok
        })
        .await
        .map_err(|e| AuthError::Storage(e.to_string()))?;

        if !ok {
            return Err(AuthError::Unauthorized(
                "Invalid username or password".into(),
            ));
        }

        let _write = self.write_lock.lock().await;
        if *self.auth.config.read().await != cfg {
            return Err(AuthError::Unauthorized(
                "Authentication settings changed; sign in again".into(),
            ));
        }
        if let Some(ip) = peer_ip {
            self.auth.limiter.lock().await.clear(ip);
        }

        let session_id = random_hex(12).map_err(AuthError::Storage)?;
        let raw_token = format!("npsess_{}", random_hex(24).map_err(AuthError::Storage)?);
        let token_hash = sha256_hex(&raw_token);
        let expires_at = now() + cfg.session_ttl_secs;
        let ip_str = peer_ip.map(|ip| ip.to_canonical().to_string());

        self.storage
            .create_session(
                &session_id,
                &token_hash,
                &cfg.username,
                expires_at,
                ip_str.as_deref(),
            )
            .await
            .map_err(|e| AuthError::Storage(e.to_string()))?;

        Ok((session_id, raw_token, expires_at))
    }

    pub async fn authenticate_session(&self, raw_token: &str) -> Option<(String, String)> {
        if raw_token.is_empty() || raw_token.len() > 256 {
            return None;
        }
        let hash = sha256_hex(raw_token);
        self.storage.lookup_session(&hash).await.ok().flatten()
    }

    pub async fn authenticate_api_token(&self, raw_token: &str) -> Option<String> {
        if !raw_token.starts_with("npapi_") || raw_token.len() > 256 {
            return None;
        }
        let hash = sha256_hex(raw_token);
        if self.storage.lookup_api_token(&hash).await.ok()? {
            Some(self.auth.config.read().await.username.clone())
        } else {
            None
        }
    }

    pub async fn logout(&self, session_id: &str) -> Result<(), String> {
        self.storage
            .revoke_session(session_id)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub async fn save_auth_settings(
        &self,
        input: AuthSettingsInput,
        remote_mode: bool,
        current_session_id: Option<&str>,
    ) -> Result<(), AuthError> {
        if remote_mode && !input.enabled {
            return Err(AuthError::Forbidden(
                "Authentication cannot be disabled while remote HTTP binding is active".into(),
            ));
        }
        if !valid_username(&input.username) {
            return Err(AuthError::BadRequest(
                "Username must be 1–64 ASCII alphanumeric, '.', '_' or '-' characters".into(),
            ));
        }

        let _write = self.write_lock.lock().await;
        let current = self.auth.config.read().await.clone();

        if current.enabled {
            let Some(cur_pw) = input.current_password.as_deref() else {
                return Err(AuthError::Unauthorized(
                    "Current password is required to change authentication settings".into(),
                ));
            };
            let Some(stored) = current.password_hash.clone() else {
                return Err(AuthError::BadRequest("No password configured".into()));
            };
            let cur_pw_owned = cur_pw.to_string();
            let valid =
                tokio::task::spawn_blocking(move || verify_password(&stored, &cur_pw_owned))
                    .await
                    .map_err(|e| AuthError::Storage(e.to_string()))?;
            if !valid {
                return Err(AuthError::Unauthorized(
                    "Current password is incorrect".into(),
                ));
            }
        }

        let new_pw = input
            .new_password
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let password_changed = new_pw.is_some();
        let password_hash = if let Some(pw) = new_pw {
            Some(
                tokio::task::spawn_blocking(move || hash_password(&pw))
                    .await
                    .map_err(|e| AuthError::Storage(e.to_string()))?
                    .map_err(AuthError::BadRequest)?,
            )
        } else {
            current.password_hash.clone()
        };

        let next = AuthConfig {
            enabled: input.enabled,
            username: input.username,
            password_hash,
            session_ttl_secs: input.session_ttl_secs,
            allowed_origins: input
                .allowed_origins
                .into_iter()
                .map(|o| o.trim().to_string())
                .filter(|o| !o.is_empty())
                .collect(),
        };
        validate_auth_config(&next).map_err(AuthError::BadRequest)?;
        let invalidate = password_changed
            || current.username != next.username
            || current.enabled != next.enabled
            || !next.enabled;
        self.storage
            .replace_auth_config(
                &next,
                invalidate,
                if next.enabled {
                    current_session_id
                } else {
                    None
                },
            )
            .await
            .map_err(|e| AuthError::Storage(e.to_string()))?;
        *self.auth.config.write().await = next;

        Ok(())
    }

    pub async fn create_api_token(
        &self,
        input: CreateApiTokenInput,
    ) -> Result<ApiTokenIssued, String> {
        input.validate()?;
        let _write = self.write_lock.lock().await;
        if !self.is_auth_enabled().await {
            return Err("Enable authentication before issuing API tokens".into());
        }
        let id = random_hex(8)?;
        let raw_hex = random_hex(24)?;
        let token = format!("npapi_{raw_hex}");
        let prefix = format!("npapi_{}", &raw_hex[..8]);
        let hash = sha256_hex(&token);
        let created_at = now();
        let expires_at = input.expires_in_days.map(|d| created_at + d * 86_400);
        let summary = ApiTokenSummary {
            id,
            name: input.name.trim().into(),
            prefix,
            created_at,
            last_used_at: None,
            expires_at,
        };
        self.storage
            .create_api_token(&summary, &hash)
            .await
            .map_err(|e| e.to_string())?;
        Ok(ApiTokenIssued { summary, token })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[tokio::test]
    async fn password_change_revokes_other_sessions_and_all_api_tokens_atomically() {
        let engine = Engine::open(Path::new(":memory:")).await.unwrap();
        let configure = |password: &str, current: Option<&str>| AuthSettingsInput {
            enabled: true,
            username: "admin".into(),
            current_password: current.map(str::to_string),
            new_password: Some(password.into()),
            session_ttl_secs: 3600,
            allowed_origins: vec![],
        };
        engine
            .save_auth_settings(configure("initial-test-password", None), false, None)
            .await
            .unwrap();
        let (keep, token, _) = engine
            .login(
                LoginInput {
                    username: "admin".into(),
                    password: "initial-test-password".into(),
                },
                None,
            )
            .await
            .unwrap();
        let (_, other, _) = engine
            .login(
                LoginInput {
                    username: "admin".into(),
                    password: "initial-test-password".into(),
                },
                None,
            )
            .await
            .unwrap();
        let api = engine
            .create_api_token(CreateApiTokenInput {
                name: "test".into(),
                expires_in_days: None,
            })
            .await
            .unwrap();
        engine
            .save_auth_settings(
                configure("changed-test-password", Some("initial-test-password")),
                false,
                Some(&keep),
            )
            .await
            .unwrap();
        assert!(engine.authenticate_session(&token).await.is_some());
        assert!(engine.authenticate_session(&other).await.is_none());
        assert!(engine.authenticate_api_token(&api.token).await.is_none());
    }

    #[tokio::test]
    async fn password_hashing_sessions_rate_limit_and_api_tokens_work() {
        let engine = Engine::open(Path::new(":memory:")).await.unwrap();
        assert!(!engine.is_auth_enabled().await);

        engine
            .save_auth_settings(
                AuthSettingsInput {
                    enabled: true,
                    username: "admin".into(),
                    current_password: None,
                    new_password: Some("super-secret-password".into()),
                    session_ttl_secs: 3600,
                    allowed_origins: vec![],
                },
                false,
                None,
            )
            .await
            .unwrap();
        assert!(engine.is_auth_enabled().await);

        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        for _ in 0..5 {
            let err = engine
                .login(
                    LoginInput {
                        username: "admin".into(),
                        password: "wrong-password".into(),
                    },
                    Some(ip),
                )
                .await
                .unwrap_err();
            assert!(matches!(err, AuthError::Unauthorized(_)));
        }
        let limited = engine
            .login(
                LoginInput {
                    username: "admin".into(),
                    password: "super-secret-password".into(),
                },
                Some(ip),
            )
            .await
            .unwrap_err();
        assert!(matches!(limited, AuthError::RateLimited(_)));

        // Different IP succeeds and gets a valid session.
        let other_ip: IpAddr = "127.0.0.2".parse().unwrap();
        let (sid, tok, _) = engine
            .login(
                LoginInput {
                    username: "admin".into(),
                    password: "super-secret-password".into(),
                },
                Some(other_ip),
            )
            .await
            .unwrap();
        assert_eq!(
            engine.authenticate_session(&tok).await,
            Some((sid.clone(), "admin".into()))
        );

        // API token creation, auth, and revocation.
        let api_tok = engine
            .create_api_token(CreateApiTokenInput {
                name: "test".into(),
                expires_in_days: Some(7),
            })
            .await
            .unwrap();
        assert_eq!(
            engine.authenticate_api_token(&api_tok.token).await,
            Some("admin".into())
        );
        assert!(engine
            .storage
            .revoke_api_token(&api_tok.summary.id)
            .await
            .unwrap());
        assert_eq!(engine.authenticate_api_token(&api_tok.token).await, None);

        // Remote mode refuses disabling auth.
        let err = engine
            .save_auth_settings(
                AuthSettingsInput {
                    enabled: false,
                    username: "admin".into(),
                    current_password: Some("super-secret-password".into()),
                    new_password: None,
                    session_ttl_secs: 3600,
                    allowed_origins: vec![],
                },
                true,
                Some(&sid),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AuthError::Forbidden(_)));
    }
}
