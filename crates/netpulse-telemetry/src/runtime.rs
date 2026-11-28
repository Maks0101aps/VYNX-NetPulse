use crate::{collector, snmp, Telemetry};
use netpulse_common::*;
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};
use tokio::{
    sync::mpsc,
    task::{JoinHandle, JoinSet},
};
struct Poller {
    profile: SnmpProfile,
    revision: u64,
    task: JoinHandle<()>,
}
pub fn start(this: Arc<Telemetry>) -> JoinHandle<()> {
    let mut changed = this.changed.subscribe();
    let mut shutdown = this.shutdown.subscribe();
    tokio::spawn(async move {
        let mut collector_config = None;
        let mut collection = JoinSet::new();
        let mut pollers: HashMap<String, Poller> = HashMap::new();
        loop {
            let config = this.config().await;
            let retry =
                this.status.read().await.collector.state == "error" && collection.is_empty();
            if collector_config.as_ref() != Some(&config.collector) || retry {
                collection.abort_all();
                while collection.join_next().await.is_some() {}
                this.status.write().await.collector = CollectorStatus {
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
                };
                if config.collector.enabled {
                    match tokio::net::UdpSocket::bind(config.collector.bind).await {
                        Ok(socket) => {
                            {
                                let mut state = this.status.write().await;
                                state.collector.state = "listening".into();
                                state.collector.bind =
                                    socket.local_addr().ok().map(|a| a.to_string());
                                state.collector.started_at = Some(now());
                            }
                            let (tx, rx) = mpsc::channel(32);
                            collection.spawn(collector::receive(
                                this.clone(),
                                socket,
                                config.collector.clone(),
                                tx,
                            ));
                            collection.spawn(collector::persist(this.clone(), rx));
                        }
                        Err(e) => {
                            let mut s = this.status.write().await;
                            s.collector.state = "error".into();
                            s.collector.error = Some(format!("Cannot bind flow collector: {e}"));
                        }
                    }
                }
                collector_config = Some(config.collector.clone());
            }
            let credential_ids: std::collections::HashSet<_> =
                this.secrets.lock().await.keys().cloned().collect();
            let desired: HashMap<_, _> = {
                let secrets = this.secrets.lock().await;
                config
                    .snmp
                    .iter()
                    .filter(|p| p.enabled)
                    .filter_map(|p| {
                        secrets.get(&p.id).map(|(secret, revision)| {
                            (p.id.clone(), (p.clone(), secret.clone(), *revision))
                        })
                    })
                    .collect()
            };
            let obsolete: Vec<_> = pollers
                .iter()
                .filter(|(id, job)| {
                    desired.get(*id).is_none_or(|(profile, _, revision)| {
                        profile != &job.profile
                            || *revision != job.revision
                            || job.task.is_finished()
                    })
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in obsolete {
                if let Some(job) = pollers.remove(&id) {
                    job.task.abort();
                    let _ = job.task.await;
                }
            }
            {
                let mut state = this.status.write().await;
                state.snmp = config
                    .snmp
                    .iter()
                    .map(|p| {
                        if pollers.contains_key(&p.id) {
                            if let Some(old) = state.snmp.iter().find(|s| s.id == p.id) {
                                return old.clone();
                            }
                        }
                        SnmpStatus {
                            id: p.id.clone(),
                            credentials_available: credential_ids.contains(&p.id),
                            state: if !p.enabled {
                                "disabled"
                            } else if desired.contains_key(&p.id) {
                                "starting"
                            } else {
                                "credentials_required"
                            }
                            .into(),
                            ..Default::default()
                        }
                    })
                    .collect();
            }
            for (id, (profile, secret, revision)) in desired {
                pollers.entry(id).or_insert_with(|| {
                    let task = tokio::spawn(poll_profile(this.clone(), profile.clone(), secret));
                    Poller {
                        profile,
                        revision,
                        task,
                    }
                });
            }
            let stopping = tokio::select! {
             _=changed.changed()=>false,
             _=shutdown.changed()=>true,
             _=collection.join_next(),if !collection.is_empty()=>{
              collection.abort_all();while collection.join_next().await.is_some(){}
              {let mut state=this.status.write().await;state.collector.state="error".into();if state.collector.error.is_none(){state.collector.error=Some("Flow collector stopped unexpectedly; save configuration to retry".into());}}
              collector_config=None;
              tokio::select!{_=changed.changed()=>false,_=shutdown.changed()=>true}
             }
            };
            if stopping {
                break;
            }
        }
        collection.abort_all();
        while collection.join_next().await.is_some() {}
        for (_, job) in pollers {
            job.task.abort();
            let _ = job.task.await;
        }
    })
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
                        let complete = samples.iter().all(|i| {
                            i.received.is_some()
                                && i.transmitted.is_some()
                                && i.uptime_ticks.is_some()
                                && i.discontinuity_ticks.is_some()
                        });
                        s.state = if stored.is_err() {
                            "error"
                        } else if complete {
                            "online"
                        } else {
                            "limited"
                        }
                        .into();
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
