use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};

pub const FLOW_RECORD_LIMIT: i64 = 200_000;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Exporter {
    pub id: String,
    pub name: String,
    pub address: IpAddr,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FlowCollectorConfig {
    pub enabled: bool,
    pub bind: SocketAddr,
    pub exporters: Vec<Exporter>,
}
impl Default for FlowCollectorConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: "127.0.0.1:2055".parse().unwrap(),
            exporters: vec![],
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SnmpProfile {
    pub id: String,
    pub name: String,
    pub address: IpAddr,
    pub port: u16,
    pub username: String,
    pub context: String,
    pub auth_protocol: String,
    pub interface_indexes: Vec<u32>,
    pub interval_secs: u64,
    pub enabled: bool,
}
impl Default for SnmpProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            address: IpAddr::from([127, 0, 0, 1]),
            port: 161,
            username: String::new(),
            context: String::new(),
            auth_protocol: "sha256".into(),
            interface_indexes: vec![],
            interval_secs: 15,
            enabled: false,
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct TelemetryConfig {
    pub collector: FlowCollectorConfig,
    pub snmp: Vec<SnmpProfile>,
}
fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 80 && !s.chars().any(char::is_control)
}
fn valid_address(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    !ip.is_unspecified() && !ip.is_multicast() && ip != IpAddr::from([255, 255, 255, 255])
}
impl TelemetryConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.collector.bind.port() < 1024 {
            return Err("Collector port must be 1024–65535".into());
        }
        if self.collector.bind.ip().is_multicast() {
            return Err("Invalid collector bind address".into());
        }
        if self.collector.exporters.len() > 32 || self.snmp.len() > 8 {
            return Err("At most 32 exporters and 8 SNMP profiles are supported".into());
        }
        if self.collector.enabled && self.collector.exporters.is_empty() {
            return Err("Add an explicitly allowed exporter before enabling collection".into());
        }
        let mut ids = std::collections::HashSet::new();
        let mut addresses = std::collections::HashSet::new();
        for e in &self.collector.exporters {
            if !valid_id(&e.id)
                || !valid_name(&e.name)
                || !valid_address(e.address)
                || !ids.insert(&e.id)
                || !addresses.insert(e.address.to_canonical())
            {
                return Err(
                    "Exporter IDs and addresses must be unique, with a valid name and unicast IP"
                        .into(),
                );
            }
        }
        ids.clear();
        for p in &self.snmp {
            if !valid_id(&p.id)
                || !valid_name(&p.name)
                || !valid_address(p.address)
                || p.port == 0
                || !ids.insert(&p.id)
            {
                return Err("Invalid or duplicate SNMP profile".into());
            }
            if p.username.is_empty()
                || p.username.len() > 32
                || p.username.chars().any(char::is_control)
                || p.context.len() > 64
                || p.context.chars().any(char::is_control)
            {
                return Err(
                    "SNMP requires a 1–32 byte username and a context of at most 64 bytes".into(),
                );
            }
            if !["sha256", "sha1"].contains(&p.auth_protocol.as_str())
                || !(5..=300).contains(&p.interval_secs)
            {
                return Err(
                    "SNMP requires SHA-256 or SHA-1 authentication; polling interval 5–300 seconds"
                        .into(),
                );
            }
            let set: std::collections::HashSet<_> = p.interface_indexes.iter().collect();
            if p.interface_indexes.len() > 16
                || set.len() != p.interface_indexes.len()
                || p.interface_indexes.contains(&0)
                || (p.enabled && p.interface_indexes.is_empty())
            {
                return Err("Select 1–16 unique positive interface indexes for polling".into());
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FlowRecord {
    pub timestamp: i64,
    pub export_time: Option<i64>,
    pub exporter_id: String,
    pub exporter_address: String,
    pub observation_domain: u32,
    pub format: String,
    pub src: String,
    pub dst: String,
    pub src_port: Option<u16>,
    pub dst_port: Option<u16>,
    pub protocol: Option<u8>,
    pub bytes: u64,
    pub packets: Option<u64>,
    /// 'flow' is an exporter counter; 'sample' is one sFlow packet observation.
    pub measurement: String,
    pub sampling_rate: Option<u32>,
    pub input_if: Option<u32>,
    pub output_if: Option<u32>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExporterStatus {
    pub id: String,
    pub last_seen: Option<i64>,
    pub datagrams: u64,
    pub records: u64,
    pub malformed: u64,
    pub missing_templates: u64,
    pub unsupported: u64,
    pub duplicates: u64,
    pub dropped: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CollectorStatus {
    pub state: String,
    pub bind: Option<String>,
    pub started_at: Option<i64>,
    pub rejected: u64,
    pub dropped: u64,
    pub error: Option<String>,
    pub exporters: Vec<ExporterStatus>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RouterSample {
    pub timestamp: i64,
    pub profile_id: String,
    pub if_index: u32,
    pub name: Option<String>,
    pub status: Option<String>,
    pub received: Option<u64>,
    pub transmitted: Option<u64>,
    pub download: Option<f64>,
    pub upload: Option<f64>,
    pub speed_mbps: Option<u64>,
    pub uptime_ticks: Option<u32>,
    pub discontinuity_ticks: Option<u32>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SnmpStatus {
    pub id: String,
    pub credentials_available: bool,
    pub state: String,
    pub last_success: Option<i64>,
    pub error: Option<String>,
    pub interfaces: Vec<RouterSample>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TelemetryStatus {
    pub collector: CollectorStatus,
    pub snmp: Vec<SnmpStatus>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscoveredInterface {
    pub index: u32,
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlowQuery {
    pub seconds: i64,
    pub exporter_id: Option<String>,
    pub endpoint: Option<IpAddr>,
    pub protocol: Option<u8>,
    pub port: Option<u16>,
    pub offset: i64,
    pub limit: i64,
}
impl Default for FlowQuery {
    fn default() -> Self {
        Self {
            seconds: 3600,
            exporter_id: None,
            endpoint: None,
            protocol: None,
            port: None,
            offset: 0,
            limit: 50,
        }
    }
}
impl FlowQuery {
    pub fn validate(&self) -> Result<(), String> {
        if !(60..=604800).contains(&self.seconds)
            || !(1..=100).contains(&self.limit)
            || !(0..=FLOW_RECORD_LIMIT).contains(&self.offset)
            || self.exporter_id.as_ref().is_some_and(|s| !valid_id(s))
        {
            return Err("Invalid flow filters or pagination".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FlowTotals {
    pub records: i64,
    pub reported_bytes: f64,
    pub estimated_sample_bytes: f64,
    pub sample_records: i64,
    pub sampling_unknown: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FlowPoint {
    pub timestamp: i64,
    pub reported_bytes: f64,
    pub estimated_sample_bytes: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EndpointTraffic {
    pub address: String,
    pub reported_sent: f64,
    pub reported_received: f64,
    pub estimated_sent: f64,
    pub estimated_received: f64,
    pub records: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProtocolTraffic {
    pub protocol: Option<u8>,
    pub reported_bytes: f64,
    pub estimated_sample_bytes: f64,
    pub records: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub src: String,
    pub dst: String,
    pub protocol: Option<u8>,
    pub reported_bytes: f64,
    pub estimated_sample_bytes: f64,
    pub records: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FlowAnalytics {
    pub from: i64,
    pub to: i64,
    pub bucket_secs: i64,
    pub current: FlowTotals,
    pub previous: FlowTotals,
    pub reported_change_pct: Option<f64>,
    pub series: Vec<FlowPoint>,
    pub endpoints: Vec<EndpointTraffic>,
    pub protocols: Vec<ProtocolTraffic>,
    pub conversations: Vec<Conversation>,
    pub records: Vec<FlowRecord>,
    pub matched_records: i64,
    pub retained_records: i64,
    pub retained_since: Option<i64>,
    pub record_limit: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouterHistoryQuery {
    pub profile_id: String,
    pub if_index: u32,
    pub seconds: i64,
}
impl RouterHistoryQuery {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.profile_id)
            || self.if_index == 0
            || !(60..=604800).contains(&self.seconds)
        {
            Err("Invalid router history query".into())
        } else {
            Ok(())
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection_requires_explicit_exporters() {
        let mut c = TelemetryConfig::default();
        assert!(c.validate().is_ok());
        c.collector.enabled = true;
        assert!(c.validate().is_err());
        c.collector.exporters.push(Exporter {
            id: "local".into(),
            name: "Loopback exporter".into(),
            address: IpAddr::from([127, 0, 0, 1]),
        });
        assert!(c.validate().is_ok());
        c.collector.exporters.push(c.collector.exporters[0].clone());
        assert!(c.validate().is_err());
    }
}
