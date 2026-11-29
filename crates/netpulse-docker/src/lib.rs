use netpulse_common::*;
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::Semaphore,
};

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONTAINERS: usize = 128;
const MAX_STATS_CONTAINERS: usize = 64;

#[derive(Clone, Debug)]
enum Endpoint {
    #[cfg(unix)]
    Unix(String),
    #[cfg(windows)]
    NamedPipe(String),
    Tcp(String),
}

impl Endpoint {
    fn display(&self) -> String {
        match self {
            #[cfg(unix)]
            Self::Unix(p) => format!("unix://{p}"),
            #[cfg(windows)]
            Self::NamedPipe(p) => p.clone(),
            Self::Tcp(addr) => format!("tcp://{addr}"),
        }
    }
}

fn resolve_endpoint(explicit: Option<&str>) -> Result<Endpoint, String> {
    let raw = explicit
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var("DOCKER_HOST")
                .ok()
                .filter(|s| !s.trim().is_empty())
        });

    let chosen = match raw {
        Some(v) => v,
        None => {
            #[cfg(unix)]
            {
                if std::path::Path::new("/var/run/docker.sock").exists() {
                    "unix:///var/run/docker.sock".into()
                } else if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
                    let rootless = format!("{runtime}/docker.sock");
                    if std::path::Path::new(&rootless).exists() {
                        format!("unix://{rootless}")
                    } else {
                        "unix:///var/run/docker.sock".into()
                    }
                } else {
                    "unix:///var/run/docker.sock".into()
                }
            }
            #[cfg(windows)]
            {
                r"\\.\pipe\docker_engine".into()
            }
        }
    };

    if !valid_docker_endpoint(&chosen) {
        return Err("Invalid or non-local Docker endpoint".into());
    }

    if let Some(path) = chosen.strip_prefix("unix://") {
        #[cfg(unix)]
        return Ok(Endpoint::Unix(path.into()));
        #[cfg(not(unix))]
        return Err(format!("Unix socket unsupported on this OS: {path}"));
    }
    if chosen.starts_with('/') {
        #[cfg(unix)]
        return Ok(Endpoint::Unix(chosen));
        #[cfg(not(unix))]
        return Err("Unix socket unsupported on this OS".into());
    }
    if chosen.starts_with("npipe://") || chosen.starts_with(r"\\.\pipe\") {
        #[cfg(windows)]
        {
            let pipe = chosen
                .strip_prefix("npipe://")
                .map(|s| s.replace('/', r"\"))
                .unwrap_or(chosen);
            return Ok(Endpoint::NamedPipe(pipe));
        }
        #[cfg(not(windows))]
        return Err("Windows named pipes unsupported on this OS".into());
    }
    if let Some(addr) = chosen
        .strip_prefix("tcp://")
        .or_else(|| chosen.strip_prefix("http://"))
    {
        return Ok(Endpoint::Tcp(addr.trim_end_matches('/').into()));
    }
    Err("Unsupported Docker endpoint".into())
}

async fn http_get_raw<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    path: &str,
) -> Result<(u16, Vec<u8>), String> {
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nUser-Agent: vynx-netpulse\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("Docker write failed: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("Docker flush failed: {e}"))?;

    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|e| format!("Docker read failed: {e}"))?;
        if n == 0 {
            break;
        }
        if buf.len() + n > MAX_RESPONSE_BYTES {
            return Err("Docker response exceeded 4 MiB limit".into());
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    let header_end = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("Malformed HTTP response from Docker")?;
    let header_text = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| "Non-UTF-8 HTTP headers from Docker")?;
    let mut lines = header_text.split("\r\n");
    let status_line = lines.next().ok_or("Missing HTTP status line")?;
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("Invalid HTTP status code from Docker")?;

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let val = val.trim();
            if name == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            } else if name == "content-length" {
                content_length = val.parse().ok();
            }
        }
    }

    let raw_body = &buf[header_end + 4..];
    let body = if is_chunked {
        decode_chunked(raw_body)?
    } else if let Some(len) = content_length {
        raw_body
            .get(..len)
            .ok_or("Truncated Docker HTTP body")?
            .to_vec()
    } else {
        raw_body.to_vec()
    };
    Ok((status_code, body))
}

fn decode_chunked(mut input: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    while let Some(pos) = input.windows(2).position(|w| w == b"\r\n") {
        let size_line = std::str::from_utf8(&input[..pos]).map_err(|_| "Invalid chunk header")?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|_| "Invalid chunk size")?;
        input = &input[pos + 2..];
        if size == 0 {
            return Ok(out);
        }
        if size > MAX_RESPONSE_BYTES || size > input.len().saturating_sub(2) {
            return Err("Truncated chunked response from Docker".into());
        }
        if out.len() + size > MAX_RESPONSE_BYTES {
            return Err("Decoded Docker response exceeded 4 MiB".into());
        }
        out.extend_from_slice(&input[..size]);
        if input.get(size..size + 2) != Some(b"\r\n") {
            return Err("Invalid Docker chunk delimiter".into());
        }
        input = &input[size + 2..];
    }
    Err("Missing terminal Docker chunk".into())
}

async fn docker_get(endpoint: &Endpoint, path: &str) -> Result<Vec<u8>, String> {
    let work = async {
        let (status, body) = match endpoint {
            #[cfg(unix)]
            Endpoint::Unix(sock) => {
                let stream = tokio::net::UnixStream::connect(sock)
                    .await
                    .map_err(|e| format!("Docker socket unavailable ({sock}): {e}"))?;
                http_get_raw(stream, path).await?
            }
            #[cfg(windows)]
            Endpoint::NamedPipe(pipe) => {
                let client = tokio::net::windows::named_pipe::ClientOptions::new()
                    .open(pipe)
                    .map_err(|e| format!("Docker pipe unavailable ({pipe}): {e}"))?;
                http_get_raw(client, path).await?
            }
            Endpoint::Tcp(addr) => {
                let stream = tokio::net::TcpStream::connect(addr)
                    .await
                    .map_err(|e| format!("Docker TCP endpoint unavailable ({addr}): {e}"))?;
                if !stream
                    .peer_addr()
                    .map_err(|e| e.to_string())?
                    .ip()
                    .is_loopback()
                {
                    return Err("Docker TCP must resolve to loopback".into());
                }
                http_get_raw(stream, path).await?
            }
        };
        if !(200..300).contains(&status) {
            let msg = String::from_utf8_lossy(&body);
            return Err(format!(
                "Docker API {path} returned HTTP {status}: {}",
                msg.chars().take(160).collect::<String>()
            ));
        }
        Ok(body)
    };
    tokio::time::timeout(REQUEST_TIMEOUT, work)
        .await
        .map_err(|_| format!("Docker request timed out for {path}"))?
}

#[derive(Deserialize)]
struct ApiVersion {
    #[serde(rename = "Version")]
    version: Option<String>,
}

#[derive(Deserialize)]
struct ApiPort {
    #[serde(rename = "IP")]
    ip: Option<String>,
    #[serde(rename = "PrivatePort")]
    private_port: u16,
    #[serde(rename = "PublicPort")]
    public_port: Option<u16>,
    #[serde(rename = "Type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct ApiContainer {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Names", default)]
    names: Vec<String>,
    #[serde(rename = "Image")]
    image: String,
    #[serde(rename = "State")]
    state: String,
    #[serde(rename = "Status")]
    status: String,
    #[serde(rename = "Created")]
    created: i64,
    #[serde(rename = "Ports", default)]
    ports: Vec<ApiPort>,
}

#[derive(Deserialize, Default)]
struct ApiCpuUsage {
    #[serde(default)]
    total_usage: Option<u64>,
    #[serde(default)]
    percpu_usage: Option<Vec<u64>>,
}

#[derive(Deserialize, Default)]
struct ApiCpuStats {
    #[serde(default)]
    cpu_usage: ApiCpuUsage,
    #[serde(default)]
    system_cpu_usage: Option<u64>,
    #[serde(default)]
    online_cpus: Option<u64>,
}

#[derive(Deserialize, Default)]
struct ApiMemoryDetails {
    #[serde(default)]
    cache: Option<u64>,
    #[serde(default)]
    total_inactive_file: Option<u64>,
    #[serde(default)]
    inactive_file: Option<u64>,
}

#[derive(Deserialize, Default)]
struct ApiMemoryStats {
    #[serde(default)]
    usage: Option<u64>,
    #[serde(default)]
    limit: Option<u64>,
    #[serde(default)]
    stats: Option<ApiMemoryDetails>,
}

#[derive(Deserialize, Default)]
struct ApiNetworkStats {
    #[serde(default)]
    rx_bytes: u64,
    #[serde(default)]
    tx_bytes: u64,
}

#[derive(Deserialize)]
struct ApiBlkioEntry {
    #[serde(default)]
    op: String,
    #[serde(default)]
    value: u64,
}

#[derive(Deserialize, Default)]
struct ApiBlkioStats {
    #[serde(default)]
    io_service_bytes_recursive: Option<Vec<ApiBlkioEntry>>,
}

#[derive(Deserialize, Default)]
struct ApiPidsStats {
    #[serde(default)]
    current: Option<u64>,
}

#[derive(Deserialize, Default)]
struct ApiStats {
    #[serde(default)]
    cpu_stats: ApiCpuStats,
    #[serde(default)]
    precpu_stats: ApiCpuStats,
    #[serde(default)]
    memory_stats: ApiMemoryStats,
    #[serde(default)]
    networks: Option<HashMap<String, ApiNetworkStats>>,
    #[serde(default)]
    blkio_stats: ApiBlkioStats,
    #[serde(default)]
    pids_stats: ApiPidsStats,
}

struct ParsedStats {
    cpu_percent: Option<f64>,
    memory_usage: Option<u64>,
    memory_limit: Option<u64>,
    memory_percent: Option<f64>,
    net_rx_bytes: Option<u64>,
    net_tx_bytes: Option<u64>,
    block_read_bytes: Option<u64>,
    block_write_bytes: Option<u64>,
    pids: Option<u64>,
}

fn parse_stats(s: ApiStats) -> ParsedStats {
    let cpu_delta = s
        .cpu_stats
        .cpu_usage
        .total_usage
        .zip(s.precpu_stats.cpu_usage.total_usage)
        .and_then(|(cur, prev)| cur.checked_sub(prev));
    let system_delta = s
        .cpu_stats
        .system_cpu_usage
        .zip(s.precpu_stats.system_cpu_usage)
        .and_then(|(cur, prev)| cur.checked_sub(prev))
        .filter(|&d| d > 0);
    let cpus = s
        .cpu_stats
        .online_cpus
        .filter(|&c| c > 0)
        .or_else(|| {
            s.cpu_stats
                .cpu_usage
                .percpu_usage
                .as_ref()
                .map(|v| v.len() as u64)
                .filter(|&c| c > 0)
        })
        .unwrap_or(1);
    let cpu_percent = cpu_delta
        .zip(system_delta)
        .map(|(c, sys)| (c as f64 / sys as f64) * cpus as f64 * 100.0)
        .filter(|v| v.is_finite() && *v >= 0.0);

    // Follow Docker CLI convention: subtract cgroup v2 inactive_file or v1 page cache.
    let cache = s
        .memory_stats
        .stats
        .as_ref()
        .and_then(|st| st.inactive_file.or(st.total_inactive_file).or(st.cache))
        .unwrap_or(0);
    let memory_usage = s.memory_stats.usage.map(|u| u.saturating_sub(cache));
    let memory_limit = s.memory_stats.limit.filter(|&l| l > 0);
    let memory_percent = memory_usage
        .zip(memory_limit)
        .filter(|(used, limit)| used <= limit)
        .map(|(u, l)| (u as f64 / l as f64) * 100.0)
        .filter(|v| v.is_finite() && *v >= 0.0);

    let (net_rx_bytes, net_tx_bytes) = match s.networks {
        Some(map) => {
            let mut rx = 0u64;
            let mut tx = 0u64;
            for v in map.values() {
                rx = rx.saturating_add(v.rx_bytes);
                tx = tx.saturating_add(v.tx_bytes);
            }
            (Some(rx), Some(tx))
        }
        None => (None, None),
    };

    let (block_read_bytes, block_write_bytes) = match s.blkio_stats.io_service_bytes_recursive {
        Some(entries) => {
            let mut read = 0u64;
            let mut write = 0u64;
            for e in entries {
                match e.op.to_ascii_lowercase().as_str() {
                    "read" => read = read.saturating_add(e.value),
                    "write" => write = write.saturating_add(e.value),
                    _ => {}
                }
            }
            (Some(read), Some(write))
        }
        None => (None, None),
    };

    ParsedStats {
        cpu_percent,
        memory_usage,
        memory_limit,
        memory_percent,
        net_rx_bytes,
        net_tx_bytes,
        block_read_bytes,
        block_write_bytes,
        pids: s.pids_stats.current,
    }
}

pub async fn collect_docker_status(explicit_endpoint: Option<&str>) -> DockerStatus {
    let endpoint = match resolve_endpoint(explicit_endpoint) {
        Ok(ep) => ep,
        Err(err) => {
            return DockerStatus {
                enabled: true,
                state: "error".into(),
                endpoint: explicit_endpoint.map(str::to_string),
                error: Some(err),
                ..Default::default()
            };
        }
    };
    let ep_display = endpoint.display();

    let version_bytes = match docker_get(&endpoint, "/version").await {
        Ok(v) => v,
        Err(err) => {
            return DockerStatus {
                enabled: true,
                state: "unavailable".into(),
                endpoint: Some(ep_display),
                error: Some(err),
                ..Default::default()
            };
        }
    };
    let engine_version = serde_json::from_slice::<ApiVersion>(&version_bytes)
        .ok()
        .and_then(|v| v.version);

    let list_bytes = match docker_get(&endpoint, "/containers/json?all=1").await {
        Ok(v) => v,
        Err(err) => {
            return DockerStatus {
                enabled: true,
                state: "error".into(),
                endpoint: Some(ep_display),
                engine_version,
                error: Some(err),
                ..Default::default()
            };
        }
    };
    let raw_containers: Vec<ApiContainer> = match serde_json::from_slice(&list_bytes) {
        Ok(v) => v,
        Err(err) => {
            return DockerStatus {
                enabled: true,
                state: "error".into(),
                endpoint: Some(ep_display),
                engine_version,
                error: Some(format!("Invalid Docker container list: {err}")),
                ..Default::default()
            };
        }
    };

    let containers_total = raw_containers.len();
    if raw_containers
        .iter()
        .any(|c| c.id.is_empty() || c.id.len() > 64 || !c.id.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return DockerStatus {
            enabled: true,
            state: "error".into(),
            endpoint: Some(ep_display),
            error: Some("Invalid Docker container identity".into()),
            ..Default::default()
        };
    }
    let containers_truncated = raw_containers.len() > MAX_CONTAINERS;
    let containers_running = raw_containers
        .iter()
        .filter(|c| c.state.eq_ignore_ascii_case("running"))
        .count();

    let bounded: Vec<ApiContainer> = raw_containers.into_iter().take(MAX_CONTAINERS).collect();
    let sem = Arc::new(Semaphore::new(6));
    let mut stats_tasks = tokio::task::JoinSet::new();
    for c in bounded
        .iter()
        .filter(|c| c.state.eq_ignore_ascii_case("running"))
        .take(MAX_STATS_CONTAINERS)
    {
        let id = c.id.clone();
        let ep = endpoint.clone();
        let sem_ref = sem.clone();
        stats_tasks.spawn(async move {
            let _permit = sem_ref.acquire().await.ok()?;
            let path = format!("/containers/{id}/stats?stream=false");
            let body = docker_get(&ep, &path).await.ok()?;
            let parsed: ApiStats = serde_json::from_slice(&body).ok()?;
            Some((id, parse_stats(parsed)))
        });
    }

    let mut stats_map: HashMap<String, ParsedStats> = HashMap::new();
    while let Some(result) = stats_tasks.join_next().await {
        if let Ok(Some((id, st))) = result {
            stats_map.insert(id, st);
        }
    }

    let containers = bounded
        .into_iter()
        .map(|c| {
            let short_id: String = c.id.chars().take(12).collect();
            let name = c
                .names
                .first()
                .map(|n| {
                    n.trim_start_matches('/')
                        .chars()
                        .take(256)
                        .collect::<String>()
                })
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| short_id.clone());
            let mut ports: Vec<String> = c
                .ports
                .into_iter()
                .take(16)
                .map(|p| {
                    let kind = p.kind.unwrap_or_else(|| "tcp".into());
                    match p.public_port {
                        Some(pub_port) => {
                            let ip = p.ip.unwrap_or_else(|| "0.0.0.0".into());
                            format!("{ip}:{pub_port}->{}/{kind}", p.private_port)
                        }
                        None => format!("{}/{kind}", p.private_port),
                    }
                })
                .collect();
            ports.sort();
            ports.dedup();
            let st = stats_map.remove(&c.id);
            DockerContainer {
                id: c.id,
                name,
                image: c.image.chars().take(256).collect(),
                state: c.state,
                status: c.status.chars().take(128).collect(),
                created: c.created,
                ports,
                cpu_percent: st.as_ref().and_then(|s| s.cpu_percent),
                memory_usage: st.as_ref().and_then(|s| s.memory_usage),
                memory_limit: st.as_ref().and_then(|s| s.memory_limit),
                memory_percent: st.as_ref().and_then(|s| s.memory_percent),
                net_rx_bytes: st.as_ref().and_then(|s| s.net_rx_bytes),
                net_tx_bytes: st.as_ref().and_then(|s| s.net_tx_bytes),
                block_read_bytes: st.as_ref().and_then(|s| s.block_read_bytes),
                block_write_bytes: st.as_ref().and_then(|s| s.block_write_bytes),
                pids: st.as_ref().and_then(|s| s.pids),
            }
        })
        .collect();

    DockerStatus {
        enabled: true,
        state: "connected".into(),
        endpoint: Some(ep_display),
        engine_version,
        containers_running,
        containers_total,
        containers,
        containers_truncated,
        last_updated: Some(now()),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_incomplete_chunking_and_does_not_fabricate_missing_cpu_counters() {
        for body in [
            b"ffffffffffffffff\r\n".as_slice(),
            b"4\r\nabc",
            b"1\r\naXX0\r\n\r\n",
            b"1\r\na\r\n",
        ] {
            assert!(decode_chunked(body).is_err());
        }
        let stats:ApiStats=serde_json::from_str(r#"{"cpu_stats":{"system_cpu_usage":200,"online_cpus":2},"precpu_stats":{"system_cpu_usage":100}}"#).unwrap();
        assert_eq!(parse_stats(stats).cpu_percent, None);
    }
    use tokio::io::{AsyncBufReadExt, BufReader};

    fn chunked(body: &str) -> Vec<u8> {
        format!("{:x}\r\n{body}\r\n0\r\n\r\n", body.len()).into_bytes()
    }

    async fn serve_mock_docker<S: AsyncRead + AsyncWrite + Unpin>(stream: S) {
        let mut reader = BufReader::new(stream);
        let mut req_line = String::new();
        if reader.read_line(&mut req_line).await.is_err() {
            return;
        }
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).await.unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
        }
        let path = req_line.split_whitespace().nth(1).unwrap_or("/");
        let (body, use_chunked) = match path {
            "/version" => (r#"{"Version":"27.3.1"}"#.to_string(), false),
            "/containers/json?all=1" => (
                r#"[{"Id":"abcdef1234567890","Names":["/web-api"],"Image":"nginx:alpine","State":"running","Status":"Up 5 minutes","Created":1700000000,"Ports":[{"IP":"127.0.0.1","PrivatePort":80,"PublicPort":8080,"Type":"tcp"}]},{"Id":"fedcba6543210000","Names":["/db-init"],"Image":"postgres:16","State":"exited","Status":"Exited (0)","Created":1699999000,"Ports":[]}]"#.to_string(),
                true,
            ),
            "/containers/abcdef1234567890/stats?stream=false" => (
                r#"{"cpu_stats":{"cpu_usage":{"total_usage":200000000},"system_cpu_usage":1000000000,"online_cpus":2},"precpu_stats":{"cpu_usage":{"total_usage":100000000},"system_cpu_usage":500000000},"memory_stats":{"usage":104857600,"limit":524288000,"stats":{"inactive_file":4857600}},"networks":{"eth0":{"rx_bytes":1000,"tx_bytes":500}},"blkio_stats":{"io_service_bytes_recursive":[{"op":"read","value":4096},{"op":"write","value":2048}]},"pids_stats":{"current":12}}"#.to_string(),
                false,
            ),
            _ => (r#"{"message":"not found"}"#.to_string(), false),
        };
        let mut stream = reader.into_inner();
        let headers = if use_chunked {
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_string()
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
        };
        let _ = stream.write_all(headers.as_bytes()).await;
        if use_chunked {
            let _ = stream.write_all(&chunked(&body)).await;
        } else {
            let _ = stream.write_all(body.as_bytes()).await;
        }
    }

    #[tokio::test]
    async fn collects_real_container_metrics_over_tcp_and_reports_unavailable_socket() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..4 {
                if let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serve_mock_docker(stream));
                }
            }
        });

        let status = collect_docker_status(Some(&format!("tcp://{addr}"))).await;
        assert_eq!(status.state, "connected");
        assert_eq!(status.engine_version.as_deref(), Some("27.3.1"));
        assert_eq!(status.containers_total, 2);
        assert_eq!(status.containers_running, 1);

        let web = &status.containers[0];
        assert_eq!(web.name, "web-api");
        assert_eq!(web.ports, vec!["127.0.0.1:8080->80/tcp"]);
        assert!((web.cpu_percent.unwrap() - 40.0).abs() < 0.01);
        assert_eq!(web.memory_usage, Some(100_000_000));
        assert_eq!(web.memory_limit, Some(524_288_000));
        assert_eq!(web.net_rx_bytes, Some(1000));
        assert_eq!(web.net_tx_bytes, Some(500));
        assert_eq!(web.block_read_bytes, Some(4096));
        assert_eq!(web.block_write_bytes, Some(2048));
        assert_eq!(web.pids, Some(12));

        let stopped = &status.containers[1];
        assert_eq!(stopped.state, "exited");
        assert!(stopped.cpu_percent.is_none());

        server.abort();

        // Use an unavailable native endpoint, rather than a Unix endpoint on every OS.
        #[cfg(unix)]
        let endpoint = "unix:///tmp/nonexistent-netpulse-docker.sock";
        #[cfg(windows)]
        let endpoint = r"\\.\pipe\netpulse-nonexistent-test-pipe";
        let missing = collect_docker_status(Some(endpoint)).await;
        assert_eq!(missing.state, "unavailable");
        assert!(missing.error.is_some());
    }
    #[tokio::test]
    async fn unsupported_platform_endpoints_report_configuration_error() {
        #[cfg(windows)]
        let endpoint = "unix:///tmp/netpulse.sock";
        #[cfg(unix)]
        let endpoint = r"\\.\pipe\docker_engine";
        let result = collect_docker_status(Some(endpoint)).await;
        assert_eq!(result.state, "error");
        assert!(result.error.is_some());
    }
}
