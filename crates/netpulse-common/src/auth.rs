use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AuthConfig {
    pub enabled: bool,
    pub username: String,
    pub password_hash: Option<String>,
    pub session_ttl_secs: i64,
    pub allowed_origins: Vec<String>,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            username: "admin".into(),
            password_hash: None,
            session_ttl_secs: 43_200,
            allowed_origins: Vec::new(),
        }
    }
}

pub fn valid_username(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn valid_origin(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty()
        || trimmed.len() > 256
        || trimmed.ends_with('/')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    else {
        return false;
    };
    !rest.is_empty()
        && !rest.contains('/')
        && !rest.contains('?')
        && !rest.contains('#')
        && url::Url::parse(trimmed)
            .is_ok_and(|u| u.has_host() && u.username().is_empty() && u.password().is_none())
}

pub fn validate_auth_config(cfg: &AuthConfig) -> Result<(), String> {
    if !valid_username(&cfg.username) {
        return Err("Username must be 1–64 ASCII alphanumeric, '.', '_' or '-' characters".into());
    }
    if !(300..=604_800).contains(&cfg.session_ttl_secs) {
        return Err("Session lifetime must be 300–604,800 seconds".into());
    }
    if cfg.enabled && cfg.password_hash.is_none() {
        return Err("Set a password before enabling authentication".into());
    }
    if cfg.allowed_origins.len() > 16 || cfg.allowed_origins.iter().any(|o| !valid_origin(o)) {
        return Err(
            "Allowed origins must be at most 16 valid http(s)://host[:port] entries".into(),
        );
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthStatus {
    pub auth_enabled: bool,
    pub authenticated: bool,
    pub username: Option<String>,
    pub has_password: bool,
    pub remote_mode: bool,
    pub tls_enabled: bool,
    pub session_ttl_secs: i64,
    pub allowed_origins: Vec<String>,
    pub active_sessions: usize,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginInput {
    pub username: String,
    pub password: String,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthSettingsInput {
    pub enabled: bool,
    pub username: String,
    #[serde(default)]
    pub current_password: Option<String>,
    #[serde(default)]
    pub new_password: Option<String>,
    pub session_ttl_secs: i64,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

pub fn validate_password_strength(pw: &str) -> Result<(), String> {
    if pw.len() < 8 || pw.len() > 256 || pw.chars().any(char::is_control) {
        return Err("Password must be 8–256 printable characters".into());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub username: String,
    pub created_at: i64,
    pub last_used_at: i64,
    pub expires_at: i64,
    pub peer_ip: Option<String>,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApiTokenSummary {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub expires_at: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApiTokenIssued {
    pub summary: ApiTokenSummary,
    pub token: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateApiTokenInput {
    pub name: String,
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}

impl CreateApiTokenInput {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 80
            || self.name.chars().any(char::is_control)
        {
            return Err("Token name must be 1–80 printable characters".into());
        }
        if self
            .expires_in_days
            .is_some_and(|days| !(1..=365).contains(&days))
        {
            return Err("Token expiry must be 1–365 days".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_auth_origins_usernames_and_passwords() {
        assert!(valid_username("admin"));
        assert!(valid_username("ops-user_01"));
        assert!(!valid_username("bad user"));
        assert!(valid_origin("https://netpulse.example.com:8750"));
        assert!(!valid_origin("https://netpulse.example.com/"));
        assert!(!valid_origin("ftp://example.com"));
        assert!(validate_password_strength("short").is_err());
        assert!(validate_password_strength("correct-horse-battery").is_ok());

        let mut cfg = AuthConfig::default();
        assert!(validate_auth_config(&cfg).is_ok());
        cfg.enabled = true;
        assert!(validate_auth_config(&cfg).is_err());
    }
}
