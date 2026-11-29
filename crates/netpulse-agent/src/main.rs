use netpulse_common::*;
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use sysinfo::{Disks, Networks, System};

struct Config {
    server: String,
    agent_id: String,
    token: String,
    interval_secs: u64,
    ca_cert: Option<PathBuf>,
    docker: bool,
    once: bool,
}

fn parse_args() -> Result<Option<Config>, String> {
    let mut server = std::env::var("NETPULSE_AGENT_SERVER").ok();
    let mut agent_id = std::env::var("NETPULSE_AGENT_ID").ok();
    let mut token = std::env::var("NETPULSE_AGENT_TOKEN").ok();
    let mut token_file = std::env::var("NETPULSE_AGENT_TOKEN_FILE").ok();
    let mut interval_secs: u64 = std::env::var("NETPULSE_AGENT_INTERVAL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let mut ca_cert = std::env::var("NETPULSE_AGENT_CA_CERT")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let mut docker = std::env::var("NETPULSE_AGENT_DOCKER")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let mut once = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "VYNX NetPulse Agent {VERSION}\n\n\
                     USAGE:\n  netpulse-agent --server <URL> --id <AGENT_ID> --token <TOKEN> [OPTIONS]\n\n\
                     OPTIONS:\n  --server <URL>       Core server URL (or NETPULSE_AGENT_SERVER)\n  \
                     --id <ID>            Registered agent ID (or NETPULSE_AGENT_ID)\n  \
                     --token <TOKEN>      Bearer token (prefer NETPULSE_AGENT_TOKEN_FILE)\n  --token-file <PATH>  Read token from a protected file\n  \
                     --interval <SECS>    Reporting interval 5-300s (default: 5)\n  \
                     --docker             Collect local Docker container stats (or NETPULSE_AGENT_DOCKER=1)\n  \
                     --ca-cert <PATH>     Optional PEM CA certificate for HTTPS servers\n  \
                     --once               Collect one reading, push once, and exit\n  \
                     -V, --version        Print version"
                );
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("netpulse-agent {VERSION}");
                return Ok(None);
            }
            "--server" => server = Some(args.next().ok_or("Missing value for --server")?),
            "--id" => agent_id = Some(args.next().ok_or("Missing value for --id")?),
            "--token" => token = Some(args.next().ok_or("Missing value for --token")?),
            "--token-file" => {
                token_file = Some(args.next().ok_or("Missing value for --token-file")?)
            }
            "--interval" => {
                let val = args.next().ok_or("Missing value for --interval")?;
                interval_secs = val
                    .parse()
                    .map_err(|_| "Invalid interval; expected 5–300 seconds".to_string())?;
            }
            "--ca-cert" => {
                ca_cert = Some(PathBuf::from(
                    args.next().ok_or("Missing value for --ca-cert")?,
                ));
            }
            "--docker" => docker = true,
            "--once" => once = true,
            other => return Err(format!("Unknown argument: {other}")),
        }
    }

    let server = server
        .filter(|s| !s.trim().is_empty())
        .ok_or("Missing --server or NETPULSE_AGENT_SERVER")?;
    let url = reqwest::Url::parse(&server).map_err(|_| "Invalid server URL")?;
    let loopback = url.host_str().is_some_and(|h| {
        h == "localhost"
            || h.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
    {
        return Err("Use HTTPS for remote agents, or HTTP on loopback; URL credentials, query and fragments are not supported".into());
    }
    let agent_id = agent_id
        .filter(|s| !s.trim().is_empty())
        .ok_or("Missing --id or NETPULSE_AGENT_ID")?;
    if let Some(path) = token_file {
        if std::fs::metadata(&path)
            .map_err(|_| "Cannot read agent token file")?
            .len()
            > 4096
        {
            return Err("Agent token file is too large".into());
        }
        token = Some(
            std::fs::read_to_string(path)
                .map_err(|_| "Cannot read agent token file")?
                .trim()
                .to_string(),
        );
    }
    let token = token
        .filter(|s| !s.trim().is_empty())
        .ok_or("Missing --token or NETPULSE_AGENT_TOKEN")?;
    if token.len() > 256 || token.chars().any(char::is_control) {
        return Err("Invalid agent token".into());
    }
    if !(5..=300).contains(&interval_secs) {
        return Err("Interval must be 5–300 seconds".into());
    }
    if !agent_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || agent_id.len() > 48
    {
        return Err("Invalid agent ID".into());
    }

    Ok(Some(Config {
        server: server.trim_end_matches('/').to_string(),
        agent_id,
        token,
        interval_secs,
        ca_cert,
        docker,
        once,
    }))
}

struct AgentSampler {
    system: System,
    disks: Disks,
    networks: Networks,
    previous: HashMap<String, (u64, u64)>,
    last_net: Instant,
    primed: bool,
}

impl AgentSampler {
    fn new() -> Self {
        Self {
            system: System::new(),
            disks: Disks::new(),
            networks: Networks::new_with_refreshed_list(),
            previous: HashMap::new(),
            last_net: Instant::now(),
            primed: false,
        }
    }

    fn collect(&mut self, agent_id: &str) -> AgentReport {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.disks.refresh(true);
        self.networks.refresh(true);
        let elapsed = self.last_net.elapsed().as_secs_f64().max(0.001);
        self.last_net = Instant::now();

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

        let mut interfaces = Vec::new();
        for (name, data) in self.networks.iter().take(128) {
            let rx = data.total_received();
            let tx = data.total_transmitted();
            let old = self.previous.insert(name.clone(), (rx, tx));
            let download = old
                .and_then(|(r, _)| rx.checked_sub(r))
                .map(|v| v as f64 / elapsed);
            let upload = old
                .and_then(|(_, t)| tx.checked_sub(t))
                .map(|v| v as f64 / elapsed);
            let kind = if name == "lo" || name.to_lowercase().contains("loopback") {
                "loopback"
            } else if name.starts_with("wl") || name.to_lowercase().contains("wi-fi") {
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
            let status = std::fs::read_to_string(format!("/sys/class/net/{name}/operstate"))
                .ok()
                .map(|s| match s.trim() {
                    "up" => "online",
                    "down" => "offline",
                    _ => "unknown",
                })
                .unwrap_or("unknown");
            #[cfg(not(target_os = "linux"))]
            let status = "unknown";

            interfaces.push(AgentInterfaceSummary {
                name: name.chars().take(128).collect(),
                kind: kind.into(),
                status: status.into(),
                received: rx,
                transmitted: tx,
                download,
                upload,
            });
        }
        interfaces.sort_by(|a, b| a.name.cmp(&b.name));
        self.previous
            .retain(|name, _| interfaces.iter().any(|i| i.name == *name));

        let ts = now();
        AgentReport {
            interval_secs: 5,
            agent_id: agent_id.into(),
            agent_version: VERSION.into(),
            timestamp: ts,
            host: HostSample {
                timestamp: ts,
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
            },
            interfaces,
            containers: None,
        }
    }
}

async fn send_report(
    client: &reqwest::Client,
    cfg: &Config,
    report: &AgentReport,
) -> Result<(), String> {
    let url = format!("{}/api/agents/ingest", cfg.server);
    let body = serde_json::to_vec(report).map_err(|e| e.to_string())?;
    if body.len() > AGENT_REPORT_MAX_BYTES {
        return Err("Agent report exceeds 256 KiB limit".into());
    }
    let resp = client
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {}", cfg.token))
        .body(body)
        .send()
        .await
        .map_err(|e| format!("Request failed: {e:?}"))?;
    if !resp.status().is_success() {
        let status = resp.status();
        return Err(format!("Server returned {status}"));
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "netpulse_agent=info".into()),
        )
        .init();

    let Some(cfg) = parse_args()? else {
        return Ok(());
    };

    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy();
    if let Some(ca_path) = &cfg.ca_cert {
        let pem = std::fs::read(ca_path)?;
        let cert = reqwest::Certificate::from_pem(&pem)?;
        builder = builder.add_root_certificate(cert);
    }
    let client = builder.build()?;

    let mut sampler = AgentSampler::new();
    // Prime initial CPU/interface baseline before the first report.
    let _ = sampler.collect(&cfg.agent_id);
    tokio::time::sleep(Duration::from_millis(500)).await;

    if cfg.once {
        let mut report = sampler.collect(&cfg.agent_id);
        report.interval_secs = cfg.interval_secs;
        if cfg.docker {
            report.containers = Some(netpulse_docker::collect_docker_status(None).await);
        }
        send_report(&client, &cfg, &report).await?;
        tracing::info!(agent = %cfg.agent_id, "Sent single agent report");
        return Ok(());
    }

    tracing::info!(
        agent = %cfg.agent_id,
        server = %cfg.server,
        interval = cfg.interval_secs,
        docker = cfg.docker,
        "VYNX NetPulse Agent started"
    );

    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);

    loop {
        let mut report = sampler.collect(&cfg.agent_id);
        report.interval_secs = cfg.interval_secs;
        tokio::select! {
            _=async {
                if cfg.docker {report.containers=Some(netpulse_docker::collect_docker_status(None).await);}
                if let Err(err)=send_report(&client,&cfg,&report).await {tracing::warn!(%err,"Failed to deliver agent report");}
            }=>{},
            _=&mut shutdown=>break,
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(cfg.interval_secs)) => {},
            _ = &mut shutdown => break,
        }
    }
    tracing::info!("VYNX NetPulse Agent stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampler_primes_and_produces_valid_agent_report() {
        let mut sampler = AgentSampler::new();
        let first = sampler.collect("test-agent");
        assert!(first.host.cpu_percent.is_none());
        std::thread::sleep(Duration::from_millis(250));
        let second = sampler.collect("test-agent");
        assert!(validate_agent_report(&second).is_ok());
    }
}
