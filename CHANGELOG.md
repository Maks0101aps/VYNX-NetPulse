# Changelog

Changes follow Semantic Versioning and Conventional Commits.

## 0.3.0 — 2026-11-29

### Added

- Infrastructure dashboard with real host resources, lightweight push agents for multiple hosts/networks, read-only Docker Engine monitoring and bounded histories.
- Sustained local threshold rules with recovery hysteresis, persistent transitions, CSV export and optional desktop notifications.
- Single-administrator remote access, PBKDF2 passwords, hashed API/agent tokens, revocable sessions and native HTTPS/WSS.
- Protected token-file input for agents, systemd service templates, deployment instructions, and real TLS/agent plus controlled Docker API integration checks.
- Native Windows/Linux Desktop runtime checks through WebView2/WebKitGTK, with OS metric IPC assertions and screenshot artifacts.
- Automatic NSIS/MSI and DEB/AppImage builds, standalone server/agent archives, SHA-256 checksums and a release publication gate requiring successful checks on both platforms.

### Fixed after development review

- Revoked/expired sessions and API tokens terminate existing WebSockets; enabling auth invalidates anonymous streams. The client returns to sign-in rather than endlessly reconnecting.
- Password/username changes atomically invalidate other sessions and API tokens; disabled credentials cannot reappear after re-enabling auth. Login attempts and expensive verification work are bounded before execution.
- New password hashes use 600,000 PBKDF2-HMAC-SHA256 iterations. Credential parse errors are redacted, password-input DTOs omit Debug, and responses disable caching.
- TLS handshakes and queued workers are bounded and cancelled on listener shutdown. Proxy deployments retain Secure cookies and cannot disable authentication, including loopback backends.
- Agent authentication, token changes and report publication serialize; unknown peers cannot bypass source-IP restrictions. Freshness follows the reporting interval instead of a fixed 20 seconds.
- Remote agent traffic requires HTTPS; dedicated HTTP ingest is loopback-only. Redirects, URL credentials, implicit proxies and remote Docker named pipes are rejected.
- Docker polling cancels on configuration changes/shutdown, scoped tasks do not leak, truncated/chunk-overflow HTTP bodies are rejected, and missing CPU counters remain unavailable.
- Container history uses full IDs; multi-core CPU charts can exceed 100%. Development prefix-keyed histories remain stored for explicit legacy API queries.
- Missing-Docker-endpoint tests use the native transport on Windows and Linux; unsupported transports have a separate configuration-error check.
- Narrow Desktop windows keep branding and navigation within the sidebar, including Windows scrollbars; full navigation names remain available through button tooltips.

### Release boundaries

- One administrator identity; per-user/site roles, remote command execution, container control and external alert delivery are future work.
- Agent container summaries are live; separate remote container history and remote-agent alert rules are not included.
- Native runtime checks run on Windows/Linux GitHub-hosted operating systems. Physical hardware, vendor firmware and daemon permissions still need deployment-specific validation. Installers are unsigned.

## 0.3.0-dev.5 — Development preview

- Add authenticated remote access for `netpulse-server` with PBKDF2-HMAC-SHA256 (`ring`) passwords, per-IP login rate limiting (`429 Retry-After`), `HttpOnly; SameSite=Strict` sessions (and `Secure` under TLS), personal API tokens (`npapi_...`), and active session management.
- Add native TLS 1.2/1.3 listener (`tokio-rustls` + `rustls` PEM loader) supporting HTTPS and WSS (`NETPULSE_TLS_CERT`, `NETPULSE_TLS_KEY`), HSTS headers, and startup guards that refuse non-loopback HTTP binding without authentication and TLS (or explicit `NETPULSE_ALLOW_INSECURE_PROXY=1`).
- Add Svelte Login screen, sign-out control, and Settings Remote access & authentication panel; upgrade storage to schema 7 and verify via `scripts/auth-smoke.mjs`.

## 0.3.0-dev.4 — Development preview

- Add shared `netpulse-docker` Engine API client supporting Unix sockets, Windows named pipes, and loopback TCP endpoints (`DOCKER_HOST` or explicit override), collecting container inventory, cgroup v1/v2 CPU%, memory usage/limits, network Rx/Tx, block R/W, and PIDs.
- Add opt-in background Docker polling, bounded `container_samples` history (100,000 rows), retention/clear integration, `netpulse-agent --docker` reporting, Infrastructure Docker tab, and `scripts/docker-smoke.mjs` (schema 6).

## 0.3.0-dev.3 — Development preview

- Add standalone lightweight `netpulse-agent` binary pushing real `sysinfo` CPU, memory, swap, disk, and interface metrics over HTTP/HTTPS (`--ca-cert`, `--once`, `--interval`) with constant-time SHA-256 bearer tokens (`npag_...`) and optional per-agent source IP allowlists.
- Add optional dedicated agent ingest listener in `netpulse-core` (for Desktop or isolated LAN ingest), `POST /api/agents/ingest` in `netpulse-server`, bounded `agent_samples` history, Infrastructure Remote agents tab, and `scripts/agents-smoke.mjs` (schema 5).

## 0.3.0-dev.2 — Development preview

- Add opt-in local CPU, memory, swap and selected-filesystem threshold rules, shared across Web and Desktop.
- Evaluate sustained thresholds using monotonic elapsed time and separate recovery thresholds; missing/stale data is unknown and breaks pending duration without inventing recovery.
- Persist firing, recovered and cancelled transitions with original rule context, stable cursor pagination, CSV export and a 10,000-event cap within retention.
- Preserve unaffected rule state on edits; editing/removing/disabling a firing rule records cancellation. Restart begins a fresh evaluation, while history clearing preserves rule configuration and current monitoring state.
- Add optional native desktop notifications for committed transitions, using the existing notification setting. No external delivery services are contacted.
- Upgrade storage to schema 4, add validation and lifecycle tests, and add real-memory alert integration checks to CI. Agent, Docker and remote administration remain future 0.3 work.

## 0.3.0-dev.1 — Development preview

- Begin Infrastructure with real local core-host CPU, RAM, swap, system uptime and mounted filesystem capacities, shared by Desktop and Web.
- Independently collect OS metrics about every five seconds without enumerating processes; first CPU rates and missing capacities remain unavailable.
- Persist bounded resource history (100,000 samples, up to 601 averaged query points), preserve missing data, and include it in retention and history clearing.
- Add lazy Infrastructure UI with percentage charts, filesystem table, stale/error states, CSV/JSON export and English/Ukrainian labels.
- Add schema 3 upgrade preserving existing network preferences/history. This is an initial development block; remote agents, Docker, alert rules and authenticated remote administration remain outstanding for 0.3.

## 0.2.0 — 2026-11-28

### Added

- Opt-in, allowlisted UDP collection for NetFlow v5/v9, IPFIX and sFlow v5; bounded template caches, duplicate detection, visible parse/template/overload counters and metadata-only persistence.
- Read-only SNMPv3 authPriv profiles using SHA-256/SHA-1 and AES-128, bounded IF-MIB discovery, Counter64 polling, reset-aware speeds and router-interface history.
- Separate flow-counter totals and sFlow estimates, endpoint/protocol/path summaries, equal-period comparison, source/IP/protocol/port filters and paginated CSV/JSON export.
- Shared Desktop/Web source configuration and flow pages, source health, interactive communication paths, device-to-flow links and English/Ukrainian labels.
- SQLite schema migration preserving 0.1.0 preferences/history, bounded telemetry storage and clear-history generation guards.
- Real UDP/API/restart tests, optional localhost Net-SNMP interoperability checks and expanded Linux/Windows CI.

### Fixed

- Unrelated SNMP configuration/credential changes preserve collector sessions and unaffected pollers.
- Options-template reuse and older template messages cannot silently reinterpret flow records.
- sFlow samples with several descriptions of the same packet are counted once; sampled payloads are discarded.
- Low-bandwidth chart scales retain useful precision, and short desktop windows can scroll the navigation.
- New telemetry API validation errors are returned as JSON; credential-format errors never echo submitted values.

### Boundaries

- UDP source filtering is not authentication; use a trusted management network.
- SNMP credentials are session-only and must be supplied again after restart.
- Flow totals are exporter observations, not deduplicated whole-network billing totals. Unsupported template fields/options do not produce invented data.
- Raw flow and router histories each retain at most 200,000 rows in addition to the selected time retention.
- Remote HTTP administration, agents, infrastructure monitoring and advanced alerts remain future releases.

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
