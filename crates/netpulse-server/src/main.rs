mod tls;
use axum::{
    body::Bytes,
    extract::{
        ws::Message, ConnectInfo, DefaultBodyLimit, Query, Request, State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Extension, Json, Router,
};
use netpulse_common::*;
use netpulse_core::{auth::AuthError, Engine};
use serde::Deserialize;
use std::{net::SocketAddr, path::PathBuf, sync::Arc};
use tower_http::{
    limit::RequestBodyLimitLayer,
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

#[derive(Clone, Copy, Debug)]
struct PeerAddr(SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, tls::ServerListener>>
    for PeerAddr
{
    fn connect_info(target: axum::serve::IncomingStream<'_, tls::ServerListener>) -> Self {
        Self(*target.remote_addr())
    }
}

#[derive(Clone)]
struct ServerState {
    engine: Arc<Engine>,
    remote_mode: bool,
    tls_enabled: bool,
}

#[derive(Clone, Default)]
struct AuthSessionExt {
    authenticated: bool,
    session_id: Option<String>,
    username: Option<String>,
    credential: Option<String>,
}

impl axum::extract::FromRef<ServerState> for Arc<Engine> {
    fn from_ref(state: &ServerState) -> Self {
        state.engine.clone()
    }
}

struct ApiAuthErr(AuthError);

impl IntoResponse for ApiAuthErr {
    fn into_response(self) -> Response {
        let mut headers = HeaderMap::new();
        let status = match &self.0 {
            AuthError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            AuthError::Forbidden(_) => StatusCode::FORBIDDEN,
            AuthError::RateLimited(secs) => {
                if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
                    headers.insert(header::RETRY_AFTER, v);
                }
                StatusCode::TOO_MANY_REQUESTS
            }
            AuthError::BadRequest(_) => StatusCode::BAD_REQUEST,
            AuthError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (
            status,
            headers,
            Json(serde_json::json!({"error": self.0.message()})),
        )
            .into_response()
    }
}

impl From<AuthError> for ApiAuthErr {
    fn from(err: AuthError) -> Self {
        Self(err)
    }
}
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
    ConnectInfo(PeerAddr(addr)): ConnectInfo<PeerAddr>,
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
async fn auth_status(
    State(st): State<ServerState>,
    Extension(session): Extension<AuthSessionExt>,
) -> Json<AuthStatus> {
    Json(
        st.engine
            .auth_status(
                session.authenticated,
                session.username,
                st.remote_mode,
                st.tls_enabled,
            )
            .await,
    )
}

async fn auth_login(
    State(st): State<ServerState>,
    ConnectInfo(PeerAddr(addr)): ConnectInfo<PeerAddr>,
    payload: Result<Json<LoginInput>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiAuthErr> {
    let Json(input) =
        payload.map_err(|_| ApiAuthErr(AuthError::BadRequest("Invalid login fields".into())))?;
    let (_, raw_token, expires_at) = st.engine.login(input, Some(addr.ip())).await?;
    let ttl = (expires_at - now()).max(60);
    let secure = if st.tls_enabled || st.remote_mode {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "netpulse_session={raw_token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={ttl}{secure}"
    );
    let mut resp =
        Json(serde_json::json!({"authenticated": true, "expires_at": expires_at})).into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    Ok(resp)
}

async fn auth_logout(
    State(st): State<ServerState>,
    Extension(session): Extension<AuthSessionExt>,
) -> Response {
    if let Some(sid) = session.session_id.as_deref() {
        let _ = st.engine.logout(sid).await;
    }
    let secure = if st.tls_enabled || st.remote_mode {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!("netpulse_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0{secure}");
    let mut resp = Json(serde_json::json!(true)).into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

async fn save_auth_settings(
    State(st): State<ServerState>,
    Extension(session): Extension<AuthSessionExt>,
    payload: Result<Json<AuthSettingsInput>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<bool>, ApiAuthErr> {
    let Json(input) = payload.map_err(|_| {
        ApiAuthErr(AuthError::BadRequest(
            "Invalid authentication fields".into(),
        ))
    })?;
    st.engine
        .save_auth_settings(input, st.remote_mode, session.session_id.as_deref())
        .await?;
    Ok(Json(true))
}

async fn auth_sessions(
    State(st): State<ServerState>,
    Extension(session): Extension<AuthSessionExt>,
) -> ApiResult<Vec<SessionSummary>> {
    Ok(Json(
        st.engine
            .storage
            .list_sessions(session.session_id.as_deref())
            .await
            .map_err(error)?,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdBody {
    id: String,
}

async fn revoke_auth_session(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<IdBody>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<bool> {
    let Json(body) = payload.map_err(|err| error(err.body_text()))?;
    Ok(Json(
        e.storage.revoke_session(&body.id).await.map_err(error)?,
    ))
}

async fn auth_tokens(State(e): State<Arc<Engine>>) -> ApiResult<Vec<ApiTokenSummary>> {
    Ok(Json(e.storage.list_api_tokens().await.map_err(error)?))
}

async fn create_auth_token(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<CreateApiTokenInput>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<ApiTokenIssued> {
    let Json(input) = payload.map_err(|err| error(err.body_text()))?;
    Ok(Json(e.create_api_token(input).await.map_err(error)?))
}

async fn revoke_auth_token(
    State(e): State<Arc<Engine>>,
    payload: Result<Json<IdBody>, axum::extract::rejection::JsonRejection>,
) -> ApiResult<bool> {
    let Json(body) = payload.map_err(|err| error(err.body_text()))?;
    Ok(Json(
        e.storage.revoke_api_token(&body.id).await.map_err(error)?,
    ))
}

async fn stream_authorized(e: &Engine, session: &AuthSessionExt) -> bool {
    if !e.is_auth_enabled().await {
        return true;
    }
    match session.credential.as_deref() {
        Some(token) if token.starts_with("npsess_") => {
            e.authenticate_session(token).await.is_some()
        }
        Some(token) => e.authenticate_api_token(token).await.is_some(),
        None => false,
    }
}
async fn stream(
    State(e): State<Arc<Engine>>,
    Extension(session): Extension<AuthSessionExt>,
    ws: WebSocketUpgrade,
) -> Response {
    let mut rx = e.updates.subscribe();
    ws.max_message_size(1024).on_upgrade(move |mut socket|async move {
        let mut previous=None;
        let mut auth_check=tokio::time::interval(std::time::Duration::from_secs(2));
        loop {tokio::select! {
            _=auth_check.tick()=>{
                if !stream_authorized(&e,&session).await {
                    let _=tokio::time::timeout(std::time::Duration::from_secs(2),socket.send(Message::Close(Some(axum::extract::ws::CloseFrame {code:1008,reason:"Authentication required".into()})))).await;
                    break;
                }
            },
            update=rx.recv()=>match update {
                Ok(s)=>{
                    if !stream_authorized(&e,&session).await {continue;}
                    let sent=tokio::time::timeout(std::time::Duration::from_secs(5),socket.send(Message::Text(netpulse_core::stream_payload(&s,previous.as_ref()).to_string().into()))).await;
                    if !matches!(sent,Ok(Ok(()))) {break;}
                    previous=Some(s);
                },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>continue,
                Err(_)=>break,
            },
            message=socket.recv()=>match message {Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break,_=>{}}
        }}
    })
}
fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let header_val = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in header_val.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix(name).and_then(|s| s.strip_prefix('=')) {
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

fn is_loopback_host(host: &str) -> bool {
    host.parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.ip().is_loopback())
        || host == "localhost"
        || host
            .strip_prefix("localhost:")
            .is_some_and(|p| p.parse::<u16>().is_ok())
}

fn valid_host_header(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 256
        && !host
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '/' || c == '\\')
}

async fn security_and_auth(
    State(st): State<ServerState>,
    mut req: Request,
    next: Next,
) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let allowed_origins = st.engine.auth_allowed_origins().await;

    if !st.remote_mode {
        if !is_loopback_host(host) {
            return (StatusCode::FORBIDDEN, "Only loopback hosts are allowed").into_response();
        }
    } else if !valid_host_header(host) {
        return (StatusCode::FORBIDDEN, "Invalid Host header").into_response();
    }

    if let Some(origin) = req.headers().get(header::ORIGIN) {
        let Ok(origin_str) = origin.to_str() else {
            return (StatusCode::FORBIDDEN, "Origin rejected").into_response();
        };
        let scheme = if st.tls_enabled { "https" } else { "http" };
        let expected_same = format!("{scheme}://{host}");
        let proxy_https =
            !st.tls_enabled && st.remote_mode && origin_str == format!("https://{host}");
        let explicit_ok = allowed_origins.iter().any(|o| o == origin_str);
        if origin_str != expected_same && !proxy_https && !explicit_ok {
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

    let path = req.uri().path().to_string();
    let mut session_ext = AuthSessionExt::default();
    let auth_enabled = st.engine.is_auth_enabled().await;
    if let Some(token) = cookie_value(req.headers(), "netpulse_session") {
        if let Some((sid, user)) = st.engine.authenticate_session(token).await {
            session_ext = AuthSessionExt {
                authenticated: true,
                session_id: Some(sid),
                username: Some(user),
                credential: Some(token.to_string()),
            };
        }
    }
    if !session_ext.authenticated {
        if let Some(bearer) = netpulse_core::agents::extract_bearer(req.headers()) {
            if let Some(user) = st.engine.authenticate_api_token(bearer).await {
                session_ext = AuthSessionExt {
                    authenticated: true,
                    session_id: None,
                    username: Some(user),
                    credential: Some(bearer.to_string()),
                };
            }
        }
    }

    let is_public_api = matches!(
        path.as_str(),
        "/api/auth/status" | "/api/auth/login" | "/api/agents/ingest"
    );
    if auth_enabled && path.starts_with("/api/") && !is_public_api && !session_ext.authenticated {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Authentication required"})),
        )
            .into_response();
    }

    req.extensions_mut().insert(session_ext);
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if st.tls_enabled {
        response.headers_mut().insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000"),
        );
    }
    response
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
    let allow_insecure_proxy = std::env::var("NETPULSE_ALLOW_INSECURE_PROXY")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let remote_mode = !addr.ip().is_loopback() || allow_insecure_proxy;
    let tls_cert = std::env::var("NETPULSE_TLS_CERT")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let tls_key = std::env::var("NETPULSE_TLS_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let tls_config = match (tls_cert, tls_key) {
        (Some(cert), Some(key)) => Some(tls::load_tls_config(&cert, &key)?),
        (None, None) => None,
        _ => return Err("Both NETPULSE_TLS_CERT and NETPULSE_TLS_KEY must be set together".into()),
    };
    let tls_enabled = tls_config.is_some();

    let db =
        PathBuf::from(std::env::var("NETPULSE_DB").unwrap_or_else(|_| "data/netpulse.db".into()));
    let engine = Engine::open(&db).await?;
    engine.bootstrap_auth_from_env().await?;

    if remote_mode {
        if !engine.is_auth_enabled().await {
            return Err("Remote HTTP binding requires authentication; set NETPULSE_ADMIN_PASSWORD or enable authentication locally first".into());
        }
        if !tls_enabled && !allow_insecure_proxy {
            return Err("Remote HTTP binding requires TLS (NETPULSE_TLS_CERT and NETPULSE_TLS_KEY), or NETPULSE_ALLOW_INSECURE_PROXY=1 behind a TLS proxy".into());
        }
        if !tls_enabled {
            tracing::warn!("Remote binding started without built-in TLS (NETPULSE_ALLOW_INSECURE_PROXY=1); ensure a TLS reverse proxy terminates HTTPS");
        }
    }

    let task = engine.start();
    let dist =
        PathBuf::from(std::env::var("NETPULSE_WEB_DIR").unwrap_or_else(|_| "apps/web/dist".into()));
    let state = ServerState {
        engine: engine.clone(),
        remote_mode,
        tls_enabled,
    };
    let api = Router::new()
        .route("/auth/status", get(auth_status))
        .route("/auth/login", post(auth_login))
        .route("/auth/logout", post(auth_logout))
        .route("/auth/settings", put(save_auth_settings))
        .route("/auth/sessions", get(auth_sessions))
        .route("/auth/sessions/revoke", post(revoke_auth_session))
        .route("/auth/tokens", get(auth_tokens).post(create_auth_token))
        .route("/auth/tokens/revoke", post(revoke_auth_token))
        .route("/snapshot", get(snapshot))
        .route("/agents", get(agent_status))
        .route("/agents/config", get(agent_config).put(save_agent_config))
        .route("/agents/token", post(issue_agent_token))
        .route("/agents/revoke", post(revoke_agent_token))
        .route("/agents/history", get(agent_history))
        .route(
            "/agents/ingest",
            post(agent_ingest).layer(DefaultBodyLimit::max(AGENT_REPORT_MAX_BYTES)),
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
    let app=Router::new().nest("/api",api).route("/health",get(||async{Json(serde_json::json!({"status":"ok","version":VERSION}))})).fallback_service(ServeDir::new(&dist).not_found_service(ServeFile::new(dist.join("index.html")))).with_state(state.clone())
        .layer(RequestBodyLimitLayer::new(AGENT_REPORT_MAX_BYTES))
        .layer(middleware::from_fn_with_state(state, security_and_auth))
        .layer(SetResponseHeaderLayer::overriding(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'")))
        .layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff")));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, tls = tls_enabled, remote = remote_mode, "VYNX NetPulse ready");
    let server_listener = match tls_config {
        Some(tls_cfg) => tls::ServerListener::Tls(tls::TlsListener::new(listener, tls_cfg)?),
        None => tls::ServerListener::Plain(listener),
    };
    axum::serve(
        server_listener,
        app.into_make_service_with_connect_info::<PeerAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    engine.stop();
    let _ = task.await;
    Ok(())
}
