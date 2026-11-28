use crate::{decoder::Decoder, Telemetry};
use netpulse_common::*;
use std::{
    net::{IpAddr, SocketAddr},
    sync::{atomic::Ordering, Arc},
};
use tokio::{net::UdpSocket, sync::mpsc};
pub struct Batch {
    epoch: u64,
    exporter: String,
    records: Vec<FlowRecord>,
}
fn canonical(peer: SocketAddr) -> SocketAddr {
    match peer.ip() {
        IpAddr::V6(ip) => ip
            .to_ipv4_mapped()
            .map(|ip| SocketAddr::new(IpAddr::V4(ip), peer.port()))
            .unwrap_or(peer),
        _ => peer,
    }
}
pub async fn receive(
    manager: Arc<Telemetry>,
    socket: UdpSocket,
    config: FlowCollectorConfig,
    tx: mpsc::Sender<Batch>,
) {
    let mut buffer = vec![0u8; 65536];
    let mut decoder = Decoder::default();
    loop {
        let (length, peer) = match socket.recv_from(&mut buffer).await {
            Ok(v) => v,
            Err(e) => {
                let mut s = manager.status.write().await;
                s.collector.state = "error".into();
                s.collector.error = Some(format!("UDP receive failed: {e}"));
                break;
            }
        };
        let peer = canonical(peer);
        let Some(exporter) = config
            .exporters
            .iter()
            .find(|e| e.address.to_canonical() == peer.ip())
        else {
            let mut s = manager.status.write().await;
            s.collector.rejected = s.collector.rejected.saturating_add(1);
            buffer[..length].fill(0);
            continue;
        };
        let epoch = manager.history_epoch.load(Ordering::Relaxed);
        let result = decoder.decode(&buffer[..length], peer, &exporter.id, now());
        buffer[..length].fill(0);
        let mut s = manager.status.write().await;
        let stats = s
            .collector
            .exporters
            .iter_mut()
            .find(|s| s.id == exporter.id)
            .unwrap();
        stats.datagrams = stats.datagrams.saturating_add(1);
        match result {
            Err(_) => stats.malformed = stats.malformed.saturating_add(1),
            Ok(decoded) => {
                stats.last_seen = Some(now());
                stats.missing_templates = stats
                    .missing_templates
                    .saturating_add(decoded.missing_templates);
                stats.unsupported = stats.unsupported.saturating_add(decoded.unsupported);
                if decoded.duplicate {
                    stats.duplicates = stats.duplicates.saturating_add(1);
                    continue;
                }
                let count = decoded.records.len() as u64;
                if !decoded.records.is_empty()
                    && tx
                        .try_send(Batch {
                            epoch,
                            exporter: exporter.id.clone(),
                            records: decoded.records,
                        })
                        .is_err()
                {
                    stats.dropped = stats.dropped.saturating_add(count);
                    s.collector.dropped = s.collector.dropped.saturating_add(count);
                }
            }
        }
    }
}
pub async fn persist(manager: Arc<Telemetry>, mut rx: mpsc::Receiver<Batch>) {
    while let Some(batch) = rx.recv().await {
        let _guard = manager.write_guard.lock().await;
        if batch.epoch != manager.history_epoch.load(Ordering::Relaxed) {
            continue;
        }
        let result = manager.storage.insert_flows(&batch.records).await;
        let mut status = manager.status.write().await;
        if let Some(e) = status
            .collector
            .exporters
            .iter_mut()
            .find(|e| e.id == batch.exporter)
        {
            if result.is_ok() {
                e.records = e.records.saturating_add(batch.records.len() as u64);
            } else {
                e.dropped = e.dropped.saturating_add(batch.records.len() as u64);
            }
        }
        if let Err(e) = result {
            status.collector.error = Some(format!("Telemetry storage failed: {e}"));
            status.collector.dropped = status
                .collector
                .dropped
                .saturating_add(batch.records.len() as u64);
        }
    }
}
