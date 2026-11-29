use crate::{DockerStatus, HostSample};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};

pub const AGENT_SAMPLE_LIMIT: i64 = 100_000;
pub const AGENT_REPORT_MAX_BYTES: usize = 262_144;
fn default_report_interval() -> u64 {
    5
}

fn valid_agent_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_label(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 80 && !s.chars().any(char::is_control)
}

fn valid_unicast_ip(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    !ip.is_unspecified() && !ip.is_multicast() && ip != IpAddr::from([255, 255, 255, 255])
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentConfig {
    pub id: String,
    pub name: String,
    pub allowed_ip: Option<IpAddr>,
    pub enabled: bool,
    pub token_hash: Option<String>,
    pub token_prefix: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentPublicConfig {
    pub id: String,
    pub name: String,
    pub allowed_ip: Option<IpAddr>,
    pub enabled: bool,
    pub has_token: bool,
    pub token_prefix: Option<String>,
}

impl From<&AgentConfig> for AgentPublicConfig {
    fn from(c: &AgentConfig) -> Self {
        Self {
            id: c.id.clone(),
            name: c.name.clone(),
            allowed_ip: c.allowed_ip,
            enabled: c.enabled,
            has_token: c.token_hash.is_some(),
            token_prefix: c.token_prefix.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentReceiverConfig {
    pub enabled: bool,
    pub bind: SocketAddr,
    pub agents: Vec<AgentConfig>,
}

impl Default for AgentReceiverConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: "127.0.0.1:8751".parse().unwrap(),
            agents: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentReceiverPublicConfig {
    pub enabled: bool,
    pub bind: SocketAddr,
    pub agents: Vec<AgentPublicConfig>,
}

impl From<&AgentReceiverConfig> for AgentReceiverPublicConfig {
    fn from(c: &AgentReceiverConfig) -> Self {
        Self {
            enabled: c.enabled,
            bind: c.bind,
            agents: c.agents.iter().map(AgentPublicConfig::from).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentRuleInput {
    pub id: String,
    pub name: String,
    pub allowed_ip: Option<IpAddr>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfigUpdate {
    pub enabled: bool,
    pub bind: SocketAddr,
    pub agents: Vec<AgentRuleInput>,
}

pub fn validate_agent_config_update(update: &AgentConfigUpdate) -> Result<(), String> {
    if update.bind.port() < 1024 {
        return Err("Agent listener port must be 1024–65535".into());
    }
    if update.bind.ip().is_multicast() {
        return Err("Invalid agent listener address".into());
    }
    if update.agents.len() > 64 {
        return Err("At most 64 agents are supported".into());
    }
    let mut ids = std::collections::HashSet::new();
    for a in &update.agents {
        if !valid_agent_id(&a.id) || !valid_label(&a.name) || !ids.insert(&a.id) {
            return Err(
                "Agent IDs must be unique (1–48 alphanumeric/_/-) with a valid name".into(),
            );
        }
        if a.allowed_ip.is_some_and(|ip| !valid_unicast_ip(ip)) {
            return Err("Allowed IP must be a valid unicast IP address".into());
        }
    }
    Ok(())
}

pub fn validate_agent_config(config: &AgentReceiverConfig) -> Result<(), String> {
    let update = AgentConfigUpdate {
        enabled: config.enabled,
        bind: config.bind,
        agents: config
            .agents
            .iter()
            .map(|a| AgentRuleInput {
                id: a.id.clone(),
                name: a.name.clone(),
                allowed_ip: a.allowed_ip,
                enabled: a.enabled,
            })
            .collect(),
    };
    validate_agent_config_update(&update)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentInterfaceSummary {
    pub name: String,
    pub kind: String,
    pub status: String,
    pub received: u64,
    pub transmitted: u64,
    pub download: Option<f64>,
    pub upload: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentReport {
    #[serde(default = "default_report_interval")]
    pub interval_secs: u64,
    pub agent_id: String,
    pub agent_version: String,
    pub timestamp: i64,
    pub host: HostSample,
    #[serde(default)]
    pub interfaces: Vec<AgentInterfaceSummary>,
    #[serde(default)]
    pub containers: Option<DockerStatus>,
}

fn clean_opt_text(s: &Option<String>, max_len: usize) -> bool {
    s.as_ref()
        .is_none_or(|v| v.chars().count() <= max_len && !v.chars().any(char::is_control))
}

pub fn validate_agent_report(report: &AgentReport) -> Result<(), String> {
    if !(5..=300).contains(&report.interval_secs) {
        return Err("Invalid agent reporting interval".into());
    }
    if !valid_agent_id(&report.agent_id)
        || report.agent_version.is_empty()
        || report.agent_version.len() > 48
        || report.agent_version.chars().any(char::is_control)
        || report.timestamp <= 0
    {
        return Err("Invalid agent report metadata".into());
    }
    if !clean_opt_text(&report.host.hostname, 255) || !clean_opt_text(&report.host.os, 160) {
        return Err("Invalid agent host metadata".into());
    }
    if report
        .host
        .cpu_percent
        .is_some_and(|v| !v.is_finite() || !(0.0..=100.0).contains(&v))
    {
        return Err("Invalid agent CPU percentage".into());
    }
    if let (Some(total), Some(avail)) = (report.host.memory_total, report.host.memory_available) {
        if avail > total {
            return Err("Invalid agent memory metrics".into());
        }
    }
    if let (Some(total), Some(used)) = (report.host.swap_total, report.host.swap_used) {
        if used > total {
            return Err("Invalid agent swap metrics".into());
        }
    }
    if report.host.disks.len() > 128
        || report.interfaces.len() > 128
        || report
            .containers
            .as_ref()
            .is_some_and(|c| c.containers.len() > 128)
    {
        return Err("Agent report exceeds bounded item limits".into());
    }
    for d in &report.host.disks {
        if d.mount.is_empty()
            || d.mount.chars().count() > 1024
            || d.mount.chars().any(char::is_control)
            || d.filesystem.chars().count() > 80
            || d.filesystem.chars().any(char::is_control)
        {
            return Err("Invalid agent disk entry".into());
        }
        if let (Some(total), Some(avail)) = (d.total, d.available) {
            if avail > total {
                return Err("Invalid agent disk capacity".into());
            }
        }
    }
    for i in &report.interfaces {
        if i.name.is_empty()
            || i.name.chars().count() > 128
            || i.name.chars().any(char::is_control)
            || i.kind.len() > 32
            || i.status.len() > 32
            || i.download.is_some_and(|v| !v.is_finite() || v < 0.0)
            || i.upload.is_some_and(|v| !v.is_finite() || v < 0.0)
        {
            return Err("Invalid agent interface entry".into());
        }
    }
    if let Some(status) = &report.containers {
        if status.state.len() > 32
            || !clean_opt_text(&status.endpoint, 512)
            || !clean_opt_text(&status.engine_version, 128)
            || !clean_opt_text(&status.error, 2048)
        {
            return Err("Invalid agent Docker status".into());
        }
        let mut ids = std::collections::HashSet::new();
        for c in &status.containers {
            if c.id.is_empty()
                || c.id.len() > 64
                || !c.id.bytes().all(|b| b.is_ascii_hexdigit())
                || !ids.insert(&c.id)
                || c.name.chars().count() > 256
                || c.image.chars().count() > 256
                || c.state.len() > 32
                || c.status.chars().count() > 128
                || c.ports.len() > 16
                || c.ports
                    .iter()
                    .any(|s| s.len() > 128 || s.chars().any(char::is_control))
                || c.cpu_percent
                    .is_some_and(|v| !v.is_finite() || !(0.0..=1_000_000.0).contains(&v))
                || c.memory_percent
                    .is_some_and(|v| !v.is_finite() || !(0.0..=100.0).contains(&v))
                || c.memory_usage
                    .zip(c.memory_limit)
                    .is_some_and(|(u, l)| l == 0 || u > l)
            {
                return Err("Invalid agent container metrics".into());
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentTokenIssued {
    pub agent_id: String,
    pub token: String,
    pub token_prefix: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentNodeStatus {
    pub agent: AgentPublicConfig,
    pub state: String,
    pub last_seen: Option<i64>,
    pub agent_timestamp: Option<i64>,
    pub agent_version: Option<String>,
    pub peer_ip: Option<String>,
    pub reports_received: u64,
    pub host: Option<HostSample>,
    pub interfaces: Vec<AgentInterfaceSummary>,
    pub containers: Option<DockerStatus>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AgentStatus {
    pub receiver_state: String,
    pub receiver_bind: Option<String>,
    pub receiver_error: Option<String>,
    pub rejected_reports: u64,
    pub agents: Vec<AgentNodeStatus>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentHistoryQuery {
    pub agent_id: String,
    pub seconds: i64,
}

impl Default for AgentHistoryQuery {
    fn default() -> Self {
        Self {
            agent_id: String::new(),
            seconds: 3600,
        }
    }
}

impl AgentHistoryQuery {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_agent_id(&self.agent_id) || !(60..=7_776_000).contains(&self.seconds) {
            return Err("Invalid agent ID or history range".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_agent_config_and_report_bounds() {
        let update = AgentConfigUpdate {
            enabled: true,
            bind: "127.0.0.1:8751".parse().unwrap(),
            agents: vec![AgentRuleInput {
                id: "edge-1".into(),
                name: "Edge Node".into(),
                allowed_ip: Some("192.0.2.10".parse().unwrap()),
                enabled: true,
            }],
        };
        assert!(validate_agent_config_update(&update).is_ok());

        let mut bad_port = update.clone();
        bad_port.bind = "127.0.0.1:80".parse().unwrap();
        assert!(validate_agent_config_update(&bad_port).is_err());

        let mut bad_ip = update.clone();
        bad_ip.agents[0].allowed_ip = Some("0.0.0.0".parse().unwrap());
        assert!(validate_agent_config_update(&bad_ip).is_err());

        let report = AgentReport {
            interval_secs: 5,
            agent_id: "edge-1".into(),
            agent_version: "0.3.0-dev.3".into(),
            timestamp: 1700000000,
            host: HostSample {
                timestamp: 1700000000,
                hostname: Some("edge".into()),
                os: Some("Linux".into()),
                uptime_secs: Some(120),
                logical_cpus: 4,
                cpu_percent: Some(12.5),
                memory_total: Some(1000),
                memory_available: Some(400),
                swap_total: Some(0),
                swap_used: Some(0),
                disks: vec![],
                disks_truncated: false,
            },
            interfaces: vec![],
            containers: None,
        };
        assert!(validate_agent_report(&report).is_ok());

        let mut bad_report = report;
        bad_report.host.cpu_percent = Some(120.0);
        assert!(validate_agent_report(&bad_report).is_err());
    }
}
