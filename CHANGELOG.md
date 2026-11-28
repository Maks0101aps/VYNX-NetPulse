# Changelog

Changes follow Semantic Versioning and Conventional Commits.

## 0.1.0 — 2026-11-28

### Added

- Rust and pnpm workspaces with a UI-independent core, common models and SQLx SQLite storage.
- Real OS interface counters, addresses, bandwidth and session totals with counter-reset handling.
- Passive OS-neighbor inventory, persistent custom names, device observation history and status events.
- Loopback-only Axum server with REST, bounded WebSocket updates, origin/host checks and CSP.
- Shared Svelte 5 dashboard, device filters/details, traffic export, current Wi-Fi information, asynchronous diagnostics and a logical Cytoscape topology.
- uPlot history charts, light/dark/system themes, English/Ukrainian preferences and responsive navigation.
- Embedded-core Tauri 2 desktop host with restricted IPC, native window controls, tray and optional notifications.
- Retention cleanup, minute aggregation, separately recorded diagnostic history and user-confirmed history clearing.
- Focused Rust tests, a real-server smoke check, and Linux/Windows CI configuration.

### Fixed

- Desktop stream initialization when compact events arrive before the first full IPC snapshot.
- Chart loading on WebKitGTK with a POSIX `C` locale.

### Known limitations

- Remote HTTP access requires future authentication and TLS; use an authenticated SSH tunnel for personal remote access.
- Device inventory reflects the OS neighbor cache, not exhaustive discovery or verified physical topology.
- Windows operational state and localized Wi-Fi/ping fields can be unavailable; no data is invented.
- Traffic belongs to local host interfaces; per-device attribution requires future authorized telemetry sources.
- Infrastructure, Security and advanced Alerts remain future modules.
