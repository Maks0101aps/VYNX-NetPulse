use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostSample {
    pub timestamp: i64,
    pub hostname: Option<String>,
    pub os: Option<String>,
    pub uptime_secs: Option<u64>,
    pub logical_cpus: usize,
    pub cpu_percent: Option<f64>,
    pub memory_total: Option<u64>,
    pub memory_available: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_used: Option<u64>,
    pub disks: Vec<HostDisk>,
    pub disks_truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostDisk {
    pub mount: String,
    pub filesystem: String,
    pub total: Option<u64>,
    pub available: Option<u64>,
    pub removable: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HostStatus {
    pub sample: Option<HostSample>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostHistoryPoint {
    pub timestamp: i64,
    pub cpu_percent: Option<f64>,
    pub memory_percent: Option<f64>,
    pub swap_percent: Option<f64>,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostHistoryQuery {
    pub seconds: i64,
}
impl Default for HostHistoryQuery {
    fn default() -> Self {
        Self { seconds: 3600 }
    }
}
impl HostHistoryQuery {
    pub fn validate(&self) -> Result<(), String> {
        if !(60..=7_776_000).contains(&self.seconds) {
            return Err("History range must be 60 seconds to 90 days".into());
        }
        Ok(())
    }
}

/// Capacity minus available includes OS caches and reserved space, not process RSS.
pub fn capacity_percent(total: Option<u64>, available: Option<u64>) -> Option<f64> {
    let (total, available) = (total?, available?);
    (total > 0 && available <= total).then(|| (total - available) as f64 / total as f64 * 100.0)
}
