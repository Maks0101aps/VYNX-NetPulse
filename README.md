# VYNX NetPulse

**Your network. Full visibility.**

All-in-One Network Intelligence Platform by **VYNX Technology**. Version **0.1.0 — Network Foundation** is a local-first Rust application with a shared Svelte interface for Linux, Windows and the browser. It has no account requirement, advertising, subscription or telemetry.

NetPulse measures the host on which its core runs. Monitor only infrastructure you own or are authorized to administer.

![NetPulse overview with network identifiers masked](assets/overview.png)

## What works

- Real interface counters, IPv4/IPv6 addresses, MAC addresses where available, bandwidth and session traffic.
- A live overview, traffic and diagnostic history, interface selection and CSV export.
- Passive device inventory from the operating system's neighbor cache, first/last observation, status changes, search, sorting, custom names and device details.
- Current Wi-Fi information provided by the OS; Ethernet and unavailable states are explicit.
- User-initiated DNS, four ICMP probes, gateway, TCP 443 and HTTPS HEAD checks, with timings, errors, average latency, jitter and packet loss.
- An interactive logical topology: the default route is confirmed by the OS; neighbor links are dashed and do not claim physical connectivity.
- SQLite persistence, bounded history queries, minute aggregation after 24 hours, retention settings and history clearing.
- Dark, light and system themes, English and Ukrainian, responsive navigation and keyboard-accessible details dialogs.
- A Tauri 2 application running its own embedded core, with native window controls, a tray menu and optional native notifications. It does not start an HTTP server.

Infrastructure, Security and advanced Alerts are marked as future modules. There are no production mock metrics. Missing information is shown as unavailable rather than estimated.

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
cargo build --release -p netpulse-server
```

Distribute the server binary together with `apps/web/dist`, or set `NETPULSE_WEB_DIR` to the frontend asset directory.

## Configuration and local data

| Variable | Default | Purpose |
| --- | --- | --- |
| `NETPULSE_BIND` | `127.0.0.1:8750` | Loopback listen address; non-loopback addresses are rejected |
| `NETPULSE_DB` | `data/netpulse.db` | SQLite file; parent directories are created |
| `NETPULSE_WEB_DIR` | `apps/web/dist` | Compiled frontend assets |
| `RUST_LOG` | `netpulse=info` | Tracing filter |

Settings are stored in SQLite. Sampling is configurable from 1–60 seconds; retention from 1–90 days. Inventory and route information refresh about every 15 seconds. Traffic history queries return at most 601 aggregated points; diagnostic queries return at most 600 runs. Events and diagnostic records are additionally capped at 10,000 entries. Unnamed device observations expire with the selected retention period; custom names are preserved.

**Clear history** deletes traffic, diagnostics and events, while preserving device names and preferences. Collection continues, so new samples appear after clearing. Stop the application before backing up its database; while it runs, SQLite may also use `-wal` and `-shm` files.

## Measurement boundaries

- Counters and total bytes belong to the host's network interfaces, since the OS last reset them. They are not whole-network consumption or billing totals. Speeds use actual elapsed time and display Mbps; data quantities use binary units. The first sample and counter resets have unavailable rates. Session counters accumulate only observed, valid deltas.
- Device records are keyed by IP address and interface; one physical device may have several entries (for example IPv4 and IPv6). Counts describe observed neighbor entries, not a guaranteed unique hardware count. Device records come from the OS cache. `online` means the OS reports a reachable neighbor; `offline` means a failed neighbor entry; `unknown` includes stale or missing cache entries. Absence is not proof of an offline device. No subnet sweep, packet capture or manufacturer guess is performed. First/last seen refer to NetPulse observations, not historical connection timestamps from before installation. Hostnames, manufacturers and device types stay unavailable unless established.
- Diagnostics run only after the user supplies a target. They use the OS routing table, independently of the selected dashboard interface. A successful check describes that target at that time, not guaranteed global Internet health. DNS may resolve IPv4 or IPv6. HTTPS uses certificate validation and does not follow redirects. Some hosts block ICMP or reject HEAD requests; these are visible results, not application errors.
- Latency history stores individual diagnostic runs rather than repeating an old measurement every second. Jitter is the mean absolute difference between consecutive successful probe times. Windows `time<1ms` is represented by a 1 ms upper bound. Localized Windows ping output may provide reachability without a parseable latency; the latter remains unavailable.
- Linux Wi-Fi uses `iw ... link` without rescanning. Windows Wi-Fi uses `netsh wlan show interfaces`; unrecognized localized output is explicitly unavailable. Fields not supplied by the OS stay unavailable. An OS signal percentage is never converted into a fabricated dBm value. Wi-Fi information can lag selection by one inventory interval.
- Interface status on Linux follows the OS operational state. On Windows 0.1.0 reports status as unknown when no verified operational-state source is present; traffic counters and addresses still work. Interface classification uses documented adapter naming conventions and is not device-type detection.
- The tracked uPlot patch falls back to English number formatting when WebKitGTK reports an invalid POSIX locale such as `C`. Graph data is aggregated for larger time ranges. Drag horizontally to zoom; double-click to reset. The live stream omits unchanged inventory/event lists. Tables are limited by the OS inventory collector to 4,096 observations per refresh; virtualization is not yet implemented for unusually large inventories.

## Security and self-hosting

The default server accepts only loopback hosts, enforces same-origin browser requests, limits request bodies, validates settings and diagnostic targets, uses parameterized SQL, and applies a Content Security Policy. Diagnostic processes receive argument arrays rather than shell strings. Desktop IPC is restricted to the main local window; no general shell or filesystem access is exposed to the frontend.

There are no background external connectivity checks. Diagnostics contact only the user-requested host and the local gateway. The application does not collect packet payloads or private message contents.

Remote HTTP binding is deliberately disabled in this release because built-in user authentication and TLS are not implemented. For a personal remote server, keep NetPulse bound to loopback and use an authenticated SSH tunnel:

```sh
ssh -L 8750:127.0.0.1:8750 user@your-server
```

Then open `http://127.0.0.1:8750` locally. Do not expose this release through an unauthenticated public reverse proxy.

## Checks

```sh
pnpm check
pnpm test
pnpm build
cargo fmt --all -- --check
cargo test -p netpulse-common -p netpulse-storage -p netpulse-core -p netpulse-server
cargo build -p netpulse-server
node scripts/smoke.mjs
cargo check -p netpulse-desktop
```

The frontend regression test covers desktop initialization when stream patches arrive before the initial IPC snapshot. The Rust tests cover counter resets, target validation, ping parsing, retention/aggregation and destructive history clearing. The integration smoke check starts a real server with a temporary database and tests OS metrics, WebSocket delivery, API input/origin guards, localhost diagnostics, persistence across restart and preservation of preferences/device names during clearing. It never sweeps the network and removes its temporary data on exit. It selects an available loopback port.

GitHub Actions runs core tests and Web checks on Linux and Windows, plus native desktop compilation with the appropriate system dependencies. Windows runtime behavior still needs validation on physical Windows hardware; Linux browser validation alone is not a Windows certification. Performance figures below are engineering targets, not benchmarks or guarantees: startup under 2 seconds, typical desktop RAM under 150 MB, idle core CPU under 1%, initial Web JavaScript under 150 KB gzip, and approximately one-second metric refresh.

## Repository and stack

```text
apps/web/                   Svelte 5 + TypeScript + Vite + Tailwind application
apps/desktop/src-tauri/      Tauri 2 embedded-core host, tray and notifications
crates/netpulse-common/     Shared Rust models and validation
crates/netpulse-core/       Metrics, OS adapters, inventory and diagnostics
crates/netpulse-storage/    SQLx + SQLite persistence and retention
crates/netpulse-server/     Tokio + Axum REST, WebSocket and static server
packages/api-client/        Typed Web and Tauri transport adapters
packages/ui/                Lazy uPlot charts and Cytoscape topology
scripts/smoke.mjs           Real-backend integration check
```

The core has no UI dependency. Desktop and server share the same Rust engine and SQLite implementation. The frontend chooses its transport at runtime; pages and business logic are not duplicated. PostgreSQL, remote agents and packet inspection are outside this release.

## Roadmap

| Version | Direction |
| --- | --- |
| 0.1 | Network Foundation: local metrics, inventory, diagnostics and history |
| 0.2 | Traffic Intelligence: authorized router integrations, SNMPv3, flow telemetry |
| 0.3 | Infrastructure: lightweight agent, servers, containers, alerts and authenticated remote access |
| 0.4 | Advanced analytics: topology, Wi-Fi heatmaps, historical comparisons and reports |
| 0.5 | Intelligence: anomalies, correlation and optional local AI |
| 1.0 | Stable APIs, plugins, multi-site monitoring, signed updates and measured performance |

## License

[Apache License 2.0](LICENSE). Copyright © 2026 VYNX Technology. Third-party dependencies retain their respective licenses.
