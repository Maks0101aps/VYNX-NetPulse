mod agents;
mod alerts;
mod auth;
mod docker;
mod infrastructure;
pub use agents::*;
pub use alerts::*;
pub use auth::*;
pub use docker::*;
mod telemetry;
pub use infrastructure::*;
use serde::{Deserialize, Serialize};
pub use telemetry::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Interface {
    pub name: String,
    pub kind: String,
    pub addresses: Vec<String>,
    pub mac: Option<String>,
    pub status: String,
    pub received: u64,
    pub transmitted: u64,
    pub download: Option<f64>,
    pub upload: Option<f64>,
    pub session_received: u64,
    pub session_transmitted: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub ip: String,
    pub interface: String,
    pub mac: Option<String>,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub manufacturer: Option<String>,
    pub status: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub source: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub timestamp: i64,
    pub interface: String,
    pub download: Option<f64>,
    pub upload: Option<f64>,
    pub latency: Option<f64>,
    pub packet_loss: Option<f64>,
    pub received: u64,
    pub transmitted: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub timestamp: i64,
    pub kind: String,
    pub message: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Wireless {
    pub status: String,
    pub ssid: Option<String>,
    pub signal_dbm: Option<i32>,
    pub signal_percent: Option<u8>,
    pub frequency_mhz: Option<u32>,
    pub channel: Option<u32>,
    pub link_mbps: Option<f64>,
    pub detail: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub theme: String,
    pub language: String,
    pub interface: Option<String>,
    pub interval_secs: u64,
    pub retention_days: i64,
    pub desktop_notifications: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            language: "en".into(),
            interface: None,
            interval_secs: 1,
            retention_days: 7,
            desktop_notifications: false,
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if !["dark", "light", "system"].contains(&self.theme.as_str())
            || !["en", "uk"].contains(&self.language.as_str())
        {
            return Err("Invalid theme or language".into());
        }
        if !(1..=60).contains(&self.interval_secs) || !(1..=90).contains(&self.retention_days) {
            return Err("Interval must be 1–60 seconds; retention 1–90 days".into());
        }
        if self
            .interface
            .as_ref()
            .is_some_and(|s| s.len() > 256 || s.contains('\0'))
        {
            return Err("Invalid interface".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    pub status: String,
    pub detail: String,
    pub duration_ms: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub target: String,
    pub timestamp: i64,
    pub latency: Option<f64>,
    pub jitter: Option<f64>,
    pub packet_loss: Option<f64>,
    pub checks: Vec<Check>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub timestamp: i64,
    pub uptime_secs: u64,
    pub interfaces: Vec<Interface>,
    pub devices: Vec<Device>,
    pub gateway: Option<String>,
    pub gateway_interface: Option<String>,
    pub wireless: Wireless,
    pub events: Vec<Event>,
    pub diagnostic: Option<Diagnostic>,
    pub limitations: Vec<String>,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_bounds() {
        let mut s = Settings::default();
        assert!(s.validate().is_ok());
        s.interval_secs = 0;
        assert!(s.validate().is_err());
        s.interval_secs = 1;
        s.retention_days = 91;
        assert!(s.validate().is_err());
    }
}
