use crate::Engine;
use axum::{
    body::Bytes,
    extract::{ConnectInfo, DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::post,
    Json, Router,
};
use netpulse_common::*;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Arc,
};
use subtle::ConstantTimeEq;
use tokio::sync::{watch, Mutex};

#[derive(Clone, Default)]
struct AgentRuntime {
    interval_secs: u64,
    last_seen: Option<i64>,
    agent_timestamp: Option<i64>,
    agent_version: Option<String>,
    peer_ip: Option<String>,
    reports_received: u64,
    host: Option<HostSample>,
    interfaces: Vec<AgentInterfaceSummary>,
    containers: Option<DockerStatus>,
    error: Option<String>,
}

pub(crate) struct Agents {
    config: AgentReceiverConfig,
    runtime: HashMap<String, AgentRuntime>,
    receiver_state: String,
    receiver_bind: Option<String>,
    receiver_error: Option<String>,
    rejected_reports: u64,
    listener_stop: Option<watch::Sender<bool>>,
    listener_task: Option<tokio::task::JoinHandle<()>>,
}

#[derive(Debug)]
pub enum AgentIngestError {
    Unauthorized(String),
    Forbidden(String),
    BadRequest(String),
    Storage(String),
}

impl AgentIngestError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
    pub fn message(&self) -> &str {
        match self {
            Self::Unauthorized(m) | Self::Forbidden(m) | Self::BadRequest(m) | Self::Storage(m) => {
                m
            }
        }
    }
}

pub fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    let raw = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?;
    let trimmed = token.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    hex::encode(digest)
}

fn verify_token(stored_hash_hex: &str, presented: &str) -> bool {
    let Ok(expected) = hex::decode(stored_hash_hex) else {
        return false;
    };
    if expected.len() != 32 {
        return false;
    }
    let actual = Sha256::digest(presented.as_bytes());
    bool::from(actual.as_slice().ct_eq(expected.as_slice()))
}

fn generate_token() -> Result<(String, String, String), String> {
    let mut bytes = [0u8; 24];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("Random generator failed: {e}"))?;
    let raw_hex = hex::encode(bytes);
    let token = format!("npag_{raw_hex}");
    let prefix = format!("npag_{}", &raw_hex[..8]);
    let hash = hash_token(&token);
    Ok((token, prefix, hash))
}

impl Agents {
    pub(crate) fn new(config: AgentReceiverConfig) -> Self {
        Self {
            config,
            runtime: HashMap::new(),
            receiver_state: "disabled".into(),
            receiver_bind: None,
            receiver_error: None,
            rejected_reports: 0,
            listener_stop: None,
            listener_task: None,
        }
    }
}

async fn ingest_http(
    State(engine): State<Arc<Engine>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let token = extract_bearer(&headers).ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Missing bearer token"})),
        )
    })?;
    let report: AgentReport = serde_json::from_slice(&body).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": format!("Invalid agent payload: {e}")})),
        )
    })?;
    engine
        .ingest_agent_report(token, Some(addr.ip()), report)
        .await
        .map_err(|e| {
            (
                e.status_code(),
                Json(serde_json::json!({"error": e.message()})),
            )
        })?;
    Ok(Json(serde_json::json!({"accepted": true})))
}

async fn stop_listener(agents: &Mutex<Agents>) {
    let (tx, task) = {
        let mut guard = agents.lock().await;
        (guard.listener_stop.take(), guard.listener_task.take())
    };
    if let Some(tx) = tx {
        let _ = tx.send(true);
    }
    if let Some(mut task) = task {
        if tokio::time::timeout(std::time::Duration::from_secs(3), &mut task)
            .await
            .is_err()
        {
            task.abort();
            let _ = task.await;
        }
    }
}

async fn apply_listener(engine: &Arc<Engine>, config: &AgentReceiverConfig) {
    stop_listener(&engine.agents).await;
    if !config.enabled {
        let mut guard = engine.agents.lock().await;
        guard.receiver_state = "disabled".into();
        guard.receiver_bind = None;
        guard.receiver_error = None;
        return;
    }
    if !config.bind.ip().is_loopback() {
        let mut guard = engine.agents.lock().await;
        guard.receiver_state = "error".into();
        guard.receiver_error=Some("Dedicated HTTP ingest is loopback-only; use the server HTTPS endpoint for remote agents".into());
        return;
    }

    let listener = match tokio::net::TcpListener::bind(config.bind).await {
        Ok(l) => l,
        Err(e) => {
            let mut guard = engine.agents.lock().await;
            guard.receiver_state = "error".into();
            guard.receiver_bind = Some(config.bind.to_string());
            guard.receiver_error = Some(format!("Bind failed: {e}"));
            return;
        }
    };

    let bound_addr = listener.local_addr().unwrap_or(config.bind);
    let (stop_tx, mut stop_rx) = watch::channel(false);
    let app = Router::new()
        .route("/api/agents/ingest", post(ingest_http))
        .layer(DefaultBodyLimit::max(AGENT_REPORT_MAX_BYTES))
        .with_state(engine.clone());

    let engine_ref = engine.clone();
    let task = tokio::spawn(async move {
        let server = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = stop_rx.changed().await;
        });
        if let Err(e) = server.await {
            let mut guard = engine_ref.agents.lock().await;
            guard.receiver_state = "error".into();
            guard.receiver_error = Some(e.to_string());
        }
    });

    let mut guard = engine.agents.lock().await;
    guard.receiver_state = "listening".into();
    guard.receiver_bind = Some(bound_addr.to_string());
    guard.receiver_error = None;
    guard.listener_stop = Some(stop_tx);
    guard.listener_task = Some(task);
}

impl Engine {
    pub(crate) async fn start_agents(self: &Arc<Self>) {
        let _listener = self.agent_listener_lock.lock().await;
        let config = self.agents.lock().await.config.clone();
        apply_listener(self, &config).await;
    }

    pub(crate) async fn stop_agents(&self) {
        let _listener = self.agent_listener_lock.lock().await;
        stop_listener(&self.agents).await;
    }

    pub async fn agent_config(&self) -> AgentReceiverPublicConfig {
        let guard = self.agents.lock().await;
        AgentReceiverPublicConfig::from(&guard.config)
    }

    pub async fn agent_status(&self) -> AgentStatus {
        let guard = self.agents.lock().await;
        let current_time = now();
        let agents = guard
            .config
            .agents
            .iter()
            .map(|cfg| {
                let rt = guard.runtime.get(&cfg.id).cloned().unwrap_or_default();
                let state = if !cfg.enabled {
                    "disabled".into()
                } else if let Some(seen) = rt.last_seen {
                    if current_time.saturating_sub(seen)
                        <= (rt.interval_secs.max(5) * 3 + 10) as i64
                    {
                        "online".into()
                    } else {
                        "stale".into()
                    }
                } else {
                    "waiting".into()
                };
                AgentNodeStatus {
                    agent: AgentPublicConfig::from(cfg),
                    state,
                    last_seen: rt.last_seen,
                    agent_timestamp: rt.agent_timestamp,
                    agent_version: rt.agent_version,
                    peer_ip: rt.peer_ip,
                    reports_received: rt.reports_received,
                    host: rt.host,
                    interfaces: rt.interfaces,
                    containers: rt.containers,
                    error: rt.error,
                }
            })
            .collect();
        AgentStatus {
            receiver_state: guard.receiver_state.clone(),
            receiver_bind: guard.receiver_bind.clone(),
            receiver_error: guard.receiver_error.clone(),
            rejected_reports: guard.rejected_reports,
            agents,
        }
    }

    pub async fn save_agent_config(
        self: &Arc<Self>,
        update: AgentConfigUpdate,
    ) -> Result<AgentReceiverPublicConfig, String> {
        validate_agent_config_update(&update)?;
        if update.enabled && !update.bind.ip().is_loopback() {
            return Err(
                "Dedicated HTTP ingest is loopback-only; use server HTTPS for remote agents".into(),
            );
        }
        let _listener = self.agent_listener_lock.lock().await;
        let _write = self.write_lock.lock().await;

        let (next_config, listener_changed) = {
            let guard = self.agents.lock().await;
            let mut merged = Vec::with_capacity(update.agents.len());
            for item in &update.agents {
                let existing = guard.config.agents.iter().find(|a| a.id == item.id);
                merged.push(AgentConfig {
                    id: item.id.clone(),
                    name: item.name.trim().into(),
                    allowed_ip: item.allowed_ip,
                    enabled: item.enabled,
                    token_hash: existing.and_then(|e| e.token_hash.clone()),
                    token_prefix: existing.and_then(|e| e.token_prefix.clone()),
                });
            }
            let next = AgentReceiverConfig {
                enabled: update.enabled,
                bind: update.bind,
                agents: merged,
            };
            let listener_changed =
                next.enabled != guard.config.enabled || next.bind != guard.config.bind;
            (next, listener_changed)
        };

        self.storage
            .save_agent_config(&next_config)
            .await
            .map_err(|e| e.to_string())?;

        {
            let mut guard = self.agents.lock().await;
            guard
                .runtime
                .retain(|id, _| next_config.agents.iter().any(|a| &a.id == id));
            guard.config = next_config.clone();
        }

        if listener_changed {
            drop(_write);
            apply_listener(self, &next_config).await;
        }

        Ok(AgentReceiverPublicConfig::from(&next_config))
    }

    pub async fn issue_agent_token(&self, agent_id: &str) -> Result<AgentTokenIssued, String> {
        let _write = self.write_lock.lock().await;
        let (token, prefix, hash) = generate_token()?;
        let mut next_config = self.agents.lock().await.config.clone();
        let agent = next_config
            .agents
            .iter_mut()
            .find(|a| a.id == agent_id)
            .ok_or_else(|| "Agent not found; save configuration first".to_string())?;
        agent.token_hash = Some(hash);
        agent.token_prefix = Some(prefix.clone());

        self.storage
            .save_agent_config(&next_config)
            .await
            .map_err(|e| e.to_string())?;
        self.agents.lock().await.config = next_config;
        Ok(AgentTokenIssued {
            agent_id: agent_id.into(),
            token,
            token_prefix: prefix,
        })
    }

    pub async fn revoke_agent_token(&self, agent_id: &str) -> Result<(), String> {
        let _write = self.write_lock.lock().await;
        let mut next_config = self.agents.lock().await.config.clone();
        let agent = next_config
            .agents
            .iter_mut()
            .find(|a| a.id == agent_id)
            .ok_or_else(|| "Agent not found".to_string())?;
        agent.token_hash = None;
        agent.token_prefix = None;
        self.storage
            .save_agent_config(&next_config)
            .await
            .map_err(|e| e.to_string())?;
        self.agents.lock().await.config = next_config;
        Ok(())
    }

    pub async fn ingest_agent_report(
        &self,
        token: &str,
        peer_ip: Option<IpAddr>,
        mut report: AgentReport,
    ) -> Result<(), AgentIngestError> {
        // Serialize authentication, persistence and publication with token/config changes and clearing.
        let _write = self.write_lock.lock().await;
        if let Err(e) = validate_agent_report(&report) {
            self.agents.lock().await.rejected_reports += 1;
            return Err(AgentIngestError::BadRequest(e));
        }

        let auth_check = {
            let mut guard = self.agents.lock().await;
            let cfg = guard
                .config
                .agents
                .iter()
                .find(|a| a.id == report.agent_id)
                .cloned();
            match cfg {
                None => {
                    guard.rejected_reports += 1;
                    Err(AgentIngestError::Unauthorized("Unknown agent".into()))
                }
                Some(agent) => {
                    let Some(hash) = agent.token_hash.as_deref() else {
                        guard.rejected_reports += 1;
                        return Err(AgentIngestError::Unauthorized(
                            "Agent token is not configured".into(),
                        ));
                    };
                    if !verify_token(hash, token) {
                        guard.rejected_reports += 1;
                        return Err(AgentIngestError::Unauthorized("Invalid agent token".into()));
                    }
                    if !agent.enabled {
                        guard.rejected_reports += 1;
                        return Err(AgentIngestError::Forbidden("Agent is disabled".into()));
                    }
                    if let Some(allowed) = agent.allowed_ip {
                        if !peer_ip
                            .is_some_and(|peer| allowed.to_canonical() == peer.to_canonical())
                        {
                            guard.rejected_reports += 1;
                            return Err(AgentIngestError::Forbidden(
                                "Sender IP is not allowlisted for this agent".into(),
                            ));
                        }
                    }
                    Ok(())
                }
            }
        };
        auth_check?;

        let received_at = now();
        report.host.timestamp = received_at;

        let persist_err = {
            self.storage
                .agent_sample(&report.agent_id, &report.host)
                .await
                .err()
                .map(|e| format!("Agent history: {e}"))
        };
        if let Some(err) = &persist_err {
            tracing::warn!(%err, agent = %report.agent_id, "agent history write failed");
            return Err(AgentIngestError::Storage(
                "Agent history could not be stored; retry later".into(),
            ));
        }

        let mut guard = self.agents.lock().await;
        let rt = guard.runtime.entry(report.agent_id.clone()).or_default();
        rt.interval_secs = report.interval_secs;
        rt.last_seen = Some(received_at);
        rt.agent_timestamp = Some(report.timestamp);
        rt.agent_version = Some(report.agent_version);
        rt.peer_ip = peer_ip.map(|ip| ip.to_canonical().to_string());
        rt.reports_received = rt.reports_received.saturating_add(1);
        rt.host = Some(report.host);
        rt.interfaces = report.interfaces;
        rt.containers = report.containers;
        rt.error = persist_err;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sample_report(id: &str) -> AgentReport {
        AgentReport {
            interval_secs: 5,
            agent_id: id.into(),
            agent_version: "0.3.0-dev.3".into(),
            timestamp: now(),
            host: HostSample {
                timestamp: now(),
                hostname: Some("remote-node".into()),
                os: Some("Linux 6.x".into()),
                uptime_secs: Some(3600),
                logical_cpus: 4,
                cpu_percent: Some(33.5),
                memory_total: Some(8000),
                memory_available: Some(2000),
                swap_total: Some(1000),
                swap_used: Some(250),
                disks: vec![],
                disks_truncated: false,
            },
            interfaces: vec![AgentInterfaceSummary {
                name: "eth0".into(),
                kind: "ethernet".into(),
                status: "online".into(),
                received: 1024,
                transmitted: 512,
                download: Some(100.0),
                upload: Some(50.0),
            }],
            containers: None,
        }
    }

    #[tokio::test]
    async fn token_authentication_ip_allowlist_and_history_work_end_to_end() {
        let engine = Engine::open(Path::new(":memory:")).await.unwrap();
        let update = AgentConfigUpdate {
            enabled: false,
            bind: "127.0.0.1:8751".parse().unwrap(),
            agents: vec![AgentRuleInput {
                id: "node-a".into(),
                name: "Node A".into(),
                allowed_ip: Some("127.0.0.1".parse().unwrap()),
                enabled: true,
            }],
        };
        let public = engine.save_agent_config(update.clone()).await.unwrap();
        assert!(!public.agents[0].has_token);

        let issued = engine.issue_agent_token("node-a").await.unwrap();
        assert!(issued.token.starts_with("npag_"));

        // Saving unrelated fields preserves existing token hash.
        let public_after = engine.save_agent_config(update).await.unwrap();
        assert!(public_after.agents[0].has_token);

        // Wrong token rejected.
        let bad = engine
            .ingest_agent_report(
                "npag_wrong",
                Some("127.0.0.1".parse().unwrap()),
                sample_report("node-a"),
            )
            .await;
        assert!(matches!(bad, Err(AgentIngestError::Unauthorized(_))));

        // Wrong IP rejected even with valid token.
        let wrong_ip = engine
            .ingest_agent_report(
                &issued.token,
                Some("192.0.2.55".parse().unwrap()),
                sample_report("node-a"),
            )
            .await;
        assert!(matches!(wrong_ip, Err(AgentIngestError::Forbidden(_))));
        assert!(matches!(
            engine
                .ingest_agent_report(&issued.token, None, sample_report("node-a"))
                .await,
            Err(AgentIngestError::Forbidden(_))
        ));

        // Valid token + IP accepted.
        engine
            .ingest_agent_report(
                &issued.token,
                Some("127.0.0.1".parse().unwrap()),
                sample_report("node-a"),
            )
            .await
            .unwrap();

        let status = engine.agent_status().await;
        assert_eq!(status.rejected_reports, 3);
        assert_eq!(status.agents[0].state, "online");
        assert_eq!(status.agents[0].reports_received, 1);

        let history = engine
            .storage
            .agent_history(&AgentHistoryQuery {
                agent_id: "node-a".into(),
                seconds: 3600,
            })
            .await
            .unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].cpu_percent, Some(33.5));

        // Revoking token stops further reports.
        engine.revoke_agent_token("node-a").await.unwrap();
        let revoked = engine
            .ingest_agent_report(
                &issued.token,
                Some("127.0.0.1".parse().unwrap()),
                sample_report("node-a"),
            )
            .await;
        assert!(matches!(revoked, Err(AgentIngestError::Unauthorized(_))));
    }
}
