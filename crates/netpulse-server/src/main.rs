use axum::{
    body::Bytes,
    extract::{
        ws::Message, ConnectInfo, DefaultBodyLimit, Query, Request, State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use netpulse_common::*;
use netpulse_core::Engine;
use serde::Deserialize;
use std::{net::SocketAddr, path::PathBuf, sync::Arc};
use tower_http::{
    limit::RequestBodyLimitLayer,
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};
type ApiResult<T> = Result<Json<T>, (StatusCode, Json<serde_json::Value>)>;
fn error(e: impl ToString) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({"error":e.to_string()})),
    )
}
async fn snapshot(State(e): State<Arc<Engine>>) -> Json<Snapshot> {
    Json(e.snapshot.read().await.clone())
}
async fn settings(State(e): State<Arc<Engine>>) -> Json<Settings> {
    Json(e.settings.read().await.clone())
}
async fn host_status(State(e): State<Arc<Engine>>) -> Json<HostStatus> {
    Json(e.host.read().await.clone())
}
async fn docker_status(State(e): State<Arc<Engine>>) -> Json<DockerStatus> {
    Json(e.docker_status().await)
}
async fn docker_config(State(e): State<Arc<Engine>>) -> Json<DockerConfig> {
    Json(e.docker_config().await)
}
async fn save_docker_config(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<DockerConfig>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<DockerConfig> {
    let Json(cfg) = payload.map_err(|err| error(err.body_text()))?;
    Ok(Json(e.save_docker_config(cfg).await.map_err(error)?))
}
async fn container_history(
    State(e): State<Arc<Engine>>,
    query: Result<Query<ContainerHistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Vec<ContainerHistoryPoint>> {
    let Query(q) = query.map_err(|err| error(err.body_text()))?;
    q.validate().map_err(error)?;
    Ok(Json(e.storage.container_history(&q).await.map_err(error)?))
}
async fn agent_status(State(e): State<Arc<Engine>>) -> Json<AgentStatus> {
    Json(e.agent_status().await)
}
async fn agent_config(State(e): State<Arc<Engine>>) -> Json<AgentReceiverPublicConfig> {
    Json(e.agent_config().await)
}
async fn save_agent_config(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<AgentConfigUpdate>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<AgentReceiverPublicConfig> {
    let Json(update) = payload.map_err(|e| error(e.body_text()))?;
    Ok(Json(e.save_agent_config(update).await.map_err(error)?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentIdBody {
    agent_id: String,
}
async fn issue_agent_token(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<AgentIdBody>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<AgentTokenIssued> {
    let Json(body) = payload.map_err(|e| error(e.body_text()))?;
    Ok(Json(
        e.issue_agent_token(&body.agent_id).await.map_err(error)?,
    ))
}
async fn revoke_agent_token(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<AgentIdBody>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<bool> {
    let Json(body) = payload.map_err(|e| error(e.body_text()))?;
    e.revoke_agent_token(&body.agent_id).await.map_err(error)?;
    Ok(Json(true))
}
async fn agent_history(
    State(e): State<Arc<Engine>>,
    query: Result<Query<AgentHistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Vec<HostHistoryPoint>> {
    let Query(q) = query.map_err(|e| error(e.body_text()))?;
    q.validate().map_err(error)?;
    Ok(Json(e.storage.agent_history(&q).await.map_err(error)?))
}
async fn agent_ingest(
    State(e): State<Arc<Engine>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let token = netpulse_core::agents::extract_bearer(&headers).ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Missing bearer token"})),
        )
    })?;
    let report: AgentReport = serde_json::from_slice(&body).map_err(|err| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": format!("Invalid agent payload: {err}")})),
        )
    })?;
    e.ingest_agent_report(token, Some(addr.ip()), report)
        .await
        .map_err(|err| {
            (
                err.status_code(),
                Json(serde_json::json!({"error": err.message()})),
            )
        })?;
    Ok(Json(serde_json::json!({"accepted": true})))
}
async fn alert_status(State(e): State<Arc<Engine>>) -> Json<AlertStatus> {
    Json(e.alert_status().await)
}
async fn save_alert_rules(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<Vec<AlertRule>>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<bool> {
    let Json(rules) = payload.map_err(|e| error(e.body_text()))?;
    e.save_alert_rules(rules).await.map_err(error)?;
    Ok(Json(true))
}
async fn alert_history(
    State(e): State<Arc<Engine>>,
    query: Result<Query<AlertHistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Vec<AlertEvent>> {
    let Query(q) = query.map_err(|e| error(e.body_text()))?;
    q.validate().map_err(error)?;
    Ok(Json(e.storage.alert_history(&q).await.map_err(error)?))
}
async fn host_history(
    State(e): State<Arc<Engine>>,
    query: Result<Query<HostHistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Vec<HostHistoryPoint>> {
    let Query(q) = query.map_err(|e| error(e.body_text()))?;
    q.validate().map_err(error)?;
    Ok(Json(
        e.storage.host_history(q.seconds).await.map_err(error)?,
    ))
}
async fn save_settings(
    State(e): State<Arc<Engine>>,
    Json(s): Json<Settings>,
) -> ApiResult<Settings> {
    e.save_settings(s.clone()).await.map_err(error)?;
    Ok(Json(s))
}
#[derive(Deserialize)]
struct HistoryQuery {
    interface: String,
    #[serde(default = "default_seconds")]
    seconds: i64,
}
fn default_seconds() -> i64 {
    3600
}
async fn history(
    State(e): State<Arc<Engine>>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Vec<Sample>> {
    if q.interface.len() > 256 || !(60..=7_776_000).contains(&q.seconds) {
        return Err(error("Invalid history range"));
    }
    Ok(Json(
        e.storage
            .history(&q.interface, q.seconds)
            .await
            .map_err(error)?,
    ))
}
async fn diagnostic_history(
    State(e): State<Arc<Engine>>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Vec<Diagnostic>> {
    if !(60..=7_776_000).contains(&q.seconds) {
        return Err(error("Invalid history range"));
    }
    Ok(Json(
        e.storage
            .diagnostic_history(q.seconds)
            .await
            .map_err(error)?,
    ))
}
async fn refresh(State(e): State<Arc<Engine>>) -> ApiResult<Vec<Device>> {
    Ok(Json(e.refresh_devices().await.map_err(error)?))
}
#[derive(Deserialize)]
struct Rename {
    ip: String,
    interface: String,
    name: String,
}
async fn rename(State(e): State<Arc<Engine>>, Json(r): Json<Rename>) -> ApiResult<bool> {
    e.rename_device(&r.ip, &r.interface, &r.name)
        .await
        .map_err(error)?;
    Ok(Json(true))
}
#[derive(Deserialize)]
struct Target {
    target: String,
}
async fn diagnose(State(e): State<Arc<Engine>>, Json(t): Json<Target>) -> ApiResult<Diagnostic> {
    Ok(Json(e.diagnose(&t.target).await.map_err(error)?))
}
async fn clear(State(e): State<Arc<Engine>>) -> ApiResult<bool> {
    e.clear_history().await.map_err(error)?;
    Ok(Json(true))
}
async fn telemetry_config(State(e): State<Arc<Engine>>) -> Json<TelemetryConfig> {
    Json(e.telemetry.config().await)
}
async fn save_telemetry_config(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<TelemetryConfig>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<bool> {
    let Json(config) = payload.map_err(|e| error(e.body_text()))?;
    e.telemetry.save_config(config).await.map_err(error)?;
    Ok(Json(true))
}
async fn telemetry_status(State(e): State<Arc<Engine>>) -> Json<TelemetryStatus> {
    Json(e.telemetry.status.read().await.clone())
}
async fn flow_analytics(
    State(e): State<Arc<Engine>>,
    query: Result<Query<FlowQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<FlowAnalytics> {
    let Query(q) = query.map_err(|e| error(e.body_text()))?;
    q.validate().map_err(error)?;
    Ok(Json(e.storage.flow_analytics(&q).await.map_err(error)?))
}
async fn router_history(
    State(e): State<Arc<Engine>>,
    query: Result<Query<RouterHistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult<Vec<RouterSample>> {
    let Query(q) = query.map_err(|e| error(e.body_text()))?;
    q.validate().map_err(error)?;
    Ok(Json(e.storage.router_history(&q).await.map_err(error)?))
}
async fn snmp_credentials(
    State(e): State<Arc<Engine>>,
    payload: Result<
        Json<netpulse_core::telemetry::snmp::CredentialInput>,
        axum::extract::rejection::JsonRejection,
    >,
) -> ApiResult<bool> {
    let Json(input) = payload.map_err(|_| error("Invalid SNMP credential fields"))?;
    e.telemetry.set_credentials(input).await.map_err(error)?;
    Ok(Json(true))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileId {
    profile_id: String,
}
async fn forget_snmp(State(e): State<Arc<Engine>>, Json(p): Json<ProfileId>) -> ApiResult<bool> {
    e.telemetry
        .forget_credentials(&p.profile_id)
        .await
        .map_err(error)?;
    Ok(Json(true))
}
async fn discover_snmp(
    State(e): State<Arc<Engine>>,
    Json(p): Json<ProfileId>,
) -> ApiResult<Vec<DiscoveredInterface>> {
    Ok(Json(
        e.telemetry.discover(&p.profile_id).await.map_err(error)?,
    ))
}
async fn stream(State(e): State<Arc<Engine>>, ws: WebSocketUpgrade) -> Response {
    let mut rx = e.updates.subscribe();
    ws.max_message_size(1024).on_upgrade(move |mut socket|async move{
        let mut previous=None;
        loop {tokio::select! {
            update=rx.recv()=>match update {
                Ok(s)=>{if socket.send(Message::Text(netpulse_core::stream_payload(&s,previous.as_ref()).to_string().into())).await.is_err(){break;}previous=Some(s);},
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>continue,
                Err(_)=>break,
            },
            message=socket.recv()=>match message {Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break,_=>{}}
        }}
    })
}
async fn local_only(req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let local = host
        .parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.ip().is_loopback())
        || host == "localhost"
        || host
            .strip_prefix("localhost:")
            .is_some_and(|p| p.parse::<u16>().is_ok());
    if !local {
        return (StatusCode::FORBIDDEN, "Only loopback hosts are allowed").into_response();
    }
    if let Some(origin) = req.headers().get(header::ORIGIN) {
        let expected = format!("http://{host}");
        if origin.to_str().ok() != Some(expected.as_str()) {
            return (StatusCode::FORBIDDEN, "Origin rejected").into_response();
        }
    }
    if !matches!(
        *req.method(),
        axum::http::Method::GET | axum::http::Method::HEAD
    ) && req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next())
        != Some(Some("application/json"))
    {
        return (
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "application/json required",
        )
            .into_response();
    }
    next.run(req).await
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "netpulse=info".into()),
        )
        .init();
    let addr: std::net::SocketAddr = std::env::var("NETPULSE_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8750".into())
        .parse()?;
    if !addr.ip().is_loopback() {
        return Err("Remote HTTP binding is disabled; authentication and TLS are required before enabling remote access".into());
    }
    let db =
        PathBuf::from(std::env::var("NETPULSE_DB").unwrap_or_else(|_| "data/netpulse.db".into()));
    let engine = Engine::open(&db).await?;
    let task = engine.start();
    let dist =
        PathBuf::from(std::env::var("NETPULSE_WEB_DIR").unwrap_or_else(|_| "apps/web/dist".into()));
    let api = Router::new()
        .route("/snapshot", get(snapshot))
        .route("/agents", get(agent_status))
        .route("/agents/config", get(agent_config).put(save_agent_config))
        .route("/agents/token", post(issue_agent_token))
        .route("/agents/revoke", post(revoke_agent_token))
        .route("/agents/history", get(agent_history))
        .route(
            "/agents/ingest",
            post(agent_ingest).layer(DefaultBodyLimit::max(65536)),
        )
        .route("/infrastructure/host", get(host_status))
        .route("/docker", get(docker_status))
        .route("/docker/config", get(docker_config).put(save_docker_config))
        .route("/docker/history", get(container_history))
        .route("/alerts", get(alert_status))
        .route("/alerts/rules", put(save_alert_rules))
        .route("/alerts/history", get(alert_history))
        .route("/infrastructure/history", get(host_history))
        .route("/settings", get(settings).put(save_settings))
        .route("/history", get(history).delete(clear))
        .route("/devices/refresh", post(refresh))
        .route("/devices/name", put(rename))
        .route("/diagnostics", post(diagnose).get(diagnostic_history))
        .route("/stream", get(stream))
        .route(
            "/telemetry/config",
            get(telemetry_config).put(save_telemetry_config),
        )
        .route("/telemetry/status", get(telemetry_status))
        .route("/telemetry/flows", get(flow_analytics))
        .route("/telemetry/router-history", get(router_history))
        .route("/telemetry/snmp/credentials", put(snmp_credentials))
        .route("/telemetry/snmp/forget", post(forget_snmp))
        .route("/telemetry/snmp/interfaces", post(discover_snmp))
        .fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"API endpoint not found"})),
            )
        });
    let app=Router::new().nest("/api",api).route("/health",get(||async{Json(serde_json::json!({"status":"ok","version":VERSION}))})).fallback_service(ServeDir::new(&dist).not_found_service(ServeFile::new(dist.join("index.html")))).with_state(engine.clone())
        .layer(RequestBodyLimitLayer::new(65536))
        .layer(middleware::from_fn(local_only))
        .layer(SetResponseHeaderLayer::overriding(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'")))
        .layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff")));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr,"VYNX NetPulse ready");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    engine.stop();
    let _ = task.await;
    Ok(())
}
