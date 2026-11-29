use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

pub const CONTAINER_SAMPLE_LIMIT: i64 = 100_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DockerConfig {
    pub enabled: bool,
    pub endpoint: Option<String>,
    pub interval_secs: u64,
}

impl Default for DockerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: None,
            interval_secs: 10,
        }
    }
}

pub fn valid_docker_endpoint(endpoint: &str) -> bool {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.chars().any(char::is_control) {
        return false;
    }
    if let Some(path) = trimmed.strip_prefix("unix://") {
        return path.starts_with('/') && !path.contains("..");
    }
    if trimmed.starts_with('/') {
        return !trimmed.contains("..");
    }
    if trimmed.starts_with("npipe://") || trimmed.starts_with(r"\\.\pipe\") {
        let pipe = trimmed
            .strip_prefix("npipe://")
            .map(|s| s.replace('/', r"\"))
            .unwrap_or_else(|| trimmed.to_string());
        return pipe.strip_prefix(r"\\.\pipe\").is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                && !name.contains("..")
        });
    }
    if let Some(host_port) = trimmed
        .strip_prefix("tcp://")
        .or_else(|| trimmed.strip_prefix("http://"))
    {
        let host_port = host_port.trim_end_matches('/');
        if let Ok(addr) = host_port.parse::<SocketAddr>() {
            return addr.ip().is_loopback() && addr.port() > 0;
        }
        if let Some(port) = host_port.strip_prefix("localhost:") {
            return port.parse::<u16>().is_ok_and(|p| p > 0);
        }
    }
    false
}

pub fn validate_docker_config(config: &DockerConfig) -> Result<(), String> {
    if !(5..=300).contains(&config.interval_secs) {
        return Err("Docker poll interval must be 5–300 seconds".into());
    }
    if let Some(ep) = config.endpoint.as_deref().filter(|s| !s.trim().is_empty()) {
        if !valid_docker_endpoint(ep) {
            return Err(
                "Docker endpoint must be a local socket path, named pipe, or loopback tcp:// address"
                    .into(),
            );
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockerContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub created: i64,
    pub ports: Vec<String>,
    pub cpu_percent: Option<f64>,
    pub memory_usage: Option<u64>,
    pub memory_limit: Option<u64>,
    pub memory_percent: Option<f64>,
    pub net_rx_bytes: Option<u64>,
    pub net_tx_bytes: Option<u64>,
    pub block_read_bytes: Option<u64>,
    pub block_write_bytes: Option<u64>,
    pub pids: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockerStatus {
    pub enabled: bool,
    pub state: String,
    pub endpoint: Option<String>,
    pub engine_version: Option<String>,
    pub containers_running: usize,
    pub containers_total: usize,
    pub containers: Vec<DockerContainer>,
    pub containers_truncated: bool,
    pub last_updated: Option<i64>,
    pub error: Option<String>,
}

impl Default for DockerStatus {
    fn default() -> Self {
        Self {
            enabled: false,
            state: "disabled".into(),
            endpoint: None,
            engine_version: None,
            containers_running: 0,
            containers_total: 0,
            containers: Vec::new(),
            containers_truncated: false,
            last_updated: None,
            error: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContainerHistoryPoint {
    pub timestamp: i64,
    pub cpu_percent: Option<f64>,
    pub memory_percent: Option<f64>,
    pub memory_usage: Option<f64>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContainerHistoryQuery {
    pub container_id: String,
    pub seconds: i64,
}

impl Default for ContainerHistoryQuery {
    fn default() -> Self {
        Self {
            container_id: String::new(),
            seconds: 3600,
        }
    }
}

impl ContainerHistoryQuery {
    pub fn validate(&self) -> Result<(), String> {
        if self.container_id.is_empty()
            || self.container_id.len() > 64
            || !self
                .container_id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b'-' || b == b'_')
            || !(60..=7_776_000).contains(&self.seconds)
        {
            return Err("Invalid container ID or history range".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_docker_endpoints_and_bounds() {
        assert!(valid_docker_endpoint("/var/run/docker.sock"));
        assert!(valid_docker_endpoint("unix:///run/user/1000/docker.sock"));
        assert!(valid_docker_endpoint("tcp://127.0.0.1:2375"));
        assert!(!valid_docker_endpoint("tcp://0.0.0.0:2375"));
        assert!(!valid_docker_endpoint("tcp://192.168.1.50:2375"));
        assert!(!valid_docker_endpoint("unix:///tmp/../etc/passwd"));

        let mut cfg = DockerConfig::default();
        assert!(validate_docker_config(&cfg).is_ok());
        cfg.interval_secs = 2;
        assert!(validate_docker_config(&cfg).is_err());
    }
}
