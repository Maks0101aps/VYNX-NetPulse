#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use netpulse_common::*;
use netpulse_core::Engine;
use std::sync::Arc;
use tauri::{
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    Emitter, Manager,
};
use tauri_plugin_notification::NotificationExt;
#[tauri::command]
async fn netpulse_request(
    engine: tauri::State<'_, Arc<Engine>>,
    action: String,
    payload: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let p = payload.unwrap_or(serde_json::Value::Null);
    let text = |key: &str| p[key].as_str().unwrap_or("").to_string();
    match action.as_str() {
        "agent_status" => Ok(serde_json::to_value(engine.agent_status().await).unwrap()),
        "agent_config" => Ok(serde_json::to_value(engine.agent_config().await).unwrap()),
        "save_agent_config" => Ok(serde_json::to_value(
            engine
                .save_agent_config(serde_json::from_value(p).map_err(|e| e.to_string())?)
                .await?,
        )
        .unwrap()),
        "agent_issue_token" => {
            Ok(serde_json::to_value(engine.issue_agent_token(&text("agent_id")).await?).unwrap())
        }
        "agent_revoke_token" => {
            engine.revoke_agent_token(&text("agent_id")).await?;
            Ok(serde_json::json!(true))
        }
        "agent_history" => {
            let q: AgentHistoryQuery = serde_json::from_value(p).map_err(|e| e.to_string())?;
            q.validate()?;
            Ok(serde_json::to_value(
                engine
                    .storage
                    .agent_history(&q)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "docker_status" => Ok(serde_json::to_value(engine.docker_status().await).unwrap()),
        "docker_config" => Ok(serde_json::to_value(engine.docker_config().await).unwrap()),
        "save_docker_config" => Ok(serde_json::to_value(
            engine
                .save_docker_config(serde_json::from_value(p).map_err(|e| e.to_string())?)
                .await?,
        )
        .unwrap()),
        "container_history" => {
            let q: ContainerHistoryQuery = serde_json::from_value(p).map_err(|e| e.to_string())?;
            q.validate()?;
            Ok(serde_json::to_value(
                engine
                    .storage
                    .container_history(&q)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "auth_status" => {
            Ok(serde_json::to_value(engine.auth_status(true, None, false, false).await).unwrap())
        }
        "save_auth_settings" => {
            let input: AuthSettingsInput = serde_json::from_value(p)
                .map_err(|_| "Invalid authentication fields".to_string())?;
            engine
                .save_auth_settings(input, false, None)
                .await
                .map_err(|e| e.message())?;
            Ok(serde_json::json!(true))
        }
        "auth_sessions" => Ok(serde_json::to_value(
            engine
                .storage
                .list_sessions(None)
                .await
                .map_err(|e| e.to_string())?,
        )
        .unwrap()),
        "revoke_auth_session" => Ok(serde_json::to_value(
            engine
                .storage
                .revoke_session(&text("id"))
                .await
                .map_err(|e| e.to_string())?,
        )
        .unwrap()),
        "auth_tokens" => Ok(serde_json::to_value(
            engine
                .storage
                .list_api_tokens()
                .await
                .map_err(|e| e.to_string())?,
        )
        .unwrap()),
        "create_auth_token" => {
            let input: CreateApiTokenInput =
                serde_json::from_value(p).map_err(|e| e.to_string())?;
            Ok(serde_json::to_value(engine.create_api_token(input).await?).unwrap())
        }
        "revoke_auth_token" => Ok(serde_json::to_value(
            engine
                .storage
                .revoke_api_token(&text("id"))
                .await
                .map_err(|e| e.to_string())?,
        )
        .unwrap()),
        "alert_status" => Ok(serde_json::to_value(engine.alert_status().await).unwrap()),
        "save_alert_rules" => {
            engine
                .save_alert_rules(serde_json::from_value(p).map_err(|e| e.to_string())?)
                .await?;
            Ok(serde_json::json!(true))
        }
        "alert_history" => {
            let q: AlertHistoryQuery = serde_json::from_value(p).map_err(|e| e.to_string())?;
            q.validate()?;
            Ok(serde_json::to_value(
                engine
                    .storage
                    .alert_history(&q)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "host_status" => Ok(serde_json::to_value(engine.host.read().await.clone()).unwrap()),
        "host_history" => {
            let q: HostHistoryQuery = serde_json::from_value(p).map_err(|e| e.to_string())?;
            q.validate()?;
            Ok(serde_json::to_value(
                engine
                    .storage
                    .host_history(q.seconds)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "telemetry_config" => Ok(serde_json::to_value(engine.telemetry.config().await).unwrap()),
        "save_telemetry_config" => {
            engine
                .telemetry
                .save_config(serde_json::from_value(p).map_err(|e| e.to_string())?)
                .await?;
            Ok(serde_json::json!(true))
        }
        "telemetry_status" => {
            Ok(serde_json::to_value(engine.telemetry.status.read().await.clone()).unwrap())
        }
        "flow_analytics" => {
            let q: FlowQuery = serde_json::from_value(p).map_err(|e| e.to_string())?;
            q.validate()?;
            Ok(serde_json::to_value(
                engine
                    .storage
                    .flow_analytics(&q)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "router_history" => {
            let q: RouterHistoryQuery = serde_json::from_value(p).map_err(|e| e.to_string())?;
            q.validate()?;
            Ok(serde_json::to_value(
                engine
                    .storage
                    .router_history(&q)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "snmp_credentials" => {
            engine
                .telemetry
                .set_credentials(
                    serde_json::from_value(p)
                        .map_err(|_| "Invalid SNMP credential fields".to_string())?,
                )
                .await?;
            Ok(serde_json::json!(true))
        }
        "snmp_forget" => {
            engine
                .telemetry
                .forget_credentials(&text("profile_id"))
                .await?;
            Ok(serde_json::json!(true))
        }
        "snmp_discover" => Ok(serde_json::to_value(
            engine.telemetry.discover(&text("profile_id")).await?,
        )
        .unwrap()),
        "snapshot" => Ok(serde_json::to_value(engine.snapshot.read().await.clone()).unwrap()),
        "settings" => Ok(serde_json::to_value(engine.settings.read().await.clone()).unwrap()),
        "save_settings" => {
            engine
                .save_settings(serde_json::from_value(p).map_err(|e| e.to_string())?)
                .await?;
            Ok(serde_json::Value::Bool(true))
        }
        "history" => {
            let seconds = p["seconds"].as_i64().unwrap_or(3600);
            if !(60..=7_776_000).contains(&seconds) || text("interface").len() > 256 {
                return Err("Invalid history range".into());
            }
            Ok(serde_json::to_value(
                engine
                    .storage
                    .history(&text("interface"), seconds)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "diagnostic_history" => {
            let seconds = p["seconds"].as_i64().unwrap_or(3600);
            if !(60..=7_776_000).contains(&seconds) {
                return Err("Invalid history range".into());
            }
            Ok(serde_json::to_value(
                engine
                    .storage
                    .diagnostic_history(seconds)
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .unwrap())
        }
        "refresh" => Ok(serde_json::to_value(engine.refresh_devices().await?).unwrap()),
        "rename" => {
            engine
                .rename_device(&text("ip"), &text("interface"), &text("name"))
                .await?;
            Ok(serde_json::Value::Bool(true))
        }
        "diagnose" => Ok(serde_json::to_value(engine.diagnose(&text("target")).await?).unwrap()),
        "clear" => {
            engine.clear_history().await?;
            Ok(serde_json::Value::Bool(true))
        }
        _ => Err("Unknown command".into()),
    }
}
fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "netpulse=info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    tracing::info!("Starting NetPulse Desktop");
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            tracing::info!("Opening embedded core storage");
            let path = app.path().app_local_data_dir()?.join("netpulse.db");
            let engine = tauri::async_runtime::block_on(Engine::open(&path))
                .map_err(std::io::Error::other)?;
            tracing::info!("Embedded core ready");
            let monitor = engine.clone();
            tauri::async_runtime::spawn(async move {
                monitor.start().await.ok();
            });
            let handle = app.handle().clone();
            let alert_handle = app.handle().clone();
            let alert_engine = engine.clone();
            let mut alert_rx = engine.alert_notifications.subscribe();
            tauri::async_runtime::spawn(async move {
                loop {
                    match alert_rx.recv().await {
                        Ok(event) => {
                            let settings = alert_engine.settings.read().await.clone();
                            if settings.desktop_notifications {
                                let transition =
                                    match (settings.language.as_str(), event.transition.as_str()) {
                                        ("uk", "firing") => "Спрацювало",
                                        ("uk", "recovered") => "Відновлено",
                                        ("uk", "cancelled") => "Скасовано",
                                        (_, "firing") => "Firing",
                                        (_, "recovered") => "Recovered",
                                        (_, "cancelled") => "Cancelled",
                                        _ => &event.transition,
                                    };
                                if let Err(error) = alert_handle
                                    .notification()
                                    .builder()
                                    .title("VYNX NetPulse")
                                    .body(format!(
                                        "{}: {}{}",
                                        event.name,
                                        transition,
                                        event
                                            .value
                                            .map(|v| format!(" ({v:.1}%)"))
                                            .unwrap_or_default()
                                    ))
                                    .show()
                                {
                                    eprintln!("Desktop alert notification failed: {error}");
                                }
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(count)) => eprintln!(
                            "Skipped {count} desktop alert notifications; see Alerts history"
                        ),
                        Err(_) => break,
                    }
                }
            });
            let stream = engine.clone();
            let mut rx = engine.updates.subscribe();
            tauri::async_runtime::spawn(async move {
                let mut last_event = now();
                let mut previous = None;
                loop {
                    match rx.recv().await {
                        Ok(s) => {
                            let payload = netpulse_core::stream_payload(&s, previous.as_ref());
                            let _ = handle.emit("netpulse:snapshot", &payload);
                            previous = Some(s.clone());
                            if stream.settings.read().await.desktop_notifications {
                                if let Some(event) =
                                    s.events.first().filter(|e| e.timestamp > last_event)
                                {
                                    let _ = handle
                                        .notification()
                                        .builder()
                                        .title("VYNX NetPulse")
                                        .body(&event.message)
                                        .show();
                                }
                            }
                            if let Some(e) = s.events.first() {
                                last_event = last_event.max(e.timestamp);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            });
            app.manage(engine);
            tracing::info!("Creating desktop tray");
            let show = MenuItem::with_id(app, "show", "Show NetPulse", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png"))?;
            TrayIconBuilder::new()
                .icon(icon)
                .tooltip("VYNX NetPulse")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            tracing::info!("Desktop setup complete");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![netpulse_request])
        .build(tauri::generate_context!())
        .expect("Failed to build NetPulse desktop")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<Arc<Engine>>().stop();
            }
        });
}
