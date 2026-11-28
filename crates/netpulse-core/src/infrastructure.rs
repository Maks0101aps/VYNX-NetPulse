use crate::Engine;
use netpulse_common::*;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};
use sysinfo::{Disks, System};

struct Sampler {
    system: System,
    disks: Disks,
    primed: bool,
}
impl Sampler {
    fn new() -> Self {
        Self {
            system: System::new(),
            disks: Disks::new(),
            primed: false,
        }
    }
    fn sample(&mut self) -> HostSample {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.disks.refresh(true);
        let supported = sysinfo::IS_SUPPORTED_SYSTEM;
        let cpu = self.system.global_cpu_usage() as f64;
        let cpu_percent = (supported
            && self.primed
            && !self.system.cpus().is_empty()
            && cpu.is_finite()
            && (0.0..=100.0).contains(&cpu))
        .then_some(cpu);
        self.primed = true;
        let total = self.system.total_memory();
        let available = self.system.available_memory();
        let valid_memory = supported && total > 0 && available <= total;
        let swap_total = self.system.total_swap();
        let swap_used = self.system.used_swap();
        let valid_swap = supported && swap_used <= swap_total;
        // Refresh individually to distinguish a failed read from a valid full/empty volume.
        let disks = self
            .disks
            .list_mut()
            .iter_mut()
            .take(128)
            .map(|d| {
                let valid =
                    d.refresh() && d.total_space() > 0 && d.available_space() <= d.total_space();
                HostDisk {
                    mount: d
                        .mount_point()
                        .to_string_lossy()
                        .chars()
                        .take(1024)
                        .collect(),
                    filesystem: d.file_system().to_string_lossy().chars().take(80).collect(),
                    total: valid.then(|| d.total_space()),
                    available: valid.then(|| d.available_space()),
                    removable: d.is_removable(),
                }
            })
            .collect();
        HostSample {
            timestamp: now(),
            hostname: System::host_name(),
            os: System::long_os_version(),
            uptime_secs: supported.then(System::uptime),
            logical_cpus: self.system.cpus().len(),
            cpu_percent,
            memory_total: valid_memory.then_some(total),
            memory_available: valid_memory.then_some(available),
            swap_total: valid_swap.then_some(swap_total),
            swap_used: valid_swap.then_some(swap_used),
            disks,
            disks_truncated: self.disks.list().len() > 128,
        }
    }
}

pub(crate) async fn run(engine: Arc<Engine>) {
    let mut shutdown = engine.shutdown.subscribe();
    let mut sampler = Sampler::new();
    loop {
        if *shutdown.borrow() {
            break;
        }
        let epoch = engine.host_epoch.load(Ordering::Acquire);
        // One blocking job at a time; CPU/memory/disk OS calls never occupy the Tokio executor.
        let work = tokio::task::spawn_blocking(move || {
            let sample = sampler.sample();
            (sampler, sample)
        });
        let result = tokio::select! {
            result = work => result,
            _ = shutdown.changed() => break,
        };
        match result {
            Ok((next, sample)) => {
                sampler = next;
                let _write = engine.write_lock.lock().await;
                let error = if epoch == engine.host_epoch.load(Ordering::Acquire) {
                    engine.evaluate_alerts(&sample).await;
                    engine
                        .storage
                        .host_sample(&sample)
                        .await
                        .err()
                        .map(|e| format!("Host history: {e}"))
                } else {
                    None
                };
                *engine.host.write().await = HostStatus {
                    sample: Some(sample),
                    error,
                };
            }
            Err(e) => {
                engine.host.write().await.error = Some(format!("Host collection: {e}"));
                sampler = Sampler::new();
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(5)) => {},
            _ = shutdown.changed() => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_cpu_read_is_unavailable_and_capacities_are_consistent() {
        let mut sampler = Sampler::new();
        let sample = sampler.sample();
        assert!(sample.cpu_percent.is_none());
        assert!(sample.disks.len() <= 128);
        if let (Some(t), Some(a)) = (sample.memory_total, sample.memory_available) {
            assert!(t > 0 && a <= t);
        }
        assert_eq!(capacity_percent(Some(100), Some(25)), Some(75.0));
        assert_eq!(capacity_percent(Some(0), Some(0)), None);
        assert_eq!(capacity_percent(Some(100), Some(101)), None);
    }
}
