use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertMetric {
    Cpu,
    Memory,
    Swap,
    Disk,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AlertRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub metric: AlertMetric,
    pub mount: Option<String>,
    pub threshold: f64,
    pub recovery: f64,
    pub duration_secs: u64,
}
pub fn validate_alert_rules(rules: &[AlertRule]) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    if rules.len() > 32 {
        return Err("At most 32 alert rules are supported".into());
    }
    for r in rules {
        if r.id.is_empty()
            || r.id.len() > 64
            || !r
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            || !ids.insert(&r.id)
            || r.name.trim().is_empty()
            || r.name.chars().count() > 80
            || r.name.chars().any(char::is_control)
            || !r.threshold.is_finite()
            || !(1.0..=100.0).contains(&r.threshold)
            || !r.recovery.is_finite()
            || r.recovery < 0.0
            || r.recovery >= r.threshold
            || !(5..=3600).contains(&r.duration_secs)
            || (r.metric == AlertMetric::Disk
                && !r.mount.as_ref().is_some_and(|s| {
                    !s.trim().is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control)
                }))
            || (r.metric != AlertMetric::Disk && r.mount.is_some())
        {
            return Err("Invalid alert rule: unique ID/name, valid metric/mount, 0 ≤ recovery < threshold ≤ 100 and duration 5–3600 seconds required".into());
        }
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AlertRuleStatus {
    pub rule: AlertRule,
    pub state: String,
    pub value: Option<f64>,
    pub pending_since: Option<i64>,
    pub firing_since: Option<i64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AlertStatus {
    pub rules: Vec<AlertRuleStatus>,
    pub last_evaluated: Option<i64>,
    pub error: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AlertEvent {
    pub id: i64,
    pub timestamp: i64,
    pub rule_id: String,
    pub name: String,
    pub metric: AlertMetric,
    pub mount: Option<String>,
    pub transition: String,
    pub value: Option<f64>,
    pub threshold: f64,
    pub recovery: f64,
}
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AlertHistoryQuery {
    pub before_id: Option<i64>,
    pub limit: u32,
}
impl Default for AlertHistoryQuery {
    fn default() -> Self {
        Self {
            before_id: None,
            limit: 50,
        }
    }
}
impl AlertHistoryQuery {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=100).contains(&self.limit) || self.before_id.is_some_and(|v| v <= 0) {
            return Err("Invalid alert history cursor or limit".into());
        }
        Ok(())
    }
}
