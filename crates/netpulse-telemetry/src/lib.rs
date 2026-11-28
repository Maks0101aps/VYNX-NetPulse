mod collector;
pub mod decoder;
mod sflow;
pub mod snmp;
use netpulse_common::*;
use netpulse_storage::Storage;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio::task::JoinSet;

pub struct Telemetry {
    pub storage: Storage,
    config: RwLock<TelemetryConfig>,
    pub status: RwLock<TelemetryStatus>,
    secrets: Mutex<HashMap<String, snmp::Credentials>>,
    changed: watch::Sender<u64>,
    shutdown: watch::Sender<bool>,
    write_guard: Mutex<()>,
    config_guard: Mutex<()>,
    history_epoch: AtomicU64,
    discover_guard: Mutex<()>,
}
impl Telemetry {
    pub async fn open(storage: Storage) -> Result<Arc<Self>, String> {
        let config = storage
            .telemetry_config()
            .await
            .map_err(|e| e.to_string())?;
        let (changed, _) = watch::channel(0);
        let (shutdown, _) = watch::channel(false);
        Ok(Arc::new(Self {
            storage,
            config: RwLock::new(config),
            status: RwLock::new(TelemetryStatus::default()),
            secrets: Mutex::new(HashMap::new()),
            changed,
            shutdown,
            write_guard: Mutex::new(()),
            config_guard: Mutex::new(()),
            history_epoch: AtomicU64::new(0),
            discover_guard: Mutex::new(()),
        }))
    }
    pub async fn config(&self) -> TelemetryConfig {
        self.config.read().await.clone()
    }
    pub async fn save_config(&self, config: TelemetryConfig) -> Result<(), String> {
        config.validate()?;
        let _guard = self.config_guard.lock().await;
        let old = self.config().await;
        self.storage
            .save_telemetry_config(&config)
            .await
            .map_err(|e| e.to_string())?;
        self.secrets.lock().await.retain(|id, _| {
            config.snmp.iter().any(|p| {
                &p.id == id
                    && old.snmp.iter().any(|o| {
                        o.id == p.id
                            && o.address == p.address
                            && o.port == p.port
                            && o.username == p.username
                            && o.context == p.context
                            && o.auth_protocol == p.auth_protocol
                    })
            })
        });
        *self.config.write().await = config;
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
        Ok(())
    }
    pub async fn set_credentials(&self, input: snmp::CredentialInput) -> Result<(), String> {
        input.credentials.validate()?;
        let _guard = self.config_guard.lock().await;
        if !self
            .config
            .read()
            .await
            .snmp
            .iter()
            .any(|p| p.id == input.profile_id)
        {
            return Err("SNMP profile not found".into());
        }
        self.secrets
            .lock()
            .await
            .insert(input.profile_id, input.credentials);
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
        Ok(())
    }
    pub async fn forget_credentials(&self, id: &str) -> Result<(), String> {
        self.secrets.lock().await.remove(id);
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
        Ok(())
    }
    pub async fn discover(&self, id: &str) -> Result<Vec<DiscoveredInterface>, String> {
        let _guard = self
            .discover_guard
            .try_lock()
            .map_err(|_| "Interface discovery is already running")?;
        let profile = self
            .config
            .read()
            .await
            .snmp
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or("SNMP profile not found")?;
        let secret = self
            .secrets
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or("Enter SNMP credentials for this application session")?;
        tokio::time::timeout(Duration::from_secs(15), snmp::discover(&profile, &secret))
            .await
            .map_err(|_| "SNMP interface discovery timed out".to_string())?
    }
    pub async fn clear_history(&self) -> Result<(), String> {
        let _guard = self.write_guard.lock().await;
        self.history_epoch.fetch_add(1, Ordering::Relaxed);
        self.storage
            .clear_history()
            .await
            .map_err(|e| e.to_string())
    }
    pub fn stop(&self) {
        let _ = self.shutdown.send(true);
    }
    pub fn start(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let this = self.clone();
        let mut changed = self.changed.subscribe();
        let mut shutdown = self.shutdown.subscribe();
        tokio::spawn(async move {
            loop {
                let config = this.config().await;
                let mut tasks = JoinSet::new();
                *this.status.write().await = TelemetryStatus {
                    collector: CollectorStatus {
                        state: if config.collector.enabled {
                            "starting"
                        } else {
                            "disabled"
                        }
                        .into(),
                        exporters: config
                            .collector
                            .exporters
                            .iter()
                            .map(|e| ExporterStatus {
                                id: e.id.clone(),
                                ..Default::default()
                            })
                            .collect(),
                        ..Default::default()
                    },
                    snmp: config
                        .snmp
                        .iter()
                        .map(|p| SnmpStatus {
                            id: p.id.clone(),
                            state: if p.enabled {
                                "credentials_required"
                            } else {
                                "disabled"
                            }
                            .into(),
                            ..Default::default()
                        })
                        .collect(),
                };
                if config.collector.enabled {
                    match tokio::net::UdpSocket::bind(config.collector.bind).await {
                        Ok(socket) => {
                            {
                                let mut status = this.status.write().await;
                                status.collector.state = "listening".into();
                                status.collector.bind =
                                    socket.local_addr().ok().map(|a| a.to_string());
                                status.collector.started_at = Some(now());
                            }
                            let (tx, rx) = mpsc::channel(32);
                            tasks.spawn(collector::receive(
                                this.clone(),
                                socket,
                                config.collector,
                                tx,
                            ));
                            tasks.spawn(collector::persist(this.clone(), rx));
                        }
                        Err(e) => {
                            let mut s = this.status.write().await;
                            s.collector.state = "error".into();
                            s.collector.error = Some(format!("Cannot bind flow collector: {e}"));
                        }
                    }
                }
                for profile in config.snmp.into_iter().filter(|p| p.enabled) {
                    let secret = this.secrets.lock().await.get(&profile.id).cloned();
                    if let Some(secret) = secret {
                        tasks.spawn(poll_profile(this.clone(), profile, secret));
                    }
                }
                let stopping =
                    tokio::select! {_=changed.changed()=>false,_=shutdown.changed()=>true};
                tasks.abort_all();
                while tasks.join_next().await.is_some() {}
                if stopping {
                    break;
                }
            }
        })
    }
}
async fn poll_profile(manager: Arc<Telemetry>, profile: SnmpProfile, secret: snmp::Credentials) {
    let mut session = None;
    let mut baseline: HashMap<u32, (RouterSample, Instant)> = HashMap::new();
    loop {
        let epoch = manager.history_epoch.load(Ordering::Relaxed);
        let result = async {
            if session.is_none() {
                session = Some(snmp::connect(&profile, &secret).await?);
            }
            snmp::poll(session.as_mut().unwrap(), &profile).await
        }
        .await;
        match result {
            Ok(mut samples) => {
                let clock = Instant::now();
                for s in &mut samples {
                    if let Some((previous, at)) = baseline.get(&s.if_index) {
                        let elapsed = clock.duration_since(*at).as_secs_f64();
                        if elapsed < profile.interval_secs as f64 * 3.0 {
                            snmp::apply_rates(s, previous, elapsed);
                        }
                    }
                    baseline.insert(s.if_index, (s.clone(), clock));
                }
                let _guard = manager.write_guard.lock().await;
                if epoch == manager.history_epoch.load(Ordering::Relaxed) {
                    let stored = manager.storage.insert_router_samples(&samples).await;
                    let mut status = manager.status.write().await;
                    if let Some(s) = status.snmp.iter_mut().find(|s| s.id == profile.id) {
                        s.last_success = Some(now());
                        s.state = if stored.is_ok() { "online" } else { "error" }.into();
                        s.error = stored
                            .err()
                            .map(|e| format!("SNMP history storage failed: {e}"));
                        s.interfaces = samples;
                    }
                }
            }
            Err(e) => {
                session = None;
                baseline.clear();
                let mut status = manager.status.write().await;
                if let Some(s) = status.snmp.iter_mut().find(|s| s.id == profile.id) {
                    s.state = "error".into();
                    s.error = Some(e);
                    for i in &mut s.interfaces {
                        i.download = None;
                        i.upload = None;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(profile.interval_secs)).await;
    }
}
#[cfg(test)]
mod tests;
