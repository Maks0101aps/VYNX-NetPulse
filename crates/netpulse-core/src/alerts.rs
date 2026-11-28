use crate::Engine;
use netpulse_common::*;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
struct Runtime {
    state: String,
    value: Option<f64>,
    pending: Option<(Instant, i64)>,
    firing_since: Option<i64>,
}
#[derive(Clone)]
pub(crate) struct Alerts {
    rules: Vec<AlertRule>,
    runtime: HashMap<String, Runtime>,
    last: Option<Instant>,
    timestamp: Option<i64>,
    error: Option<String>,
}
fn event(rule: &AlertRule, transition: &str, value: Option<f64>, timestamp: i64) -> AlertEvent {
    AlertEvent {
        id: 0,
        timestamp,
        rule_id: rule.id.clone(),
        name: rule.name.clone(),
        metric: rule.metric.clone(),
        mount: rule.mount.clone(),
        transition: transition.into(),
        value,
        threshold: rule.threshold,
        recovery: rule.recovery,
    }
}
fn value(rule: &AlertRule, s: &HostSample) -> Option<f64> {
    let value = match rule.metric {
        AlertMetric::Cpu => s.cpu_percent,
        AlertMetric::Memory => capacity_percent(s.memory_total, s.memory_available),
        AlertMetric::Swap => s.swap_total.zip(s.swap_used).and_then(|(t, u)| {
            t.checked_sub(u)
                .and_then(|a| capacity_percent(Some(t), Some(a)))
        }),
        AlertMetric::Disk => s
            .disks
            .iter()
            .find(|d| Some(&d.mount) == rule.mount.as_ref())
            .and_then(|d| capacity_percent(d.total, d.available)),
    };
    value.filter(|v| v.is_finite() && (0.0..=100.0).contains(v))
}
impl Alerts {
    pub(crate) fn new(rules: Vec<AlertRule>) -> Self {
        Self {
            rules,
            runtime: HashMap::new(),
            last: None,
            timestamp: None,
            error: None,
        }
    }
    fn status(&self, at: Instant) -> AlertStatus {
        let stale = self
            .last
            .is_none_or(|last| at.saturating_duration_since(last) > Duration::from_secs(15));
        AlertStatus {
            rules: self
                .rules
                .iter()
                .map(|rule| {
                    let runtime = self.runtime.get(&rule.id).cloned().unwrap_or_default();
                    AlertRuleStatus {
                        rule: rule.clone(),
                        state: if !rule.enabled {
                            "disabled".into()
                        } else if stale || self.error.is_some() || runtime.state.is_empty() {
                            "unknown".into()
                        } else {
                            runtime.state
                        },
                        value: if stale { None } else { runtime.value },
                        pending_since: if stale {
                            None
                        } else {
                            runtime.pending.map(|p| p.1)
                        },
                        firing_since: runtime.firing_since,
                    }
                })
                .collect(),
            last_evaluated: self.timestamp,
            error: self.error.clone(),
        }
    }
    fn evaluate(&mut self, s: &HostSample, at: Instant) -> Vec<AlertEvent> {
        let gap = self
            .last
            .is_none_or(|last| at.saturating_duration_since(last) > Duration::from_secs(15));
        let mut events = Vec::new();
        for rule in &self.rules {
            let r = self.runtime.entry(rule.id.clone()).or_default();
            r.value = if rule.enabled { value(rule, s) } else { None };
            if !rule.enabled {
                r.state = "disabled".into();
                continue;
            }
            if gap {
                r.pending = None;
            }
            let Some(v) = r.value else {
                r.state = "unknown".into();
                r.pending = None;
                continue;
            };
            if r.firing_since.is_some() {
                r.state = "firing".into();
                if v <= rule.recovery {
                    events.push(event(rule, "recovered", Some(v), s.timestamp));
                    r.firing_since = None;
                    r.state = "normal".into();
                }
            } else if v >= rule.threshold {
                let (since, _) = *r.pending.get_or_insert((at, s.timestamp));
                r.state = "pending".into();
                if at.saturating_duration_since(since) >= Duration::from_secs(rule.duration_secs) {
                    events.push(event(rule, "firing", Some(v), s.timestamp));
                    r.pending = None;
                    r.firing_since = Some(s.timestamp);
                    r.state = "firing".into();
                }
            } else {
                r.pending = None;
                r.state = "normal".into();
            }
        }
        self.last = Some(at);
        self.timestamp = Some(s.timestamp);
        self.error = None;
        events
    }
}
impl Engine {
    pub async fn alert_status(&self) -> AlertStatus {
        self.alerts.lock().await.status(Instant::now())
    }
    pub async fn save_alert_rules(&self, rules: Vec<AlertRule>) -> Result<(), String> {
        validate_alert_rules(&rules)?;
        let _write = self.write_lock.lock().await;
        let mut alerts = self.alerts.lock().await;
        let mut next = alerts.clone();
        let mut events = Vec::new();
        for old in &alerts.rules {
            if !rules.iter().any(|r| r == old) {
                if let Some(runtime) = next.runtime.remove(&old.id) {
                    if runtime.firing_since.is_some() {
                        events.push(event(old, "cancelled", runtime.value, now()));
                    }
                }
            }
        }
        let stored = self
            .storage
            .save_alert_changes(Some(&rules), &events)
            .await
            .map_err(|e| e.to_string())?;
        next.rules = rules;
        next.error = None;
        *alerts = next;
        for e in stored {
            let _ = self.alert_notifications.send(e);
        }
        Ok(())
    }
    // Caller holds the engine write lock, shared with configuration and history clearing.
    pub(crate) async fn evaluate_alerts(&self, s: &HostSample) {
        let mut alerts = self.alerts.lock().await;
        let mut next = alerts.clone();
        let events = next.evaluate(s, Instant::now());
        match self.storage.save_alert_changes(None, &events).await {
            Ok(stored) => {
                *alerts = next;
                for e in stored {
                    let _ = self.alert_notifications.send(e);
                }
            }
            Err(e) => {
                alerts.error = Some(format!("Alert history: {e}"));
                tracing::warn!(%e,"alert transition persistence failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn saved_changes_cancel_only_affected_firing_rules_and_clear_preserves_configuration() {
        let engine = Engine::open(std::path::Path::new(":memory:"))
            .await
            .unwrap();
        let r = rule();
        engine.save_alert_rules(vec![r.clone()]).await.unwrap();
        let start = Instant::now();
        let transitions = {
            let mut alerts = engine.alerts.lock().await;
            assert!(alerts.evaluate(&sample(Some(90.0)), start).is_empty());
            alerts.evaluate(&sample(Some(90.0)), start + Duration::from_secs(10))
        };
        engine
            .storage
            .save_alert_changes(None, &transitions)
            .await
            .unwrap();
        engine.save_alert_rules(vec![r.clone()]).await.unwrap();
        assert_eq!(
            engine
                .storage
                .alert_history(&AlertHistoryQuery::default())
                .await
                .unwrap()
                .len(),
            1
        );
        let mut invalid = r.clone();
        invalid.recovery = invalid.threshold;
        assert!(engine.save_alert_rules(vec![invalid]).await.is_err());
        let mut disabled = r.clone();
        disabled.enabled = false;
        engine
            .save_alert_rules(vec![disabled.clone()])
            .await
            .unwrap();
        let history = engine
            .storage
            .alert_history(&AlertHistoryQuery::default())
            .await
            .unwrap();
        assert_eq!(history[0].transition, "cancelled");
        assert_eq!(history[1].transition, "firing");
        assert_eq!(engine.alert_status().await.rules[0].state, "disabled");
        engine.clear_history().await.unwrap();
        assert!(engine
            .storage
            .alert_history(&AlertHistoryQuery::default())
            .await
            .unwrap()
            .is_empty());
        assert_eq!(engine.storage.alert_rules().await.unwrap(), vec![disabled]);
    }
    #[test]
    fn missing_mount_and_zero_swap_are_unknown_and_invalid_rules_are_rejected() {
        let mut r = rule();
        r.metric = AlertMetric::Swap;
        assert_eq!(value(&r, &sample(Some(20.0))), None);
        r.metric = AlertMetric::Disk;
        r.mount = Some("/not-present".into());
        assert_eq!(value(&r, &sample(None)), None);
        assert!(validate_alert_rules(&[r.clone()]).is_ok());
        assert!(validate_alert_rules(&[r.clone(), r.clone()]).is_err());
        r.threshold = f64::NAN;
        assert!(validate_alert_rules(&[r]).is_err());
    }
    fn rule() -> AlertRule {
        AlertRule {
            id: "cpu".into(),
            name: "CPU".into(),
            enabled: true,
            metric: AlertMetric::Cpu,
            mount: None,
            threshold: 80.0,
            recovery: 65.0,
            duration_secs: 10,
        }
    }
    fn sample(cpu: Option<f64>) -> HostSample {
        HostSample {
            timestamp: now(),
            hostname: None,
            os: None,
            uptime_secs: None,
            logical_cpus: 2,
            cpu_percent: cpu,
            memory_total: None,
            memory_available: None,
            swap_total: Some(0),
            swap_used: Some(0),
            disks: vec![],
            disks_truncated: false,
        }
    }
    #[test]
    fn duration_hysteresis_missing_data_and_long_gaps_do_not_invent_transitions() {
        let mut alerts = Alerts::new(vec![rule()]);
        let t = Instant::now();
        assert!(alerts.evaluate(&sample(Some(90.0)), t).is_empty());
        assert!(alerts
            .evaluate(&sample(None), t + Duration::from_secs(5))
            .is_empty());
        assert!(alerts
            .evaluate(&sample(Some(90.0)), t + Duration::from_secs(10))
            .is_empty());
        assert!(alerts
            .evaluate(&sample(Some(90.0)), t + Duration::from_secs(15))
            .is_empty());
        assert_eq!(
            alerts.evaluate(&sample(Some(90.0)), t + Duration::from_secs(20))[0].transition,
            "firing"
        );
        assert!(alerts
            .evaluate(&sample(None), t + Duration::from_secs(25))
            .is_empty());
        assert_eq!(
            alerts.status(t + Duration::from_secs(25)).rules[0].state,
            "unknown"
        );
        assert!(alerts
            .evaluate(&sample(Some(70.0)), t + Duration::from_secs(30))
            .is_empty());
        assert_eq!(
            alerts.evaluate(&sample(Some(65.0)), t + Duration::from_secs(35))[0].transition,
            "recovered"
        );
        assert!(alerts
            .evaluate(&sample(Some(90.0)), t + Duration::from_secs(40))
            .is_empty());
        assert!(alerts
            .evaluate(&sample(Some(90.0)), t + Duration::from_secs(80))
            .is_empty());
        assert_eq!(
            alerts.status(t + Duration::from_secs(96)).rules[0].state,
            "unknown"
        );
        assert!(alerts
            .evaluate(&sample(Some(f64::NAN)), t + Duration::from_secs(85))
            .is_empty());
    }
}
