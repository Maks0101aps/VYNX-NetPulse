mod collector;
pub mod decoder;
mod runtime;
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
    time::Duration,
};
use tokio::sync::{watch, Mutex, RwLock};

pub struct Telemetry {
    pub storage: Storage,
    config: RwLock<TelemetryConfig>,
    pub status: RwLock<TelemetryStatus>,
    secrets: Mutex<HashMap<String, (snmp::Credentials, u64)>>,
    credential_revision: AtomicU64,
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
            credential_revision: AtomicU64::new(0),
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
        self.secrets.lock().await.insert(
            input.profile_id,
            (
                input.credentials,
                self.credential_revision.fetch_add(1, Ordering::Relaxed),
            ),
        );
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
            .map(|(secret, _)| secret.clone())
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
        runtime::start(self.clone())
    }
}
#[cfg(test)]
mod tests;
