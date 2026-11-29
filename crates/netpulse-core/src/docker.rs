use crate::Engine;
use netpulse_common::*;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};
use tokio::sync::{watch, RwLock};

pub(crate) struct DockerState {
    pub(crate) config: RwLock<DockerConfig>,
    pub(crate) status: RwLock<DockerStatus>,
    notify: watch::Sender<u64>,
}

impl DockerState {
    pub(crate) fn new(config: DockerConfig) -> Self {
        let initial = DockerStatus {
            enabled: config.enabled,
            state: if config.enabled {
                "starting".into()
            } else {
                "disabled".into()
            },
            endpoint: config.endpoint.clone(),
            ..Default::default()
        };
        let (notify, _) = watch::channel(0);
        Self {
            config: RwLock::new(config),
            status: RwLock::new(initial),
            notify,
        }
    }
}

pub(crate) async fn run(engine: Arc<Engine>) {
    let mut shutdown = engine.shutdown.subscribe();
    let mut config_changed = engine.docker.notify.subscribe();

    loop {
        if *shutdown.borrow() {
            break;
        }
        let cfg = engine.docker.config.read().await.clone();
        if !cfg.enabled {
            *engine.docker.status.write().await = DockerStatus {
                enabled: false,
                state: "disabled".into(),
                endpoint: cfg.endpoint.clone(),
                ..Default::default()
            };
            tokio::select! {
                _ = config_changed.changed() => continue,
                _ = shutdown.changed() => break,
            }
        }

        let epoch = engine.host_epoch.load(Ordering::Acquire);
        let next = tokio::select! {
            next=netpulse_docker::collect_docker_status(cfg.endpoint.as_deref())=>next,
            _=config_changed.changed()=>continue,
            _=shutdown.changed()=>break,
        };
        let _write = engine.write_lock.lock().await;
        if *engine.docker.config.read().await != cfg {
            continue;
        }
        let ts = next.last_updated.unwrap_or_else(now);
        let persist_err = if next.state == "connected" && !next.containers.is_empty() {
            if epoch == engine.host_epoch.load(Ordering::Acquire) {
                engine
                    .storage
                    .container_samples(ts, &next.containers)
                    .await
                    .err()
                    .map(|e| format!("Docker history: {e}"))
            } else {
                None
            }
        } else {
            None
        };

        let mut final_status = next;
        if let Some(err) = persist_err {
            final_status.error = Some(match final_status.error {
                Some(prev) => format!("{prev}; {err}"),
                None => err,
            });
        }
        *engine.docker.status.write().await = final_status;
        drop(_write);

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(cfg.interval_secs)) => {},
            _ = config_changed.changed() => {},
            _ = shutdown.changed() => break,
        }
    }
}

impl Engine {
    pub async fn docker_config(&self) -> DockerConfig {
        self.docker.config.read().await.clone()
    }

    pub async fn docker_status(&self) -> DockerStatus {
        self.docker.status.read().await.clone()
    }

    pub async fn save_docker_config(
        &self,
        mut config: DockerConfig,
    ) -> Result<DockerConfig, String> {
        config.endpoint = config
            .endpoint
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        validate_docker_config(&config)?;
        let _write = self.write_lock.lock().await;
        self.storage
            .save_docker_config(&config)
            .await
            .map_err(|e| e.to_string())?;
        *self.docker.config.write().await = config.clone();
        if !config.enabled {
            *self.docker.status.write().await = DockerStatus {
                enabled: false,
                state: "disabled".into(),
                endpoint: config.endpoint.clone(),
                ..Default::default()
            };
        }
        let next_gen = *self.docker.notify.borrow() + 1;
        let _ = self.docker.notify.send(next_gen);
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn changing_configuration_and_shutdown_cancel_a_stalled_poll() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (accepted, waiting) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            let _ = accepted.send(());
            std::future::pending::<()>().await;
        });
        let engine = Engine::open(std::path::Path::new(":memory:"))
            .await
            .unwrap();
        engine
            .save_docker_config(DockerConfig {
                enabled: true,
                endpoint: Some(format!("tcp://{address}")),
                interval_secs: 5,
            })
            .await
            .unwrap();
        let worker = tokio::spawn(run(engine.clone()));
        tokio::time::timeout(Duration::from_secs(2), waiting)
            .await
            .unwrap()
            .unwrap();
        engine
            .save_docker_config(DockerConfig::default())
            .await
            .unwrap();
        engine.stop();
        tokio::time::timeout(Duration::from_secs(1), worker)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(engine.docker_status().await.state, "disabled");
        server.abort();
    }
}
