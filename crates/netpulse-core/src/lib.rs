pub use netpulse_telemetry as telemetry;
pub mod agents;
mod alerts;
pub mod auth;
pub mod diagnostics;
mod docker;
mod infrastructure;
mod platform;
use netpulse_common::*;
use netpulse_storage::Storage;
use std::{
    collections::HashMap,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use sysinfo::Networks;
use tokio::sync::{broadcast, Mutex, RwLock};

pub struct Engine {
    agent_listener_lock: Mutex<()>,
    pub(crate) agents: Mutex<agents::Agents>,
    alerts: Mutex<alerts::Alerts>,
    pub alert_notifications: broadcast::Sender<AlertEvent>,
    pub(crate) auth: auth::AuthState,
    pub(crate) docker: docker::DockerState,
    pub host: RwLock<HostStatus>,
    host_epoch: std::sync::atomic::AtomicU64,
    pub storage: Storage,
    pub telemetry: Arc<telemetry::Telemetry>,
    pub settings: RwLock<Settings>,
    pub snapshot: RwLock<Snapshot>,
    pub updates: broadcast::Sender<Snapshot>,
    inventory_lock: Mutex<()>,
    write_lock: Mutex<()>,
    diagnostic_lock: Mutex<()>,
    shutdown: tokio::sync::watch::Sender<bool>,
}
fn delta(previous: u64, current: u64) -> Option<u64> {
    current.checked_sub(previous)
}
impl Engine {
    pub async fn open(path: &Path) -> Result<Arc<Self>, String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| e.to_string())?;
        }
        let storage = Storage::open(path).await.map_err(|e| e.to_string())?;
        let settings = storage.settings().await.map_err(|e| e.to_string())?;
        let mut devices = storage.devices().await.map_err(|e| e.to_string())?;
        for d in &mut devices {
            d.status = "unknown".into();
            storage.device(d).await.map_err(|e| e.to_string())?;
        }
        let diagnostic = storage
            .latest_diagnostic()
            .await
            .map_err(|e| e.to_string())?;
        let (updates, _) = broadcast::channel(4);
        let (shutdown, _) = tokio::sync::watch::channel(false);
        let telemetry = telemetry::Telemetry::open(storage.clone()).await?;
        let agents = agents::Agents::new(storage.agent_config().await.map_err(|e| e.to_string())?);
        let auth = auth::AuthState::new(storage.auth_config().await.map_err(|e| e.to_string())?);
        let docker =
            docker::DockerState::new(storage.docker_config().await.map_err(|e| e.to_string())?);
        let alerts = alerts::Alerts::new(storage.alert_rules().await.map_err(|e| e.to_string())?);
        let (alert_notifications, _) = broadcast::channel(64);
        Ok(Arc::new(Self {
            agent_listener_lock: Mutex::new(()),
            agents: Mutex::new(agents),
            alerts: Mutex::new(alerts),
            alert_notifications,
            auth,
            docker,
            host: RwLock::new(HostStatus::default()),
            host_epoch: std::sync::atomic::AtomicU64::new(0),
            telemetry,
            storage,
            settings: RwLock::new(settings),
            snapshot: RwLock::new(Snapshot {
                devices,
                diagnostic,
                ..Default::default()
            }),
            updates,
            inventory_lock: Mutex::new(()),
            write_lock: Mutex::new(()),
            diagnostic_lock: Mutex::new(()),
            shutdown,
        }))
    }
    pub fn stop(&self) {
        self.telemetry.stop();
        let _ = self.shutdown.send(true);
    }
    pub fn start(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let this = self.clone();
        let mut shutdown = this.shutdown.subscribe();
        tokio::spawn(async move {
            this.start_agents().await;
            let telemetry_task = this.telemetry.start();
            let host_task = tokio::spawn(infrastructure::run(this.clone()));
            let docker_task = tokio::spawn(docker::run(this.clone()));
            let inventory_engine = this.clone();
            let mut inventory_shutdown = this.shutdown.subscribe();
            let inventory = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                loop {
                    if let Err(e) = inventory_engine.refresh_devices().await {
                        tracing::warn!(%e,"inventory refresh");
                    }
                    let (gateway, gateway_interface) = platform::gateway().await;
                    let chosen = inventory_engine.settings.read().await.interface.clone();
                    let interfaces = inventory_engine.snapshot.read().await.interfaces.clone();
                    let interface = interfaces
                        .iter()
                        .find(|i| Some(&i.name) == chosen.as_ref())
                        .or_else(|| {
                            interfaces
                                .iter()
                                .find(|i| Some(&i.name) == gateway_interface.as_ref())
                        })
                        .or_else(|| interfaces.iter().find(|i| i.kind != "loopback"));
                    let wireless = platform::wireless(interface).await;
                    {
                        let mut s = inventory_engine.snapshot.write().await;
                        s.gateway = gateway;
                        s.gateway_interface = gateway_interface;
                        s.wireless = wireless;
                    }
                    tokio::select! {_=tokio::time::sleep(Duration::from_secs(15))=>{},_=inventory_shutdown.changed()=>break}
                }
            });
            let mut networks = Networks::new_with_refreshed_list();
            let mut previous: HashMap<String, (u64, u64)> = HashMap::new();
            let mut sessions: HashMap<String, (u64, u64)> = HashMap::new();
            let started = Instant::now();
            let mut last = Instant::now();
            let mut next_cleanup = Instant::now();
            loop {
                let delay = this.settings.read().await.interval_secs;
                tokio::select! { _=tokio::time::sleep(Duration::from_secs(delay))=>{}, _=shutdown.changed()=>break }
                networks.refresh(true);
                let elapsed = last.elapsed().as_secs_f64();
                last = Instant::now();
                let mut interfaces = Vec::new();
                for (name, data) in &networks {
                    let rx = data.total_received();
                    let tx = data.total_transmitted();
                    let old = previous.insert(name.clone(), (rx, tx));
                    let rates = old.map(|(r, t)| (delta(r, rx), delta(t, tx)));
                    let session = sessions.entry(name.clone()).or_default();
                    if let Some((r, t)) = rates {
                        session.0 = session.0.saturating_add(r.unwrap_or(0));
                        session.1 = session.1.saturating_add(t.unwrap_or(0));
                    }
                    let ips: Vec<String> = data
                        .ip_networks()
                        .iter()
                        .map(|network| network.addr.to_string())
                        .collect();
                    let mac = data.mac_address().to_string();
                    let is_wifi = std::path::Path::new(&format!("/sys/class/net/{name}/wireless"))
                        .exists()
                        || name.to_lowercase().contains("wi-fi")
                        || name.starts_with("wl");
                    let kind = if name == "lo" || name.to_lowercase().contains("loopback") {
                        "loopback"
                    } else if is_wifi {
                        "wifi"
                    } else if name.starts_with("en")
                        || name.starts_with("eth")
                        || name.to_lowercase().contains("ethernet")
                    {
                        "ethernet"
                    } else {
                        "unknown"
                    };
                    #[cfg(target_os = "linux")]
                    let status =
                        std::fs::read_to_string(format!("/sys/class/net/{name}/operstate"))
                            .ok()
                            .map(|s| match s.trim() {
                                "up" => "online",
                                "down" => "offline",
                                _ => "unknown",
                            })
                            .unwrap_or("unknown");
                    #[cfg(not(target_os = "linux"))]
                    let status = "unknown";
                    interfaces.push(Interface {
                        name: name.clone(),
                        kind: kind.into(),
                        status: status.into(),
                        addresses: ips,
                        mac: if mac == "00:00:00:00:00:00" {
                            None
                        } else {
                            Some(mac)
                        },
                        received: rx,
                        transmitted: tx,
                        download: rates.and_then(|v| v.0).map(|v| v as f64 / elapsed),
                        upload: rates.and_then(|v| v.1).map(|v| v as f64 / elapsed),
                        session_received: session.0,
                        session_transmitted: session.1,
                    });
                }
                previous.retain(|name, _| interfaces.iter().any(|i| &i.name == name));
                sessions.retain(|name, _| interfaces.iter().any(|i| &i.name == name));
                interfaces.sort_by(|a, b| a.name.cmp(&b.name));
                {
                    let mut s = this.snapshot.write().await;
                    for i in &interfaces {
                        if let Some(old) = s.interfaces.iter().find(|old| old.name == i.name) {
                            if old.status != i.status {
                                if let Err(e) = this
                                    .storage
                                    .event(
                                        "interface",
                                        &format!("{}: {} → {}", i.name, old.status, i.status),
                                    )
                                    .await
                                {
                                    tracing::warn!(%e,"event persistence failed");
                                }
                            }
                        }
                    }
                    s.timestamp = now();
                    s.uptime_secs = started.elapsed().as_secs();
                    s.interfaces = interfaces;
                }
                let persist_result: Result<(), String> = async {
                    let _guard = this.write_lock.lock().await;
                    let s = this.snapshot.read().await.clone();
                    for i in &s.interfaces {
                        this.storage
                            .sample(&Sample {
                                timestamp: s.timestamp,
                                interface: i.name.clone(),
                                download: i.download,
                                upload: i.upload,
                                latency: None,
                                packet_loss: None,
                                received: i.received,
                                transmitted: i.transmitted,
                            })
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    if Instant::now() >= next_cleanup {
                        this.storage
                            .cleanup(this.settings.read().await.retention_days)
                            .await
                            .map_err(|e| e.to_string())?;
                        next_cleanup = Instant::now() + Duration::from_secs(300);
                    }
                    Ok(())
                }
                .await;
                if let Err(e) = persist_result {
                    tracing::error!(%e,"storage failure");
                    let mut s = this.snapshot.write().await;
                    if !s.limitations.iter().any(|s| s.starts_with("Storage:")) {
                        s.limitations.push(format!("Storage: {e}"));
                    }
                }
                let events = this.storage.events().await.unwrap_or_default();
                let mut s = this.snapshot.write().await;
                s.events = events;
                let _ = this.updates.send(s.clone());
            }
            this.stop_agents().await;
            this.telemetry.stop();
            let _ = telemetry_task.await;
            let _ = host_task.await;
            let _ = docker_task.await;
            inventory.abort();
            let _ = inventory.await;
        })
    }
    pub async fn refresh_devices(&self) -> Result<Vec<Device>, String> {
        let _guard = self.inventory_lock.lock().await;
        let fresh = match platform::neighbors().await {
            Ok(v) => v,
            Err(e) => {
                let mut s = self.snapshot.write().await;
                s.limitations.retain(|s| !s.starts_with("Inventory:"));
                s.limitations.push(format!("Inventory: {e}"));
                return Err(e);
            }
        };
        let _write = self.write_lock.lock().await;
        let mut known = self.storage.devices().await.map_err(|e| e.to_string())?;
        for old in &mut known {
            if !fresh
                .iter()
                .any(|d| d.ip == old.ip && d.interface == old.interface)
            {
                if old.status != "unknown" {
                    self.storage
                        .event(
                            "availability",
                            &format!(
                                "{}: {} → unknown (no longer in OS cache)",
                                old.ip, old.status
                            ),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                }
                old.status = "unknown".into();
                self.storage.device(old).await.map_err(|e| e.to_string())?;
            }
        }
        for mut d in fresh {
            if let Some(old) = known
                .iter()
                .find(|old| old.ip == d.ip && old.interface == d.interface)
            {
                d.first_seen = old.first_seen;
                d.name = old.name.clone();
                if d.status != old.status {
                    self.storage
                        .event(
                            "availability",
                            &format!("{}: {} → {}", d.ip, old.status, d.status),
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                }
            } else {
                self.storage
                    .event("device", &format!("Observed {} on {}", d.ip, d.interface))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            self.storage.device(&d).await.map_err(|e| e.to_string())?;
        }
        let devices = self.storage.devices().await.map_err(|e| e.to_string())?;
        let mut s = self.snapshot.write().await;
        s.devices = devices.clone();
        s.limitations.retain(|s| !s.starts_with("Inventory:"));
        Ok(devices)
    }
    pub async fn rename_device(&self, ip: &str, interface: &str, name: &str) -> Result<(), String> {
        if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control)
        {
            return Err("Device name must contain 1–80 characters".into());
        }
        let _guard = self.inventory_lock.lock().await;
        let _write = self.write_lock.lock().await;
        let mut devices = self.storage.devices().await.map_err(|e| e.to_string())?;
        let d = devices
            .iter_mut()
            .find(|d| d.ip == ip && d.interface == interface)
            .ok_or("Device not found")?;
        d.name = Some(name.trim().into());
        self.storage.device(d).await.map_err(|e| e.to_string())?;
        self.storage
            .event("admin", &format!("Renamed {ip}"))
            .await
            .map_err(|e| e.to_string())?;
        self.snapshot.write().await.devices = devices;
        Ok(())
    }
    pub async fn save_settings(&self, settings: Settings) -> Result<(), String> {
        settings.validate()?;
        let _write = self.write_lock.lock().await;
        self.storage
            .save_settings(&settings)
            .await
            .map_err(|e| e.to_string())?;
        *self.settings.write().await = settings;
        Ok(())
    }
    pub async fn clear_history(&self) -> Result<(), String> {
        let _guard = self.write_lock.lock().await;
        self.host_epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.telemetry.clear_history().await?;
        let mut s = self.snapshot.write().await;
        s.events.clear();
        s.diagnostic = None;
        Ok(())
    }
    pub async fn diagnose(&self, target: &str) -> Result<Diagnostic, String> {
        let _guard = self
            .diagnostic_lock
            .try_lock()
            .map_err(|_| "A diagnostic is already running")?;
        let gateway = self.snapshot.read().await.gateway.clone();
        let result = diagnostics::run(target, gateway.as_deref()).await?;
        let _write = self.write_lock.lock().await;
        self.storage
            .event("diagnostic", &format!("Checks completed for {target}"))
            .await
            .map_err(|e| e.to_string())?;
        self.storage
            .diagnostic(&result)
            .await
            .map_err(|e| e.to_string())?;
        self.snapshot.write().await.diagnostic = Some(result.clone());
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counter_reset_is_unavailable() {
        assert_eq!(delta(100, 150), Some(50));
        assert_eq!(delta(100, 10), None);
        assert_eq!(delta(u64::MAX, 0), None);
    }
}

/// Omit unchanged inventory and event lists from per-second transport messages.
/// A new subscriber always receives a complete snapshot before patches.
pub fn stream_payload(snapshot: &Snapshot, previous: Option<&Snapshot>) -> serde_json::Value {
    let mut payload = serde_json::to_value(snapshot).expect("Snapshot is serializable");
    if let Some(previous) = previous {
        let fields = payload.as_object_mut().unwrap();
        if snapshot.devices == previous.devices {
            fields.remove("devices");
        }
        if snapshot.events == previous.events {
            fields.remove("events");
        }
        if snapshot.limitations == previous.limitations {
            fields.remove("limitations");
        }
    }
    payload
}
