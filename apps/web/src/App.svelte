<script lang="ts">
  import { onMount } from "svelte";
  import {
    Activity,
    Share2,
    SlidersHorizontal,
    LayoutDashboard,
    Network,
    ArrowDownLeft,
    ArrowUpRight,
    Wifi,
    GitBranch,
    Terminal,
    Server,
    Shield,
    Bell,
    Settings as SettingsIcon,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    Sun,
    Moon,
    Search,
    RefreshCw,
    Download,
    X,
    Check,
    CircleHelp,
    Radio,
    ExternalLink,
    Monitor,
    Clock,
    Database,
    Cable,
    Menu,
    LogOut,
  } from "lucide-svelte";
  import {
    request,
    subscribe,
    setUnauthorizedHandler,
    desktop,
    defaultSettings,
    type AuthStatus,
    type Snapshot,
    type Settings,
    type Sample,
    type Device,
    type Diagnostic,
  } from "@netpulse/api-client";
  import { uk } from "./i18n";
  import { version as VERSION } from "../../../package.json";
  import { modalFocus } from "./modal-focus";
  import Login from "./Login.svelte";
  import RemoteAuth from "./RemoteAuth.svelte";
  let page = $state("Overview");
  let collapsed = $state(false);
  let mobileMenu = $state(false);
  let connected = $state(false);
  let loaded = $state(false);
  let authChecked = $state(desktop);
  let authRequired = $state(false);
  let authStatus = $state<AuthStatus | null>(null);
  let stopStream: (() => void) | undefined;
  let snapshot = $state<Snapshot | null>(null);
  let settings = $state<Settings>({ ...defaultSettings });
  let samples = $state<Sample[]>([]);
  let diagnosticSamples = $state<Sample[]>([]);
  let error = $state("");
  let toast = $state("");
  let busy = $state(false);
  let diagnosticBusy = $state(false);
  let target = $state("");
  let diagnostic = $state<Diagnostic | null>(null);
  let search = $state("");
  let filter = $state("all");
  let sort = $state("name");
  let selectedDevice = $state<Device | null>(null);
  let customName = $state("");
  let showEvents = $state(false);
  let confirmClear = $state(false);
  let range = $state(3600);
  let Chart = $state<any>(null);
  let Topology = $state<any>(null);
  let FlowPage = $state<any>(null);
  let SourcesPage = $state<any>(null);
  let InfrastructurePage = $state<any>(null);
  let AlertsPage = $state<any>(null);
  let flowEndpoint = $state("");
  let toastTimer: ReturnType<typeof setTimeout>;
  let historyGeneration = 0;
  const t = (s: string) => (settings.language === "uk" ? (uk[s] ?? s) : s);
  const nav = [
    { name: "Overview", icon: LayoutDashboard },
    { name: "Devices", icon: Network },
    { name: "Traffic", icon: Activity },
    { name: "Flows", icon: Share2 },
    { name: "Wireless", icon: Wifi },
    { name: "Topology", icon: GitBranch },
    { name: "Diagnostics", icon: Terminal },
  ];
  const future = [{ name: "Security", icon: Shield }];
  let active = $derived(
    settings.interface
      ? snapshot?.interfaces.find((i) => i.name === settings.interface)
      : (snapshot?.interfaces.find(
          (i) => i.name === snapshot?.gateway_interface,
        ) ??
          snapshot?.interfaces.find((i) => i.kind !== "loopback") ??
          snapshot?.interfaces[0]),
  );
  let activeName = $derived(active?.name);
  let devices = $derived(
    (snapshot?.devices ?? []).filter(
      (d) => !activeName || d.interface === activeName,
    ),
  );
  let filtered = $derived(
    devices
      .filter(
        (d) =>
          [d.name, d.ip, d.mac, d.interface].some((v) =>
            v?.toLowerCase().includes(search.toLowerCase()),
          ) &&
          (filter === "all" || d.status === filter),
      )
      .sort((a, b) =>
        sort === "last"
          ? b.last_seen - a.last_seen
          : sort === "ip"
            ? a.ip.localeCompare(b.ip, undefined, { numeric: true })
            : (a.name ?? a.ip).localeCompare(b.name ?? b.ip),
      ),
  );
  let effectiveLight = $state(false);
  const bytes = (v: number | undefined) => {
    if (v == null) return t("Unavailable");
    const i = v > 0 ? Math.min(4, Math.floor(Math.log(v) / Math.log(1024))) : 0;
    return `${(v / 1024 ** i).toFixed(i ? 2 : 0)} ${["B", "KiB", "MiB", "GiB", "TiB"][i]}`;
  };
  const rate = (v: number | null | undefined) =>
    v == null ? "—" : ((v * 8) / 1e6).toFixed(2);
  const number = (v: number | null | undefined, unit = "") =>
    v == null ? t("Unavailable") : `${v.toFixed(1)}${unit}`;
  const date = (v: number | undefined) =>
    v
      ? new Date(v * 1000).toLocaleString(
          settings.language === "uk" ? "uk-UA" : "en-GB",
        )
      : t("Unavailable");
  const uptime = (v: number) =>
    `${Math.floor(v / 3600)}h ${Math.floor((v % 3600) / 60)}m ${v % 60}s`;
  function notify(s: string) {
    toast = t(s);
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toast = ""), 4000);
  }
  async function action(fn: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = "";
    try {
      await fn();
    } catch (e) {
      error = String(e instanceof Error ? e.message : e);
    } finally {
      busy = false;
    }
  }
  async function load() {
    await action(async () => {
      [snapshot, settings] = await Promise.all([
        request<Snapshot>("snapshot"),
        request<Settings>("settings"),
      ]);
      diagnostic = snapshot.diagnostic;
      loaded = true;
      connected = true;
    });
  }
  async function loadHistory(name: string, seconds: number) {
    const generation = ++historyGeneration;
    try {
      const [history, probes] = await Promise.all([
        request<Sample[]>("history", { interface: name, seconds }),
        request<Diagnostic[]>("diagnostic_history", {
          interface: name,
          seconds,
        }),
      ]);
      if (generation === historyGeneration) {
        samples = history;
        diagnosticSamples = probes.map((d) => ({
          timestamp: d.timestamp,
          interface: "OS routing",
          download: null,
          upload: null,
          latency: d.latency,
          packet_loss: d.packet_loss,
          received: 0,
          transmitted: 0,
        }));
      }
    } catch (e) {
      if (generation === historyGeneration)
        error = String(e instanceof Error ? e.message : e);
    }
  }
  async function persist() {
    await request("save_settings", settings);
  }
  async function changeInterface(value: string) {
    settings = { ...settings, interface: value || null };
    await action(async () => {
      await persist();
      snapshot = await request("snapshot");
    });
  }
  function selectDevice(d: Device) {
    selectedDevice = d;
    customName = d.name ?? "";
  }
  function navigate(name: string) {
    if (page !== name) window.scrollTo({ top: 0 });
    page = name;
    mobileMenu = false;
  }
  function exportCsv() {
    const csv =
      "timestamp,interface,download_bytes_per_second,upload_bytes_per_second,received_bytes,transmitted_bytes\n" +
      samples
        .map((s) =>
          [
            new Date(s.timestamp * 1000).toISOString(),
            `"${s.interface.replaceAll('"', '""')}"`,
            s.download ?? "",
            s.upload ?? "",
            s.received,
            s.transmitted,
          ].join(","),
        )
        .join("\n");
    const url = URL.createObjectURL(new Blob([csv], { type: "text/csv" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = "netpulse-traffic.csv";
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  function startLiveStream() {
    if (stopStream) return;
    stopStream = subscribe(
      (s) => {
        if (snapshot) {
          for (const key of ["devices", "events", "limitations"] as const) {
            if (JSON.stringify(s[key]) === JSON.stringify(snapshot[key]))
              (s[key] as unknown) = snapshot[key];
          }
        }
        snapshot = s;
        loaded = true;
        if (s.diagnostic && diagnostic?.timestamp !== s.diagnostic.timestamp) {
          diagnostic = s.diagnostic;
          void loadHistory(activeName ?? "", range);
        }
        if (!s.diagnostic && diagnostic) {
          diagnostic = null;
          diagnosticSamples = [];
          ++historyGeneration;
        }
        const i = s.interfaces.find((i) => i.name === activeName);
        if (i) {
          const bucket = Math.max(1, Math.floor(range / 600));
          const stamp = Math.floor(s.timestamp / bucket) * bucket;
          const point: Sample = {
            timestamp: stamp,
            interface: i.name,
            download: i.download,
            upload: i.upload,
            received: i.received,
            transmitted: i.transmitted,
            latency: null,
            packet_loss: null,
          };
          const previous = samples.at(-1);
          if (
            previous &&
            Math.floor(previous.timestamp / bucket) * bucket === stamp
          ) {
            samples = [...samples.slice(0, -1), point];
          } else
            samples = [
              ...samples.filter((p) => p.timestamp >= s.timestamp - range),
              point,
            ].slice(-601);
        }
      },
      (v) => (connected = v),
    );
  }
  async function initializeSession() {
    if (!desktop) {
      try {
        const st = await request<AuthStatus>("auth_status");
        authStatus = st;
        authChecked = true;
        if (st.auth_enabled && !st.authenticated) {
          authRequired = true;
          stopStream?.();
          stopStream = undefined;
          connected = false;
          return;
        }
        authRequired = false;
      } catch {
        authChecked = true;
      }
    }
    await load();
    if (!authRequired) startLiveStream();
  }
  onMount(() => {
    setUnauthorizedHandler(() => {
      authRequired = true;
      connected = false;
      stopStream?.();
      stopStream = undefined;
    });
    const reportError = (event: ErrorEvent) => {
      error = event.message || "Unexpected interface error";
    };
    const reportRejection = (event: PromiseRejectionEvent) => {
      error = String(event.reason?.message ?? event.reason);
    };
    window.addEventListener("error", reportError);
    window.addEventListener("unhandledrejection", reportRejection);
    void initializeSession();
    const media = matchMedia("(prefers-color-scheme: light)");
    const theme = () =>
      (effectiveLight =
        settings.theme === "light" ||
        (settings.theme === "system" && media.matches));
    theme();
    media.addEventListener("change", theme);
    return () => {
      setUnauthorizedHandler(undefined);
      window.removeEventListener("error", reportError);
      window.removeEventListener("unhandledrejection", reportRejection);
      stopStream?.();
      stopStream = undefined;
      clearTimeout(toastTimer);
      media.removeEventListener("change", theme);
    };
  });
  $effect(() => {
    if (page === "Alerts" && !AlertsPage)
      void import("./Alerts.svelte").then((m) => (AlertsPage = m.default));
    document.documentElement.dataset.theme = settings.theme;
    document.documentElement.lang = settings.language;
    effectiveLight =
      settings.theme === "light" ||
      (settings.theme === "system" &&
        matchMedia("(prefers-color-scheme: light)").matches);
  });
  $effect(() => {
    if (activeName && loaded) {
      samples = [];
      void loadHistory(activeName, range);
    }
  });
  $effect(() => {
    if (page === "Flows" && !FlowPage)
      void import("./telemetry/Flows.svelte").then(
        (m) => (FlowPage = m.default),
      );
    if (page === "Sources" && !SourcesPage)
      void import("./telemetry/Sources.svelte").then(
        (m) => (SourcesPage = m.default),
      );
    if (page === "Infrastructure" && !InfrastructurePage)
      void import("./Infrastructure.svelte").then(
        (m) => (InfrastructurePage = m.default),
      );
    if (["Overview", "Traffic"].includes(page) && !Chart)
      void import("@netpulse/ui/Chart.svelte").then((m) => (Chart = m.default));
    if (page === "Topology" && !Topology)
      void import("@netpulse/ui/Topology.svelte").then(
        (m) => (Topology = m.default),
      );
  });
</script>

<svelte:head><title>{t(page)} · VYNX NetPulse</title></svelte:head>
{#if !authChecked}
  <div class="empty-state">{t("Loading…")}</div>
{:else if authRequired}
  <Login
    language={settings.language}
    onLanguageChange={(lang) => (settings = { ...settings, language: lang })}
    onSuccess={() => {
      authRequired = false;
      void initializeSession();
    }}
  />
{:else}
  <div class:sidebar-collapsed={collapsed} class="shell">
    <aside class:mobile-open={mobileMenu}>
      <a
        class="brand"
        href="/"
        onclick={(e) => {
          e.preventDefault();
          navigate("Overview");
        }}
        aria-label="VYNX NetPulse overview"
      >
        <span class="brand-mark">
          <Activity size={23} strokeWidth={2.5} />
        </span>{#if !collapsed}<span class="brand-type">
            VYNX <strong>NetPulse</strong><small>NETWORK INTELLIGENCE</small>
          </span>{/if}
      </a>
      {#if !collapsed}<div class="workspace">
          <span class="workspace-icon"><Monitor size={16} /></span><span>
            {t("Local workspace")}<small>{t("Traffic intelligence")}</small>
          </span><ChevronDown size={14} />
        </div>{/if}
      <div class="nav-caption">{collapsed ? "···" : t("MONITOR")}</div>
      <nav aria-label="Main navigation">
        {#each nav as item}<button
            class:active={page === item.name}
            onclick={() => navigate(item.name)}
            title={t(item.name)}
          >
            <item.icon size={18} />{#if !collapsed}<span>
                {t(item.name)}
              </span>{#if page === item.name}<span class="nav-active-indicator"
                ></span>{/if}{/if}
          </button>{/each}
      </nav>
      <div class="nav-caption">{collapsed ? "···" : t("MANAGE")}</div>
      <nav aria-label="Management">
        <button
          class:active={page === "Alerts"}
          onclick={() => navigate("Alerts")}
          title={t("Alerts")}
        >
          <Bell size={18} />{#if !collapsed}<span>{t("Alerts")}</span>{/if}
        </button>
        <button
          class:active={page === "Infrastructure"}
          onclick={() => navigate("Infrastructure")}
          title={t("Infrastructure")}
        >
          <Server size={18} />{#if !collapsed}<span>
              {t("Infrastructure")}
            </span>{/if}
        </button>
        <button
          class:active={page === "Sources"}
          onclick={() => navigate("Sources")}
          title={t("Telemetry sources")}
        >
          <SlidersHorizontal size={18} />{#if !collapsed}<span>
              {t("Telemetry sources")}
            </span>{/if}
        </button>
        {#each future as item}<button disabled title={t("Soon")}>
            <item.icon size={18} />{#if !collapsed}<span>
                {t(item.name)}
              </span><small class="soon">{t("Soon")}</small>{/if}
          </button>{/each}<button
          class:active={page === "Settings"}
          onclick={() => navigate("Settings")}
          title={t("Settings")}
        >
          <SettingsIcon size={18} />{#if !collapsed}<span>
              {t("Settings")}
            </span>{/if}
        </button>
      </nav>
      <div class="sidebar-bottom">
        {#if !collapsed}<div class="local-note">
            <Shield size={16} />
            <div>
              {t("Local-first. Private by design.")}<small>
                VYNX Technology
              </small>
            </div>
          </div>{/if}
        <div class="connection">
          <span class:online={connected} class="status-dot"
          ></span>{#if !collapsed}<span>
              {t(connected ? "Connected to core" : "Core disconnected")}<small>
                v{VERSION}
              </small>
            </span>{/if}<button
            class="icon-button collapse"
            onclick={() => (collapsed = !collapsed)}
            aria-label={t(collapsed ? "Expand sidebar" : "Collapse sidebar")}
          >
            {#if collapsed}<ChevronRight size={16} />{:else}<ChevronLeft
                size={16}
              />{/if}
          </button>
        </div>
      </div>
    </aside>
    {#if mobileMenu}<button
        class="mobile-overlay"
        onclick={() => (mobileMenu = false)}
        aria-label={t("Close")}
      ></button>{/if}
    <div class="main-shell">
      <header>
        <div class="breadcrumb">
          <button
            class="icon-button mobile-toggle"
            onclick={() => (mobileMenu = !mobileMenu)}
            aria-label="Menu"
          >
            <Menu size={20} />
          </button><span>{t("Workspace")}</span><ChevronRight
            size={13}
          /><strong>
            {t(page)}
          </strong>
        </div>
        <div class="header-actions">
          <span class:disconnected={!connected} class="monitor-status">
            <span class:online={connected} class="status-dot"></span>{t(
              connected ? "Live monitoring" : "Connecting",
            )}
          </span>
          <div class="header-divider"></div>
          <button
            class="icon-button"
            onclick={() => (showEvents = true)}
            aria-label={t("Notifications")}
          >
            <Bell size={18} />{#if snapshot?.events.length}<span
                class="notification-dot"
              ></span>{/if}
          </button><button
            class="icon-button"
            onclick={() =>
              action(async () => {
                settings = {
                  ...settings,
                  theme: effectiveLight ? "dark" : "light",
                };
                await persist();
              })}
            aria-label={t("Toggle theme")}
          >
            {#if effectiveLight}<Moon size={18} />{:else}<Sun size={18} />{/if}
          </button>{#if !desktop && authStatus?.auth_enabled && authStatus?.authenticated}<button
              class="icon-button"
              title={t("Sign out")}
              aria-label={t("Sign out")}
              onclick={async () => {
                await request("auth_logout");
                authRequired = true;
                connected = false;
                stopStream?.();
                stopStream = undefined;
              }}
            >
              <LogOut size={18} />
            </button>{/if}<span class="avatar">VX</span>
        </div>
      </header>
      <main>
        {#if error}<div class="error-banner" role="alert">
            <CircleHelp size={17} /><span>{error}</span><button
              class="icon-button"
              onclick={() => (error = "")}
              aria-label={t("Close")}
            >
              <X size={16} />
            </button>
          </div>{/if}
        <div class="page-heading">
          <div>
            <div class="eyebrow">
              VYNX NETPULSE <span>/</span>
              {t("Traffic intelligence")}
            </div>
            <h1>
              {t(
                {
                  Overview: "Network overview",
                  Devices: "Device inventory",
                  Traffic: "Traffic analytics",
                  Wireless: "Wireless connection",
                  Topology: "Network topology",
                  Diagnostics: "Network diagnostics",
                  Flows: "Network flows",
                  Sources: "Telemetry sources",
                  Infrastructure: "Host infrastructure",
                  Alerts: "Alert rules and history",
                }[page] ?? page,
              )}
            </h1>
            <p>
              {t(
                {
                  Overview: "Your network. Full visibility.",
                  Devices:
                    "Peers observed by your operating system. No active subnet scans.",
                  Traffic:
                    "Local host interface counters. Open Network flows for exporter-based device analytics.",
                  Wireless:
                    "Only values reported by the operating system are displayed.",
                  Topology:
                    "Logical relationships from the OS, not a physical wiring map.",
                  Diagnostics:
                    "Run bounded checks against a host you own or are authorized to test.",
                  Settings: "Preferences are stored locally in SQLite.",
                  Flows: "Real observations from authorized network exporters.",
                  Sources:
                    "Connect routers and switches without changing the local-first core.",
                }[page] ?? "",
              )}
            </p>
          </div>
          {#if !["Settings", "Flows", "Sources", "Infrastructure", "Alerts"].includes(page)}<label
              class="interface-select"
            >
              <Cable size={15} /><select
                aria-label={t("Network interface")}
                value={settings.interface ?? ""}
                onchange={(e) => changeInterface(e.currentTarget.value)}
              >
                <option value="">
                  {t("Automatic interface")}{active ? ` · ${active.name}` : ""}
                </option>{#each snapshot?.interfaces ?? [] as i}<option
                    value={i.name}
                  >
                    {i.name}
                  </option>{/each}
              </select><ChevronDown size={14} />
            </label>{/if}
        </div>
        {#if !loaded}<div class="empty-state core-empty">
            <span class="empty-icon"><Activity size={30} /></span>
            <h2>{t("Core unavailable")}</h2>
            <p>
              {t("Start the NetPulse server to collect real network data.")}
            </p>
            <code>cargo run -p netpulse-server</code><button
              class="button"
              disabled={busy}
              onclick={load}
            >
              <RefreshCw size={15} />{t("Retry connection")}
            </button>
          </div>
        {:else}
          {#if snapshot?.limitations.length}<details class="limitations">
              <summary>
                {t("Permission or platform limitations")} ({snapshot.limitations
                  .length})
              </summary>{#each snapshot.limitations as limitation}<p>
                  {limitation}
                </p>{/each}
            </details>{/if}
          {#if page === "Alerts"}
            {#if AlertsPage}<AlertsPage
                language={settings.language}
              />{:else}<div class="empty-state">
                {t("Loading…")}
              </div>{/if}
          {:else if page === "Infrastructure"}
            {#if InfrastructurePage}<InfrastructurePage
                language={settings.language}
                light={effectiveLight}
              />{:else}<div class="empty-state">{t("Loading…")}</div>{/if}
          {:else if page === "Flows"}
            {#if FlowPage}<FlowPage
                language={settings.language}
                light={effectiveLight}
                initialEndpoint={flowEndpoint}
                onSources={() => navigate("Sources")}
              />{:else}<div class="empty-state">{t("Loading…")}</div>{/if}
          {:else if page === "Sources"}
            {#if SourcesPage}<SourcesPage
                language={settings.language}
                light={effectiveLight}
                onFlows={() => navigate("Flows")}
              />{:else}<div class="empty-state">{t("Loading…")}</div>{/if}
          {:else if page === "Overview" || page === "Traffic"}
            {#if page === "Overview"}<div class="network-status-strip">
                <span>
                  <span
                    class:online={active?.status === "online"}
                    class="status-dot"
                  ></span>{t("Network status")}:
                  <strong>{t(active?.status ?? "Unavailable")}</strong>
                </span><span>
                  {t("Packet loss")}:
                  <strong>{number(diagnostic?.packet_loss, "%")}</strong>
                </span><span>
                  {t("Monitoring uptime")}:
                  <strong>{uptime(snapshot?.uptime_secs ?? 0)}</strong>
                </span>
              </div>{/if}
            <div class="metric-grid">
              <div class="metric">
                <div class="metric-label">
                  {t("Download")}<ArrowDownLeft size={17} class="green" />
                </div>
                <div class="metric-value">
                  {rate(active?.download)} <small>Mbps</small>
                </div>
                <div class="metric-foot">
                  <span class="small-line green"></span>{active?.name ??
                    t("Unavailable")}
                </div>
              </div>
              <div class="metric">
                <div class="metric-label">
                  {t("Upload")}<ArrowUpRight size={17} class="blue" />
                </div>
                <div class="metric-value">
                  {rate(active?.upload)} <small>Mbps</small>
                </div>
                <div class="metric-foot">
                  <span class="small-line blue"></span>{active?.name ??
                    t("Unavailable")}
                </div>
              </div>
              <div class="metric">
                <div class="metric-label">
                  {t("Known devices")}<Network size={16} />
                </div>
                <div class="metric-value">
                  {devices.length}<small class="metric-subvalue">
                    / {devices.filter((d) => d.status === "online").length}
                    {t("online")}
                  </small>
                </div>
                <div class="metric-foot">{t("Neighbor cache entries")}</div>
              </div>
              <div class="metric">
                <div class="metric-label">
                  {t("Latency")}<Radio size={17} />
                </div>
                <div class="metric-value">
                  {diagnostic?.latency?.toFixed(1) ?? "—"} <small>ms</small>
                </div>
                <div class="metric-foot">
                  {diagnostic
                    ? `${diagnostic.target} · ${new Date(diagnostic.timestamp * 1000).toLocaleTimeString()}`
                    : t("Not checked")}
                </div>
              </div>
            </div>
            <section class="panel traffic-panel">
              <div class="panel-header">
                <div>
                  <h2>{t("Interface traffic")}</h2>
                  <p>{t("Live bandwidth across the selected interface")}</p>
                </div>
                <div class="chart-actions">
                  <div class="legend">
                    <span class="legend-dot green-bg"></span>{t(
                      "Download",
                    )}<span class="legend-dot blue-bg"></span>{t("Upload")}
                  </div>
                  <select
                    class="range-select"
                    aria-label="Time range"
                    bind:value={range}
                  >
                    <option value={300}>{t("Last 5 minutes")}</option><option
                      value={3600}
                    >
                      {t("Last hour")}
                    </option><option value={86400}>
                      {t("Last 24 hours")}
                    </option><option value={604800}>{t("Last 7 days")}</option>
                  </select>{#if page === "Traffic"}<button
                      class="icon-button"
                      onclick={exportCsv}
                      aria-label={t("Export CSV")}
                      title={t("Export CSV")}
                    >
                      <Download size={16} />
                    </button>{/if}
                </div>
              </div>
              {#if Chart}{#key effectiveLight}<Chart
                    {samples}
                    light={effectiveLight}
                    empty={t("Waiting for measurements")}
                  />{/key}{:else}<div class="loading-chart">
                  {t("Loading…")}
                </div>{/if}
              <div class="chart-footer">
                <span>
                  <span class:online={connected} class="status-dot"></span>{t(
                    "Updated",
                  )}
                  {snapshot?.timestamp
                    ? new Date(snapshot.timestamp * 1000).toLocaleTimeString()
                    : "—"}
                </span><span>
                  Mbps · {active?.name ?? "—"} · {settings.interval_secs}s
                </span>
              </div>
            </section>
            <div class="totals-strip">
              <div>
                <span>{t("Total received")}</span><strong>
                  {bytes(active?.received)}
                </strong>
              </div>
              <div>
                <span>{t("Total transmitted")}</span><strong>
                  {bytes(active?.transmitted)}
                </strong>
              </div>
              <div>
                <span>{t("Session received")}</span><strong>
                  {bytes(active?.session_received)}
                </strong>
              </div>
              <div>
                <span>{t("Session transmitted")}</span><strong>
                  {bytes(active?.session_transmitted)}
                </strong>
              </div>
            </div>
            {#if page === "Overview"}
              <div class="two-column">
                <section class="panel">
                  <div class="panel-header">
                    <h2>{t("Network interface")}</h2>
                    <Cable size={17} class="muted" />
                  </div>
                  <div class="interface-card">
                    <span class="interface-icon"><Monitor size={22} /></span>
                    <div>
                      <strong>
                        {active?.name ?? t("No interface available")}
                      </strong><small>{active?.kind ?? t("Unavailable")}</small>
                    </div>
                    <span class="badge" class:ok={active?.status === "online"}>
                      {t(active?.status ?? "Unavailable")}
                    </span>
                  </div>
                  <dl class="detail-list">
                    <div>
                      <dt>{t("Addresses")}</dt>
                      <dd>
                        {active?.addresses.join(", ") || t("Unavailable")}
                      </dd>
                    </div>
                    <div>
                      <dt>{t("MAC address")}</dt>
                      <dd>{active?.mac ?? t("Unavailable")}</dd>
                    </div>
                    <div>
                      <dt>{t("Default gateway")}</dt>
                      <dd>{snapshot?.gateway ?? t("Unavailable")}</dd>
                    </div>
                    <div>
                      <dt>{t("Internet connectivity")}</dt>
                      <dd>
                        {diagnostic
                          ? `${t("Last target result")}: ${diagnostic.checks.find((c) => c.name.startsWith("TCP"))?.status ?? "—"}`
                          : t("Not checked")}
                      </dd>
                    </div>
                    <div>
                      <dt>{t("Monitoring uptime")}</dt>
                      <dd>{uptime(snapshot?.uptime_secs ?? 0)}</dd>
                    </div>
                  </dl>
                </section>
                <section class="panel">
                  <div class="panel-header">
                    <h2>{t("Recent events")}</h2>
                    <button
                      class="icon-button"
                      onclick={() => (showEvents = true)}
                      aria-label={t("Events")}
                    >
                      <ExternalLink size={15} />
                    </button>
                  </div>
                  <div class="event-list">
                    {#each snapshot?.events.slice(0, 4) ?? [] as event}<div
                        class="event"
                      >
                        <span class="event-icon"><Activity size={15} /></span>
                        <div>
                          <strong>{event.message}</strong><small>
                            {date(event.timestamp)}
                          </small>
                        </div>
                      </div>{:else}<div class="compact-empty">
                        <Clock size={22} /><span>{t("No events yet")}</span>
                      </div>{/each}
                  </div>
                </section>
              </div>
              <section class="panel">
                <div class="panel-header">
                  <div>
                    <h2>{t("Latency history")}</h2>
                    <p>
                      {t("Explicit diagnostic measurements")} · {t(
                        "Checks use OS routing",
                      )}
                    </p>
                  </div>
                  <button
                    class="text-button"
                    onclick={() => navigate("Diagnostics")}
                  >
                    {t("Run diagnostics")}<ChevronRight size={14} />
                  </button>
                </div>
                {#if Chart}<Chart
                    samples={diagnosticSamples}
                    latency
                    light={effectiveLight}
                    empty={t("Run a diagnostic to record latency")}
                  />{/if}
              </section>
              <section class="panel device-summary">
                <div class="panel-header">
                  <h2>
                    {t("Device summary")}<span class="count">
                      {devices.length}
                    </span>
                  </h2>
                  <button
                    class="text-button"
                    onclick={() => navigate("Devices")}
                  >
                    {t("View all devices")}<ChevronRight size={14} />
                  </button>
                </div>
                {#if devices.length}<div class="table-scroll">
                    <table>
                      <thead>
                        <tr>
                          <th>{t("Name")}</th><th>{t("IP address")}</th><th>
                            {t("MAC address")}
                          </th><th>{t("Status")}</th><th>{t("Last seen")}</th>
                        </tr>
                      </thead><tbody>
                        {#each devices.slice(0, 5) as d}<tr>
                            <td>
                              <button
                                class="device-name"
                                onclick={() => selectDevice(d)}
                              >
                                <Monitor size={16} />{d.name ?? d.ip}
                              </button>
                            </td><td class="mono">{d.ip}</td><td
                              class="mono muted"
                            >
                              {d.mac ?? "—"}
                            </td><td>
                              <span
                                class="badge"
                                class:ok={d.status === "online"}
                              >
                                {t(d.status)}
                              </span>
                            </td><td class="muted">{date(d.last_seen)}</td>
                          </tr>{/each}
                      </tbody>
                    </table>
                  </div>{:else}<div class="compact-empty">
                    <Network size={22} /><span>
                      {t("No devices observed")}
                    </span><button
                      class="text-button"
                      disabled={busy}
                      onclick={() =>
                        action(async () => {
                          await request("refresh");
                          snapshot = await request("snapshot");
                        })}
                    >
                      {t("Refresh devices")}
                    </button>
                  </div>{/if}
              </section>
            {:else}<section class="panel">
                <div class="panel-header">
                  <div>
                    <h2>{t("Latency history")}</h2>
                    <p>
                      {t("Explicit diagnostic measurements")} · {t(
                        "Checks use OS routing",
                      )}
                    </p>
                  </div>
                  <button
                    class="text-button"
                    onclick={() => navigate("Diagnostics")}
                  >
                    {t("Run diagnostics")}<ChevronRight size={14} />
                  </button>
                </div>
                {#if Chart}<Chart
                    samples={diagnosticSamples}
                    latency
                    light={effectiveLight}
                    empty={t("Run a diagnostic to record latency")}
                  />{/if}
              </section>{/if}
          {:else if page === "Devices"}
            <section class="panel">
              <div class="table-toolbar">
                <label class="search-box">
                  <Search size={17} /><input
                    bind:value={search}
                    placeholder={t("Search devices…")}
                  />
                </label><select aria-label="Filter status" bind:value={filter}>
                  <option value="all">
                    {t("All statuses")}
                  </option>{#each ["online", "offline", "unknown"] as s}<option
                      value={s}
                    >
                      {t(s)}
                    </option>{/each}
                </select><select aria-label="Sort devices" bind:value={sort}>
                  <option value="name">{t("Sort by name")}</option><option
                    value="ip"
                  >
                    {t("Sort by IP")}
                  </option><option value="last">
                    {t("Sort by last seen")}
                  </option>
                </select><button
                  class="button"
                  disabled={busy}
                  onclick={() =>
                    action(async () => {
                      await request("refresh");
                      snapshot = await request("snapshot");
                      notify("OS neighbor table refreshed");
                    })}
                >
                  <RefreshCw size={15} class={busy ? "spin" : ""} />{t(
                    "Refresh devices",
                  )}
                </button>
              </div>
              <div class="table-scroll">
                <table>
                  <thead>
                    <tr>
                      <th>{t("Name")}</th><th>{t("IP address")}</th><th>
                        {t("MAC address")}
                      </th><th>{t("Interface")}</th><th>{t("Status")}</th><th>
                        {t("Last seen")}
                      </th>
                    </tr>
                  </thead><tbody>
                    {#each filtered as d}<tr>
                        <td>
                          <button
                            class="device-name"
                            onclick={() => selectDevice(d)}
                          >
                            <Monitor size={16} />{d.name ?? d.ip}
                          </button>
                        </td><td class="mono">{d.ip}</td><td class="mono muted">
                          {d.mac ?? "—"}
                        </td><td>{d.interface}</td><td>
                          <span class="badge" class:ok={d.status === "online"}>
                            {t(d.status)}
                          </span>
                        </td><td class="muted">{date(d.last_seen)}</td>
                      </tr>{:else}<tr>
                        <td colspan="6">
                          <div class="compact-empty">
                            {t("No matching devices")}
                          </div>
                        </td>
                      </tr>{/each}
                  </tbody>
                </table>
              </div>
              <div class="panel-note">
                {t(
                  "Device inventory is based on the OS cache. Unknown does not mean offline.",
                )}
              </div>
            </section>
          {:else if page === "Wireless"}
            <section class="panel wireless-panel">
              <div class="wireless-heading">
                <span class="empty-icon"><Wifi size={28} /></span>
                <div>
                  <h2>
                    {snapshot?.wireless.ssid ??
                      t(
                        snapshot?.wireless.status === "not_wireless"
                          ? "Not a wireless interface"
                          : "Unavailable",
                      )}
                  </h2>
                  <p>{snapshot?.wireless.detail}</p>
                </div>
                <span
                  class="badge"
                  class:ok={snapshot?.wireless.status === "connected"}
                >
                  {snapshot?.wireless.status}
                </span>
              </div>
              <div class="wireless-grid">
                {#each [{ label: "Signal strength", value: snapshot?.wireless.signal_dbm != null ? number(snapshot.wireless.signal_dbm, " dBm") : number(snapshot?.wireless.signal_percent, "%") }, { label: "Frequency", value: number(snapshot?.wireless.frequency_mhz, " MHz") }, { label: "Channel", value: snapshot?.wireless.channel ?? t("Unavailable") }, { label: "Link speed", value: number(snapshot?.wireless.link_mbps, " Mbps") }] as metric}<div>
                    <span>{t(metric.label)}</span><strong>
                      {metric.value}
                    </strong>
                  </div>{/each}
              </div>
            </section>
          {:else if page === "Topology"}
            <section class="panel topology-panel">
              {#if Topology}<Topology
                  {devices}
                  gateway={snapshot?.gateway_interface === active?.name
                    ? snapshot?.gateway
                    : null}
                  localIp={active?.addresses[0] ?? null}
                  onSelect={(ip: string) => {
                    const d = devices.find((d) => d.ip === ip);
                    if (d) selectDevice(d);
                  }}
                />{:else}<div class="compact-empty">{t("Loading…")}</div>{/if}
              <div class="topology-legend">
                <span>
                  <i class="solid-line"></i>{t("Confirmed default route")}
                </span><span>
                  <i class="dashed-line"></i>{t(
                    "Neighbor relationship · physical link unverified",
                  )}
                </span>
              </div>
            </section>
          {:else if page === "Diagnostics"}
            <section class="panel diagnostics-form">
              <form
                onsubmit={(e) => {
                  e.preventDefault();
                  if (diagnosticBusy) return;
                  diagnosticBusy = true;
                  error = "";
                  request<Diagnostic>("diagnose", { target })
                    .then((d) => {
                      diagnostic = d;
                      void loadHistory(active?.name ?? "", range);
                    })
                    .catch(
                      (e) =>
                        (error = String(e instanceof Error ? e.message : e)),
                    )
                    .finally(() => (diagnosticBusy = false));
                }}
              >
                <label for="target">{t("Target hostname or IP")}</label>
                <div class="input-action">
                  <input
                    id="target"
                    bind:value={target}
                    placeholder={snapshot?.gateway ?? "example.com"}
                    required
                    maxlength="253"
                    spellcheck="false"
                  /><button class="button primary" disabled={diagnosticBusy}>
                    <Terminal size={16} />{t(
                      diagnosticBusy ? "Running…" : "Run diagnostics",
                    )}
                  </button>
                </div>
                <p>
                  {t(
                    "Checks contact the selected host: DNS, four ICMP probes, TCP 443 and HTTPS HEAD. No automatic external checks.",
                  )}
                </p>
              </form>
            </section>
            {#if diagnostic}<div class="diagnostic-meta">
                <span class="mono">{diagnostic.target}</span><span>
                  {date(diagnostic.timestamp)}
                </span>
              </div>
              <div class="metric-grid diagnostic-metrics">
                {#each [{ label: "Average latency", v: diagnostic.latency, u: " ms" }, { label: "Jitter", v: diagnostic.jitter, u: " ms" }, { label: "Packet loss", v: diagnostic.packet_loss, u: "%" }] as m}<div
                    class="metric"
                  >
                    <div class="metric-label">{t(m.label)}</div>
                    <div class="result-value">{number(m.v, m.u)}</div>
                  </div>{/each}
              </div>
              <section class="panel check-list">
                {#each diagnostic.checks as check}<div class="check-row">
                    <span class="check-icon" class:ok={check.status === "ok"}>
                      {#if check.status === "ok"}<Check
                          size={18}
                        />{:else}<CircleHelp size={18} />{/if}
                    </span>
                    <div>
                      <strong>{check.name}</strong>
                      <p>{check.detail}</p>
                    </div>
                    <span class="badge" class:ok={check.status === "ok"}>
                      {check.status}
                    </span><small class="muted mono">
                      {check.duration_ms} ms
                    </small>
                  </div>{/each}
              </section>{:else}<div class="empty-state">
                <Terminal size={34} />
                <h2>{t("No diagnostic results")}</h2>
                <p>
                  {t(
                    "Choose a target and run the checks to measure connectivity.",
                  )}
                </p>
              </div>{/if}
          {:else if page === "Settings"}
            <div class="settings-grid">
              <section class="panel settings-panel">
                <h2>{t("Appearance")}</h2>
                <label>
                  {t("Theme")}<select
                    aria-label={t("Theme")}
                    bind:value={settings.theme}
                  >
                    {#each ["dark", "light", "system"] as theme}<option
                        value={theme}
                      >
                        {t(theme)}
                      </option>{/each}
                  </select>
                </label><label>
                  {t("Language")}<select
                    aria-label={t("Language")}
                    bind:value={settings.language}
                  >
                    <option value="en">English</option><option value="uk">
                      Українська
                    </option>
                  </select>
                </label>
                <h2>{t("Monitoring")}</h2>
                <label>
                  {t("Network interface")}<select
                    aria-label={t("Network interface")}
                    bind:value={settings.interface}
                  >
                    <option value={null}>
                      {t("Automatic interface")}
                    </option>{#each snapshot?.interfaces ?? [] as i}<option
                        value={i.name}
                      >
                        {i.name}
                      </option>{/each}
                  </select>
                </label><label>
                  {t("Sampling interval")}<span class="unit-input">
                    <input
                      type="number"
                      min="1"
                      max="60"
                      bind:value={settings.interval_secs}
                    /><span>{t("seconds")}</span>
                  </span>
                </label><label>
                  {t("History retention")}<span class="unit-input">
                    <input
                      type="number"
                      min="1"
                      max="90"
                      bind:value={settings.retention_days}
                    /><span>{t("days")}</span>
                  </span>
                </label><label class="checkbox-label">
                  <span>
                    {t("Desktop notifications")}{#if !desktop}<small>
                        {t("Available in the desktop application")}
                      </small>{/if}
                  </span><input
                    type="checkbox"
                    disabled={!desktop}
                    bind:checked={settings.desktop_notifications}
                  />
                </label><button
                  class="button primary"
                  disabled={busy}
                  onclick={() =>
                    action(async () => {
                      await persist();
                      notify("Settings saved");
                    })}
                >
                  <Check size={16} />{t("Save settings")}
                </button>
              </section>
              <div>
                <section class="panel settings-panel">
                  <h2>{t("Local data")}</h2>
                  <p>
                    {t(
                      "Clear traffic and event history. Device names and settings are preserved.",
                    )}
                  </p>
                  <button
                    class="button danger"
                    onclick={() => (confirmClear = true)}
                  >
                    {t("Clear history")}
                  </button>
                </section>
                <section class="panel settings-panel about">
                  <span class="brand-mark"><Activity size={23} /></span>
                  <h2>VYNX NetPulse <span class="badge">{VERSION}</span></h2>
                  <p>{t("All-in-One Network Intelligence Platform.")}</p>
                  <p>{t("Local-first · No usage tracking · Apache 2.0")}</p>
                  <small>© 2026 VYNX Technology</small>
                </section>
              </div>
              <RemoteAuth
                language={settings.language}
                onAuthUpdated={(st) => (authStatus = st)}
              />
            </div>
          {/if}
        {/if}
        <footer>
          <span>
            VYNX NetPulse <span class="muted">/</span>
            {VERSION}
          </span><span>
            <Shield size={12} />{t(
              "Local-first · No usage tracking · Apache 2.0",
            )}
          </span>
        </footer>
      </main>
    </div>
  </div>
  {#if toast}<div class="toast" role="status">
      <Check size={17} />{toast}
    </div>{/if}
  {#if selectedDevice}<div
      class="modal-backdrop"
      role="presentation"
      onclick={(e) => {
        if (e.target === e.currentTarget) selectedDevice = null;
      }}
    >
      <div
        use:modalFocus
        class="drawer"
        role="dialog"
        aria-modal="true"
        aria-label={t("Device details")}
        tabindex="-1"
      >
        <div class="panel-header">
          <h2>{t("Device details")}</h2>
          <button
            class="icon-button"
            onclick={() => (selectedDevice = null)}
            aria-label={t("Close")}
          >
            <X size={19} />
          </button>
        </div>
        <div class="drawer-body">
          <span class="empty-icon"><Monitor size={28} /></span>
          <h2>{selectedDevice.name ?? selectedDevice.ip}</h2>
          <dl class="detail-list">
            {#each [{ label: "IP address", value: selectedDevice.ip }, { label: "MAC address", value: selectedDevice.mac }, { label: "Interface", value: selectedDevice.interface }, { label: "Status", value: t(selectedDevice.status) }, { label: "Manufacturer", value: selectedDevice.manufacturer }, { label: "Type", value: selectedDevice.kind }, { label: "First seen", value: date(selectedDevice.first_seen) }, { label: "Last seen", value: date(selectedDevice.last_seen) }, { label: "Source", value: selectedDevice.source }] as detail}<div>
                <dt>{t(detail.label)}</dt>
                <dd>{detail.value ?? t("Unavailable")}</dd>
              </div>{/each}
          </dl>
          <button
            class="button device-traffic-link"
            onclick={() => {
              flowEndpoint = selectedDevice!.ip;
              selectedDevice = null;
              navigate("Flows");
            }}
          >
            <Share2 size={16} />{t("View exported device traffic")}
          </button>
          <form
            onsubmit={(e) => {
              e.preventDefault();
              void action(async () => {
                await request("rename", {
                  ip: selectedDevice!.ip,
                  interface: selectedDevice!.interface,
                  name: customName,
                });
                snapshot = await request("snapshot");
                selectedDevice = { ...selectedDevice!, name: customName };
                notify("Device name saved");
              });
            }}
          >
            <label for="custom-name">{t("Custom name")}</label><input
              id="custom-name"
              bind:value={customName}
              maxlength="80"
              required
            /><button class="button primary" disabled={busy}>
              {t("Save name")}
            </button>
          </form>
        </div>
      </div>
    </div>{/if}
  {#if showEvents}<div
      class="modal-backdrop"
      role="presentation"
      onclick={(e) => {
        if (e.target === e.currentTarget) showEvents = false;
      }}
    >
      <div
        use:modalFocus
        class="drawer"
        role="dialog"
        aria-modal="true"
        aria-label={t("Events")}
        tabindex="-1"
      >
        <div class="panel-header">
          <h2>{t("Recent events")}</h2>
          <button
            class="icon-button"
            onclick={() => (showEvents = false)}
            aria-label={t("Close")}
          >
            <X size={19} />
          </button>
        </div>
        <div class="event-list">
          {#each snapshot?.events ?? [] as event}<div class="event">
              <span class="event-icon"><Activity size={15} /></span>
              <div>
                <strong>{event.message}</strong><small>
                  {date(event.timestamp)}
                </small>
              </div>
            </div>{:else}<div class="compact-empty">
              {t("No events yet")}
            </div>{/each}
        </div>
      </div>
    </div>{/if}
  {#if confirmClear}<div class="modal-backdrop centered">
      <div
        use:modalFocus
        class="confirm-modal"
        role="alertdialog"
        tabindex="-1"
        aria-modal="true"
        aria-label={t("Confirm deletion")}
      >
        <Database size={26} />
        <h2>{t("Delete local traffic and event history?")}</h2>
        <p>
          {t(
            "Clear traffic and event history. Device names and settings are preserved.",
          )}
        </p>
        <div>
          <button class="button" onclick={() => (confirmClear = false)}>
            {t("Cancel")}
          </button><button
            class="button danger"
            disabled={busy}
            onclick={() =>
              action(async () => {
                await request("clear");
                ++historyGeneration;
                samples = [];
                diagnosticSamples = [];
                diagnostic = null;
                snapshot = await request("snapshot");
                confirmClear = false;
                notify("History cleared");
              })}
          >
            {t("Clear history")}
          </button>
        </div>
      </div>
    </div>{/if}
{/if}
<svelte:window
  onkeydown={(e) => {
    if (e.key === "Escape") {
      selectedDevice = null;
      showEvents = false;
      confirmClear = false;
      mobileMenu = false;
    }
  }}
/>
