# VYNX NetPulse

**Your network. Full visibility.**

All-in-One Network Intelligence Platform by **VYNX Technology**. A local-first Rust application with a shared Svelte interface for Linux, Windows and the browser. It has no account requirement, advertising, subscription or vendor usage tracking. Version **0.3.0 — Infrastructure** includes local host monitoring, threshold alerts, remote agents, Docker containers and authenticated TLS remote access.

NetPulse measures the host on which its core runs. Monitor only infrastructure you own or are authorized to administer.

![NetPulse overview with network identifiers masked](assets/overview.png)

## Install v0.3.0

Download the native installers from [GitHub Releases](https://github.com/Maks0101aps/VYNX-NetPulse/releases/tag/v0.3.0): Windows x64 **NSIS (`.exe`) / MSI**, or Linux x64 **DEB / AppImage**. Windows requires WebView2. Linux requires a graphical session and WebKitGTK 4.1; distribution packages can install the required runtime libraries. Make an AppImage executable before running it (`chmod +x *.AppImage`).

Separate server/agent archives include both binaries, the built Web interface, deployment examples and documentation. Extract the archive, set `NETPULSE_WEB_DIR` to the absolute path of its `web` directory, and run `bin/netpulse-server` (Windows: `bin/netpulse-server.exe`). The dashboard opens at **http://127.0.0.1:8750**.

Compare downloads against the platform's `SHA256SUMS-*.sha256` file. Installers are unsigned. Stop the previous application and back up its SQLite database before upgrading.

## Native Desktop screenshots

These captures come from the actual Tauri application on GitHub-hosted operating systems, using its embedded Rust core and native WebKitGTK/WebView2. Resource values belong to the CI hosts; host and network identifiers are concealed before capture. The WebDriver captures the application's client area.

| Ubuntu 24.04 / WebKitGTK | Windows / WebView2 |
| --- | --- |
| ![Actual Linux Desktop infrastructure metrics](assets/desktop-linux.png) | ![Actual Windows Desktop infrastructure metrics](assets/desktop-windows.png) |

Source: [successful native runtime checks and screenshot artifacts](https://github.com/Maks0101aps/VYNX-NetPulse/actions/runs/46279937675).

## What works

- Local core-host CPU, RAM, swap, system uptime and mounted filesystem capacity, with bounded CPU/RAM/swap history and CSV/JSON export.
- Local threshold rules with sustained duration, separate recovery thresholds, persistent transition history and opt-in Desktop notifications.
- Lightweight `netpulse-agent` push monitoring with one-time SHA-256 hashed bearer tokens, optional per-agent IP allowlists, bounded agent history and optional container forwarding (`--docker`).
- Opt-in read-only Docker container monitoring via local socket, named pipe or loopback TCP with cgroup CPU/memory/I/O stats and container history.
- Authenticated remote access for `netpulse-server` with PBKDF2-HMAC-SHA256 passwords, login rate limiting, `HttpOnly; SameSite=Strict` sessions, personal API tokens and built-in TLS (`NETPULSE_TLS_CERT` / `NETPULSE_TLS_KEY`).
- UDP collection of NetFlow v5/v9, IPFIX and sFlow v5 from explicitly allowed exporters.
- Traffic by endpoint, protocol and observed path, equal-window period comparisons, filters, pagination, CSV and JSON exports.
- Read-only SNMPv3 authPriv polling with SHA-256 or SHA-1 authentication and AES-128 privacy, real IF-MIB interface discovery, Counter64 history and reset-aware speeds.

- Real interface counters, IPv4/IPv6 addresses, MAC addresses where available, bandwidth and session traffic.
- A live overview, traffic and diagnostic history, interface selection and CSV export.
- Passive device inventory from the operating system's neighbor cache, first/last observation, status changes, search, sorting, custom names and device details.
- Current Wi-Fi information provided by the OS; Ethernet and unavailable states are explicit.
- User-initiated DNS, four ICMP probes, gateway, TCP 443 and HTTPS HEAD checks, with timings, errors, average latency, jitter and packet loss.
- An interactive logical topology: the default route is confirmed by the OS; neighbor links are dashed and do not claim physical connectivity.
- SQLite persistence, bounded history queries, minute aggregation after 24 hours, retention settings and history clearing.
- Dark, light and system themes, English and Ukrainian, responsive navigation and keyboard-accessible details dialogs.
- A Tauri 2 application running its own embedded core, with native window controls, a tray menu and optional native notifications. It does not start an HTTP server.

Security and advanced Alerts remain future work. There are no production mock metrics. Missing information is shown as unavailable rather than estimated.

## Host infrastructure

Open **Infrastructure** to monitor the computer running the core. A Web browser observes its server host; Desktop observes its own embedded-core host. The Core host tab monitors this computer; the Remote agents tab handles registered remote hosts.

CPU and memory refresh approximately every five seconds in an independent blocking worker. The first CPU reading is unavailable until a second reading establishes a delta. CPU is normalized to 0–100% across logical CPUs. Memory pressure is `(total − OS-available) / total`, not a sum of process allocations. Zero configured swap is shown explicitly, with no invented percentage. Uptime belongs to the OS, independently of NetPulse's monitoring session.

Mounted filesystem capacities are OS-reported, limited to 128 entries and never summed: mount points can share physical storage. Invalid capacity reads remain unavailable. Collection does not enumerate processes or read file contents. Temperature, disk history and per-container metrics are not collected in this block. Depending on permissions, virtualization and filesystem support, the OS may expose fewer mounts or host-wide rather than container-limited resources.

CPU, memory and swap percentages persist at the collection cadence. Queries return at most 601 averaged points, missing percentages remain null, and visible long gaps break the chart. The existing retention setting applies, with a hard cap of 100,000 samples (roughly 5.8 days at a five-second cadence). A selected seven-day range can therefore contain less history. Clearing history also removes these measurements; queued pre-clear host reads cannot repopulate it. Mounts and hostnames are returned live, not persisted as host-history metadata.

The page polls only while mounted and visible, marks measurements older than 20 seconds as stale, and retains the last values on a request failure. CSV exports the displayed averaged percentage history; JSON includes the current host status and that history. REST `GET /api/infrastructure/host` and `GET /api/infrastructure/history?seconds=3600` share the same engine/storage with the Desktop `host_status` and `host_history` actions.

Opening an existing database upgrades it additively to schema 7, preserving settings, inventory and existing history. Back up SQLite with the previous application stopped before upgrading; older versions cannot open schema 7. The release adds no external database requirement.

## Local alert rules

Open **Alerts**, add a named rule, select CPU, memory, swap or disk capacity, set trigger/recovery percentages and duration, then enable and save. Monitoring always uses the saved configuration; new rules are disabled by default. Up to 32 rules are supported, with a trigger of 1–100%, a lower recovery threshold of 0% or more, and a duration of 5–3,600 seconds. Disk rules match one exact OS mount point; unavailable/removed mounts and unconfigured swap are unknown.

The five-second host collector evaluates actual instantaneous readings. A rule fires only after continuously observed values at or above its trigger for the configured monotonic duration. Intermediate drops reset pending duration. Once firing, it stays latched until a reading at or below recovery; the gap between thresholds prevents repeated flapping. Missing/nonfinite readings and collection gaps longer than 15 seconds break pending duration and show unknown, while preserving an already firing latch. Missing data never creates recovery. Evaluation can lag the requested duration by one collection interval; gaps between readings do not prove what happened continuously at the OS level.

Only committed **firing**, **recovered** and **cancelled** transitions are shown/delivered. Changes to unrelated rules preserve state; changing, disabling or deleting a firing rule cancels that evaluation. A cancellation is not a measurement-based recovery. Original names, metric, mount, thresholds and observed values are retained in the journal even after rule edits/deletion. Cursor pagination serves up to 100 events per API request (50 in the UI); CSV exports the displayed page. History retains at most 10,000 transitions and follows the shared retention setting.

Rules and transition history persist in SQLite. Runtime pending timers/latches start fresh after core restart: an enabled rule may fire again after a new sustained observation. Clear history removes transition records while preserving rules and current runtime monitoring state, so an already firing rule does not immediately create a duplicate. Rule edits and transitions serialize with history clearing; transition-storage failures remain visible rather than advancing to an unrecorded state.

Desktop receives new committed transitions through a bounded internal channel and displays native notifications only when **Desktop notifications** is enabled in Settings. OS permissions/settings can suppress delivery; the local journal remains the source of truth. Web shows status and history in the dashboard without browser push notifications. Email, Telegram, Discord and webhook delivery are not implemented or contacted.

REST `GET /api/alerts`, `PUT /api/alerts/rules` (an array of complete rule objects), and `GET /api/alerts/history?limit=50&before_id=123` share the Desktop `alert_status`, `save_alert_rules` and `alert_history` actions. Rules currently apply to the local core host; network-device availability, flow thresholds and remote-agent alerting remain future work. `scripts/alerts-smoke.mjs` uses an isolated database and real OS memory readings to verify duration, deduplication, cancellation, pagination, restart and clearing. It does not create artificial load or deliver external notifications.

## Remote agents and multiple networks

Each registered agent represents one host on an authorized network; up to 64 agents can report to one core. Give hosts descriptive names that identify their site/network. The agent reports its own interfaces and host resources, not all devices on its subnet. It does not accept remote commands or scan networks. Grouped site topology is future work.

1. In **Infrastructure → Remote agents**, add a stable agent ID and name, optionally restrict its source IP, enable it, and save. IP allowlists use the actual TCP peer; forwarding headers are not trusted. Through a reverse proxy the peer is the proxy address, so enforce original client restrictions at that proxy as well.
2. Generate a token. Copy it once to a protected file on the agent host. SQLite stores only its SHA-256 hash; rotation invalidates the previous token. Do not put production tokens in shell history or source control.
3. Run the binary on that host, for example:

```sh
NETPULSE_AGENT_SERVER=https://netpulse.example.com:8750 \
NETPULSE_AGENT_ID=edge-1 \
netpulse-agent --token-file /etc/vynx-netpulse/agent.token --interval 15
```

Use `--ca-cert /path/to/ca.pem` for a private CA. HTTPS validates the server certificate and hostname; there is no insecure certificate bypass. Remote HTTP, embedded URL credentials, redirects and implicit HTTP proxies are rejected/disabled. HTTP is supported for loopback, including an SSH tunnel. `--once` takes one report and exits; `--docker` optionally includes local container observations. `--help` lists environment equivalents, including `NETPULSE_AGENT_TOKEN_FILE`, `NETPULSE_AGENT_CA_CERT` and `NETPULSE_AGENT_DOCKER`.

4. Confirm **Online**, host metrics, interfaces and history in the dashboard. The stale timeout follows the reported interval (`3 × interval + 10 seconds`); supported intervals are 5–300 seconds. Receipt time controls server history; the agent's own timestamp is displayed separately. Restarts clear live status until a new report arrives, while history persists.

The optional dedicated **HTTP** ingest listener is disabled by default and loopback-only. Use the main server's HTTPS `/api/agents/ingest` endpoint for remote hosts, or tunnel to the dedicated port. Existing development configurations that requested a LAN HTTP listener show a runtime error rather than exposing tokens. Agent requests are bounded to 256 KiB, 128 interfaces, 128 mounts and 128 container summaries. Agent host history has a global 100,000-row cap plus time retention. Authentication, revocation, persistence and publication serialize so an in-flight report cannot repopulate removed agents or bypass a completed token revocation.

## Docker monitoring

In **Infrastructure → Docker**, enable monitoring and save. The default endpoint uses `DOCKER_HOST`, a local Docker socket (including rootless `$XDG_RUNTIME_DIR/docker.sock`) or the Windows Docker named pipe. An explicit endpoint can override it. Only local sockets/pipes or literal loopback TCP/`localhost` endpoints are accepted; remote named pipes are rejected. OS permissions still apply. Access to a Docker socket grants powerful daemon privileges even though NetPulse itself only sends bounded GET requests; do not add broad socket permissions merely to hide a permission error.

The collector reads version, inventory and nonstreaming stats. It never reads container environments/logs/files or starts/stops/executes containers. Inventory is capped at 128 containers and stats at the first 64 running containers, with six concurrent requests, five-second per-request timeouts and a four-MiB response cap. Configuration changes and shutdown cancel polling, and superseded polls cannot publish stale configuration results. Unavailable stats remain unavailable. Empty inventory is a valid result.

CPU follows the Docker convention: 100% is one logical CPU, so multi-core containers can exceed 100%; history charts expand accordingly. Memory subtracts cgroup v2 `inactive_file` or v1 `total_inactive_file`/cache where available. RX/TX and block I/O are cumulative counters, not rates. Host-network or unsupported cgroups may omit metrics. Host/container namespaces and mounts are OS-dependent.

Container history retains up to 100,000 rows globally and returns at most 601 averaged points. Stable full container IDs prevent collisions between similarly prefixed IDs. Development builds previously keyed Docker history by a 12-character prefix; those rows remain in SQLite and can be queried with that prefix through the API, while new full-ID views start new histories. Remote-agent container summaries are live metadata; their container history is not persisted separately in this release. Host/agent/container/alert histories all participate in retention and **Clear history**, preserving public configuration and credentials.

## Authenticated remote server

The default local mode needs no account. For remote access, configure a strong administrator password locally under **Settings → Remote access & authentication**, or bootstrap it through `NETPULSE_ADMIN_PASSWORD` and optional `NETPULSE_ADMIN_USER` in a protected service environment. Remove the bootstrap password from the environment after initial setup. New password hashes use PBKDF2-HMAC-SHA256 with a random salt and 600,000 iterations; development hashes remain verifiable. Login attempts are limited per TCP peer, with four concurrent password-verification workers. A proxy must also apply its own client-level login limits.

For built-in HTTPS, set both certificate and key paths:

```sh
NETPULSE_BIND=0.0.0.0:8750 \
NETPULSE_TLS_CERT=/path/to/fullchain.pem \
NETPULSE_TLS_KEY=/path/to/private-key.pem \
netpulse-server
```

Non-loopback binding refuses startup without enabled authentication and TLS. For an existing trusted TLS reverse proxy, explicitly set `NETPULSE_ALLOW_INSECURE_PROXY=1` and keep the backend bound to loopback or isolated by firewall. This flag marks the deployment as remote even on loopback: authentication cannot be disabled, cookies are Secure, and the browser must connect through HTTPS. Forwarded headers do not enable proxy trust automatically. Configure the proxy for WebSocket upgrades; it must protect both HTTP and agent ingest traffic. Allowed origins are exact trusted HTTP(S) origins, not a CORS or host-header bypass for default local mode.

Sessions use random tokens, server-side expiry and HttpOnly/SameSite=Strict cookies, plus Secure over HTTPS/proxy mode. Logout, session expiry/revocation and API-token revocation close active WebSockets after periodic two-second authorization checks, independently of host sampling interval (slow-client sends have a five-second timeout). Enabling auth also closes previously anonymous streams. Password/username changes atomically revoke other sessions and all personal API tokens, retaining the current browser session where possible; disabling authentication revokes credentials so they cannot return after re-enabling. API tokens are shown once, stored hashed, capped at 16 and can expire or be revoked. They are administrative credentials; use separate least-privilege agent tokens for ingest. Sensitive responses are sent with `Cache-Control: no-store`.

The single-administrator model is the access-control boundary for 0.3. Multi-user accounts, per-site roles, remote shell access, container management and external notification delivery are not implemented.

## Linux service examples

[`deploy/systemd/netpulse-server.service`](deploy/systemd/netpulse-server.service) and [`deploy/systemd/netpulse-agent.service`](deploy/systemd/netpulse-agent.service) are optional installation templates, not automatically installed or started. Build release binaries and copy them into `/opt/vynx-netpulse/bin`; put Web assets in `/opt/vynx-netpulse/web`. The server uses a dynamic unprivileged user and `/var/lib/vynx-netpulse` for state. Configure public settings in `/etc/vynx-netpulse/server.env` with root-only permissions when it contains a bootstrap password. The default listener remains loopback.

For the agent template, create `/etc/vynx-netpulse/agent.env` containing `NETPULSE_AGENT_SERVER`, `NETPULSE_AGENT_ID` and optional `NETPULSE_AGENT_INTERVAL`; put only the issued token in `/etc/vynx-netpulse/agent.token` (root-owned mode 0600). systemd `LoadCredential` provides a private readable copy to the dynamic service user. These templates do not grant Docker group membership or root permissions. For native TLS under systemd, provide readable certificate/key credentials through an override or a dedicated service account; never make the private key world-readable. On Windows, run the same agent binary with the environment variables/token file from a dedicated user or a user-created scheduled task.

## Connect telemetry sources

Open **Telemetry sources**. The UDP collector and all SNMP polling are **disabled by default**. Nothing is scanned or automatically contacted to discover equipment.

### Flow exporters

1. Set the collector's **Listen address** to an IP assigned to this computer and an unprivileged UDP port, for example `192.168.1.20:2055`. Use `127.0.0.1:2055` for a local exporter. IPv6 listeners use `[address]:port` notation.
2. Add each permitted router or switch using its actual sender IP and a descriptive name. Up to 32 explicit addresses are supported; there is no allow-all fallback.
3. Enable UDP collection and save. Check that the runtime state is **Listening**. A bind error is displayed instead of pretending collection has started.
4. Configure the authorized device to send NetFlow v5/v9, IPFIX or sFlow v5 to that collector address and port. Configure the host firewall to permit that UDP traffic only from the intended management network. Exporter configuration depends on the device and firmware.
5. Open **Flows**. Choose an exporter, endpoint IP, protocol, port and period. Click a path endpoint to filter it. Device details also link to the exported observations for that IP.

The HTTP dashboard defaults to loopback; remote binding requires authentication and a protected transport. Enabling a LAN **UDP** listener does not expose the Web server. Desktop uses its embedded core and can receive exports without starting a separate server.

UDP exporters are not authenticated or encrypted by this release. The sender allowlist is an IP filter, not proof of identity; use a trusted management network. Exporting the same traffic from several devices can produce overlapping observations. NetPulse does not claim that summing them yields unique whole-network consumption.

**Measurement semantics:**

- NetFlow/IPFIX byte and packet counters are stored **as reported**, without multiplying unknown or reported sampling factors. A missing sampling rate is shown explicitly. Application protocols are not guessed from port numbers.
- sFlow is a packet-sampling source. Sampled frame/packet bytes and their known sampling factor produce a separate **estimate**. These estimates are not added to flow-counter totals. Multiple descriptions of the same packet in one sFlow sample are counted once.
- Charts and comparisons use **collector receipt time**. Late delivery can shift observations between periods. A zero in an empty chart bucket means no exported observations were received there, not proof of zero link traffic. The previous period has the same duration; no percentage is invented when its reported-byte baseline is zero.
- Endpoint statistics show reported sent/received bytes separately from sampled estimates. Endpoints identify IP addresses, not a guaranteed unique physical device. Flow paths represent observed communications, not switch wiring.
- **Export page CSV** exports the currently displayed records; **JSON** exports the displayed analytics and record page. Each page contains at most 100 records through the API, 50 in the UI. Endpoint/path summaries show their top 20 and protocol summaries their top 32.

**Supported decoding boundary:** NetFlow v5 records; v9 and IPFIX data templates with standard IPv4/IPv6 endpoints, unsigned delta byte/packet counters, ports, protocol and interface indexes; IPFIX variable-length and enterprise fields are bounded and skipped when not interpreted. Total-counter-only or enterprise-only records are not treated as deltas. Options templates are identified but their metrics and sampling configuration are not applied to data records. Missing applicable templates and unsupported structures are counted, not replaced with fabricated values.

Templates are isolated by sender socket, protocol version and observation domain. The cache holds at most 64 sessions, 256 templates per session and 128 fields per template; templates expire after 30 minutes. Older template definitions cannot overwrite newer layouts, and records older than their applicable layout are skipped. A v9 uptime regression invalidates its templates conservatively. A recent-datagram cache suppresses duplicates within a bounded 120-second/1,024-entry window. The receiver accepts at most 2,048 decoded records per datagram and uses a bounded queue of 32 batches; overload/storage drops are visible in source status.

sFlow supports compact/expanded flow samples, raw Ethernet headers with up to two VLAN tags, IPv4/IPv6 headers with bounded extension traversal, and sampled IPv4/IPv6 records. Counter samples and other enterprise structures are skipped. Only normalized endpoints, ports and traffic metadata are stored. Packet header/payload bytes are discarded and the receive buffer is cleared after decoding; there is no payload capture or export.

### SNMPv3 router and switch interfaces

1. Configure a **read-only SNMPv3 authPriv** user on your authorized device. Prefer SHA-256 authentication with AES-128 privacy; SHA-1 is available for compatible older equipment. This release does not offer SNMPv1/v2c, noAuthNoPriv, MD5 or DES modes.
2. Add the literal device IP, UDP port, username, optional context and polling interval, then save the disabled profile. Up to 8 profiles are supported; polling intervals are 5–300 seconds.
3. Choose **Unlock credentials** and enter its two passphrases. Passphrases remain in process memory, are never stored in SQLite, and are never returned by the API. Restarting the application requires re-entry; **Forget credentials** stops that profile's polling until credentials are supplied again.
4. Choose **Discover interfaces**, select up to 16 interface indexes (or enter them explicitly), enable polling and save. Discovery is a bounded IF-MIB query, not a network scan. Unsaved profile edits must be saved before credential/discovery actions.
5. The first successful poll records counters. Rates require a second continuous reading with verified uptime and counter-discontinuity metadata. Missing Counter64 objects, resets, restarts and unavailable metadata produce unavailable rates, not spikes. The interface **History** action opens its stored measurements.

Grant the SNMP account access only to the necessary read-only subtrees:

| Object | OID |
| --- | --- |
| `sysUpTime.0` | `1.3.6.1.2.1.1.3.0` |
| `ifDescr` discovery fallback | `1.3.6.1.2.1.2.2.1.2` |
| `ifOperStatus` | `1.3.6.1.2.1.2.2.1.8` |
| `ifName`, `ifHCInOctets`, `ifHCOutOctets`, `ifHighSpeed`, `ifCounterDiscontinuityTime` | `1.3.6.1.2.1.31.1.1.1` (columns 1, 6, 10, 15, 19) |

SNMP measures the selected equipment interfaces; it does not attribute router-interface totals to client devices. No SET requests or arbitrary OIDs are exposed. Changing one profile or its credentials preserves unrelated pollers and the running flow collector. Collector counters reset only on collector reconfiguration or application restart.

### Existing installations and storage bounds

Stop the previous version and back up its SQLite database before upgrading. Schema 2 introduced telemetry tables in 0.2; 0.3 upgrades to schema 7 for infrastructure, agents, Docker and authentication, preserving existing preferences, custom device names and network history. Newer unknown schemas are rejected. Migration regression tests verify preservation of existing settings and samples.

The shared retention setting applies to telemetry, with additional hard limits of **200,000 flow records** and **200,000 router-interface samples**. High-volume collection can evict old rows before the requested retention duration. The Flows page shows retained counts and the oldest retained observation, and flags the row limit. Comparisons describe available observations, not guaranteed exporter/network coverage. Clear history removes flow/router measurements together with host traffic, diagnostics and events while preserving public source configuration and device names; pending pre-clear telemetry batches are discarded.

Collection and SNMP work run independently of host metrics. Flow analytics refresh every five seconds only while its page is active/visible; source status refreshes about every two seconds. The dashboard's host counters keep their approximately one-second cadence.

Protocol references: [NetFlow v9 (RFC 3954)](https://www.rfc-editor.org/rfc/rfc3954), [IPFIX (RFC 7011)](https://www.rfc-editor.org/rfc/rfc7011), [IF-MIB (RFC 2863)](https://www.rfc-editor.org/rfc/rfc2863), [sFlow v5](https://sflow.org/sflow_version_5.txt).

## Requirements

- Stable Rust, Cargo and a native C/C++ toolchain. The checked-in lockfile was validated with Rust 1.100.1.
- Node.js 22 or later and **pnpm 11.3.0**.
- Linux: `iproute2` and `iputils` for neighbor/route discovery and ping; `iw` for Wi-Fi details. The core does not require root.
- Windows: PowerShell and the built-in `ping` and `netsh` tools. Desktop builds also require Visual Studio C++ Build Tools and WebView2.

For Linux desktop builds, install Tauri's native WebKitGTK, GTK3, tray and build prerequisites. On Ubuntu 24.04:

```sh
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev \
  libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev patchelf
```

On Arch/CachyOS:

```sh
sudo pacman -S --needed base-devel pkgconf webkit2gtk-4.1 libayatana-appindicator librsvg patchelf
```

See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for other distributions and Windows setup.

## Start the Web application

Run all commands from the repository root:

```sh
pnpm install --frozen-lockfile
pnpm build
cargo run -p netpulse-server
```

Open **http://127.0.0.1:8750**. The server serves both the API and the built frontend. Its SQLite database is created at `data/netpulse.db`; no separate database service is needed.

For frontend development, keep `cargo run -p netpulse-server` running and start Vite in a second terminal:

```sh
pnpm dev
```

Open **http://127.0.0.1:5173**. Vite proxies `/api`, including WebSocket connections, to the local Rust server.

## Desktop development and builds

The desktop application uses the same frontend and core through a restricted Tauri IPC command:

```sh
pnpm install --frozen-lockfile
pnpm desktop dev
```

Create a native release bundle on the target operating system:

```sh
pnpm desktop build
```

Bundles are written under `target/release/bundle/`. Desktop data lives in Tauri's platform-specific local application data directory under `technology.vynx.netpulse`, independently of the server database. The tray provides **Show NetPulse** and **Quit**. Closing the main window exits the application. Notifications are opt-in in Settings.

To build a standalone server:

```sh
pnpm build
cargo build --release -p netpulse-server -p netpulse-agent
```

Distribute the server binary together with `apps/web/dist`, or set `NETPULSE_WEB_DIR` to the frontend asset directory.

## Configuration and local data

| Variable | Default | Purpose |
| --- | --- | --- |
| `NETPULSE_BIND` | `127.0.0.1:8750` | Default loopback listen address; remote mode requires authentication and TLS/proxy |
| `NETPULSE_DB` | `data/netpulse.db` | SQLite file; parent directories are created |
| `NETPULSE_WEB_DIR` | `apps/web/dist` | Compiled frontend assets |
| `RUST_LOG` | `netpulse=info` | Tracing filter |

Settings are stored in SQLite. Sampling is configurable from 1–60 seconds; retention from 1–90 days. Inventory and route information refresh about every 15 seconds. Traffic history queries return at most 601 aggregated points; diagnostic queries return at most 600 runs. Events and diagnostic records are additionally capped at 10,000 entries. Unnamed device observations expire with the selected retention period; custom names are preserved.

**Clear history** deletes traffic, diagnostics, events and telemetry measurements, while preserving device names and preferences. Collection continues, so new samples appear after clearing. Stop the application before backing up its database; while it runs, SQLite may also use `-wal` and `-shm` files.

## Measurement boundaries

- Counters and total bytes belong to the host's network interfaces, since the OS last reset them. They are not whole-network consumption or billing totals. Speeds use actual elapsed time and display Mbps; data quantities use binary units. The first sample and counter resets have unavailable rates. Session counters accumulate only observed, valid deltas.
- Device records are keyed by IP address and interface; one physical device may have several entries (for example IPv4 and IPv6). Counts describe observed neighbor entries, not a guaranteed unique hardware count. Device records come from the OS cache. `online` means the OS reports a reachable neighbor; `offline` means a failed neighbor entry; `unknown` includes stale or missing cache entries. Absence is not proof of an offline device. No subnet sweep, packet capture or manufacturer guess is performed. First/last seen refer to NetPulse observations, not historical connection timestamps from before installation. Hostnames, manufacturers and device types stay unavailable unless established.
- Diagnostics run only after the user supplies a target. They use the OS routing table, independently of the selected dashboard interface. A successful check describes that target at that time, not guaranteed global Internet health. DNS may resolve IPv4 or IPv6. HTTPS uses certificate validation and does not follow redirects. Some hosts block ICMP or reject HEAD requests; these are visible results, not application errors.
- Latency history stores individual diagnostic runs rather than repeating an old measurement every second. Jitter is the mean absolute difference between consecutive successful probe times. Windows `time<1ms` is represented by a 1 ms upper bound. Localized Windows ping output may provide reachability without a parseable latency; the latter remains unavailable.
- Linux Wi-Fi uses `iw ... link` without rescanning. Windows Wi-Fi uses `netsh wlan show interfaces`; unrecognized localized output is explicitly unavailable. Fields not supplied by the OS stay unavailable. An OS signal percentage is never converted into a fabricated dBm value. Wi-Fi information can lag selection by one inventory interval.
- Interface status on Linux follows the OS operational state. On Windows the local host adapter reports status as unknown when no verified operational-state source is present; traffic counters and addresses still work. Interface classification uses documented adapter naming conventions and is not device-type detection.
- The tracked uPlot patch falls back to English number formatting when WebKitGTK reports an invalid POSIX locale such as `C`. Graph data is aggregated for larger time ranges. Drag horizontally to zoom; double-click to reset. The live stream omits unchanged inventory/event lists. Tables are limited by the OS inventory collector to 4,096 observations per refresh; virtualization is not yet implemented for unusually large inventories.

## Security and self-hosting

The default server accepts only loopback hosts, enforces same-origin browser requests, limits request bodies, validates settings and diagnostic targets, uses parameterized SQL, and applies a Content Security Policy. Diagnostic processes receive argument arrays rather than shell strings. Desktop IPC is restricted to the main local window; no general shell or filesystem access is exposed to the frontend.

There are no automatic external connectivity checks. Diagnostics contact only the user-requested host and the local gateway. SNMP contacts only explicitly configured, enabled profiles with unlocked credentials; the flow collector only receives permitted exports. The application does not collect packet payloads or private message contents.

Remote HTTP binding (`NETPULSE_BIND` set to a non-loopback address) refuses to start unless authentication is enabled (either already configured in SQLite or via `NETPULSE_ADMIN_PASSWORD` / `NETPULSE_ADMIN_USER`) and TLS is configured (`NETPULSE_TLS_CERT` and `NETPULSE_TLS_KEY`, or explicit `NETPULSE_ALLOW_INSECURE_PROXY=1` behind a TLS-terminating reverse proxy). For personal remote access without exposing ports, an SSH tunnel also remains supported:

```sh
ssh -L 8750:127.0.0.1:8750 user@your-server
```

Then open `http://127.0.0.1:8750` locally. Do not disable authentication or expose NetPulse over unencrypted public HTTP.

## Checks

```sh
pnpm check
pnpm test
pnpm build
cargo fmt --all -- --check
cargo test --workspace --exclude netpulse-desktop
cargo build -p netpulse-server -p netpulse-agent
node scripts/smoke.mjs
node scripts/telemetry-smoke.mjs
node scripts/alerts-smoke.mjs
node scripts/agents-smoke.mjs
node scripts/docker-smoke.mjs
node scripts/auth-smoke.mjs
# Optional on Linux with Net-SNMP snmpd installed:
bash scripts/check-snmp.sh
cargo check -p netpulse-desktop
```

The telemetry tests cover bounded malformed input, per-session template isolation, stale template rejection, options-template reuse, duplicate suppression, sampling semantics and real UDP lifecycle. `telemetry-smoke.mjs` checks all four wire formats through the real collector/API and database restart. `check-snmp.sh` starts an isolated loopback Net-SNMP agent with public dummy test credentials and checks SHA-256/AES-128 discovery, Counter64 rates and history; it never changes system SNMP configuration. Net-SNMP is a test dependency, not an application runtime requirement.

The frontend regression test covers desktop initialization when stream patches arrive before the initial IPC snapshot. The Rust tests cover counter resets, target validation, ping parsing, retention/aggregation and destructive history clearing. The integration smoke check starts a real server with a temporary database and tests OS metrics, WebSocket delivery, API input/origin guards, localhost diagnostics, persistence across restart and preservation of preferences/device names during clearing. It never sweeps the network and removes its temporary data on exit. It selects an available loopback port.

GitHub Actions runs core tests, Web checks and integration smoke checks on Linux and Windows. Native Desktop checks build and launch the actual Tauri executable through WebKitGTK/WebView2 WebDriver, verify OS-backed CPU/RAM/interface IPC, rendered charts, Infrastructure and Settings, and retain screenshots and result JSON as `desktop-evidence-*` artifacts. Linux runs in Xvfb; Windows uses the runner's desktop session. These checks exercise hosted operating systems; they do not certify every physical device, graphics driver or firmware.

On the disposable Windows runner, an application-specific WebView2 policy temporarily enables loopback automation for the elevated CI account and is removed after the check. See [Microsoft's elevated-host override documentation](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/security#for-an-elevated-host-app-use-appropriate-override-flags).

The [installer workflow](.github/workflows/release.yml) builds DEB/AppImage and NSIS/MSI packages plus server/agent archives on every `main` push without publishing. A stable version tag runs the full checks again and publishes a GitHub Release only after both platforms pass and their installers and checksums are ready. Version metadata and the exact tag commit are checked before packaging.

Performance figures below are engineering targets, not benchmarks or guarantees: startup under 2 seconds, typical desktop RAM under 150 MB, idle core CPU under 1%, initial Web JavaScript under 150 KB gzip, and approximately one-second metric refresh.

## Repository and stack

```text
apps/web/                   Svelte 5 + TypeScript + Vite + Tailwind application
apps/desktop/src-tauri/      Tauri 2 embedded-core host, tray and notifications
crates/netpulse-common/     Shared Rust models and validation
crates/netpulse-core/       Metrics, inventory, authentication, agents and alerts
crates/netpulse-agent/      Standalone bounded push collector
crates/netpulse-docker/     Read-only local Docker Engine client
crates/netpulse-storage/    SQLx + SQLite persistence and retention
crates/netpulse-telemetry/  Flow decoders, bounded collector and SNMPv3 workers
crates/netpulse-server/     Tokio + Axum REST, WebSocket and static server
packages/api-client/        Typed Web and Tauri transport adapters
packages/ui/                Lazy uPlot charts and Cytoscape topology
scripts/smoke.mjs           Real-backend integration check
```

The core has no UI dependency. Desktop and server share the same Rust engine and SQLite implementation. The frontend chooses its transport at runtime; pages and business logic are not duplicated. PostgreSQL, payload inspection, multi-user roles and remote shell/container control are outside this release. Remote agents only send bounded monitoring data. The server has one administrator identity; authenticated sessions and personal API tokens have administrative API access. Agent tokens only authorize reports for their registered agent, not dashboard administration. Equipment-specific configuration still needs validation on the chosen hardware; protocol interoperability tests do not certify every vendor or firmware.

## Roadmap

| Version | Direction |
| --- | --- |
| 0.1 | Network Foundation: local metrics, inventory, diagnostics and history |
| 0.2 | Traffic Intelligence: SNMPv3, NetFlow/IPFIX/sFlow, endpoint analytics and flow visualization (implemented) |
| 0.3 | Infrastructure: agents, host/container monitoring, local alerts and authenticated remote access (implemented) |
| 0.4 | Advanced analytics: topology, Wi-Fi heatmaps, historical comparisons and reports |
| 0.5 | Intelligence: anomalies, correlation and optional local AI |
| 1.0 | Stable APIs, plugins, multi-site monitoring, signed updates and measured performance |

## License

[Apache License 2.0](LICENSE). Copyright © 2026 VYNX Technology. Third-party dependencies retain their respective licenses.
