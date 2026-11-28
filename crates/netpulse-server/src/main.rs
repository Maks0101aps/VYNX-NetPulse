use axum::{
    extract::{ws::Message, Query, Request, State, WebSocketUpgrade},
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use netpulse_common::*;
use netpulse_core::Engine;
use serde::Deserialize;
use std::{path::PathBuf, sync::Arc};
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
        return Err("Remote binding is disabled in 0.1.0; authentication and TLS are required before enabling remote access".into());
    }
    let db =
        PathBuf::from(std::env::var("NETPULSE_DB").unwrap_or_else(|_| "data/netpulse.db".into()));
    let engine = Engine::open(&db).await?;
    let task = engine.start();
    let dist =
        PathBuf::from(std::env::var("NETPULSE_WEB_DIR").unwrap_or_else(|_| "apps/web/dist".into()));
    let api = Router::new()
        .route("/snapshot", get(snapshot))
        .route("/settings", get(settings).put(save_settings))
        .route("/history", get(history).delete(clear))
        .route("/devices/refresh", post(refresh))
        .route("/devices/name", put(rename))
        .route("/diagnostics", post(diagnose).get(diagnostic_history))
        .route("/stream", get(stream))
        .fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error":"API endpoint not found"})),
            )
        });
    let app=Router::new().nest("/api",api).route("/health",get(||async{Json(serde_json::json!({"status":"ok","version":VERSION}))})).fallback_service(ServeDir::new(&dist).not_found_service(ServeFile::new(dist.join("index.html")))).with_state(engine.clone())
        .layer(RequestBodyLimitLayer::new(16384))
        .layer(middleware::from_fn(local_only))
        .layer(SetResponseHeaderLayer::overriding(header::CONTENT_SECURITY_POLICY,HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'")))
        .layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS,HeaderValue::from_static("nosniff")));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr,"VYNX NetPulse ready");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    engine.stop();
    let _ = task.await;
    Ok(())
}
