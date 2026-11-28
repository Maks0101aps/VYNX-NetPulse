<script lang="ts">
  import { onMount } from "svelte";
  import {
    Plus,
    Trash2,
    Save,
    LockKeyhole,
    RefreshCw,
    Radio,
    Info,
    Network,
    Activity,
    Shield,
    Search,
  } from "lucide-svelte";
  import {
    request,
    type TelemetryConfig,
    type TelemetryStatus,
    type SnmpProfile,
    type DiscoveredInterface,
    type RouterSample,
  } from "@netpulse/api-client";
  import { uk } from "../i18n";
  import { bytes, rate, time, statusName } from "./format";
  let {
    language = "en",
    light = false,
    onFlows,
  }: {
    language?: "en" | "uk";
    light?: boolean;
    onFlows: () => void;
  } = $props();
  const t = (s: string) => (language === "uk" ? (uk[s] ?? s) : s);
  let config = $state<TelemetryConfig | null>(null);
  let status = $state<TelemetryStatus | null>(null);
  let saved = $state("");
  let busy = $state(false);
  let error = $state("");
  let message = $state("");
  let mounted = false;
  let polling = false;
  let secretId = $state("");
  let authPassword = $state("");
  let privacyPassword = $state("");
  let indexes = $state<Record<string, string>>({});
  let discovered = $state<Record<string, DiscoveredInterface[]>>({});
  let historyProfile = $state("");
  let historyIndex = $state(0);
  let historySeconds = $state(3600);
  let history = $state<RouterSample[]>([]);
  let Chart = $state<any>(null);
  let historyGeneration = 0;
  let dirty = $derived(
    config != null &&
      (JSON.stringify(config) !== saved ||
        config.snmp.some(
          (p) =>
            (indexes[p.id] ?? p.interface_indexes.join(", ")) !==
            p.interface_indexes.join(", "),
        )),
  );
  const identifier = () => crypto.randomUUID().replaceAll("-", "").slice(0, 16);
  async function refreshStatus() {
    if (polling || !mounted) return;
    polling = true;
    try {
      const result = await request<TelemetryStatus>("telemetry_status");
      if (mounted) status = result;
    } catch (e) {
      if (mounted) error = String(e instanceof Error ? e.message : e);
    } finally {
      polling = false;
    }
  }
  async function action(work: () => Promise<void>) {
    if (busy) return;
    busy = true;
    error = "";
    message = "";
    try {
      await work();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }
  function parseIndexes(input: string) {
    if (!input.trim()) return [];
    const values = input.split(",").map((v) => v.trim());
    if (
      values.some(
        (v) => !/^\d+$/.test(v) || Number(v) < 1 || Number(v) > 4294967295,
      ) ||
      values.length > 16 ||
      new Set(values.map(Number)).size !== values.length
    )
      throw new Error(
        t(
          "Use up to 16 unique positive interface indexes separated by commas.",
        ),
      );
    return values.map(Number);
  }
  async function save() {
    if (!config) return;
    const draft = structuredClone($state.snapshot(config));
    for (const p of draft.snmp)
      p.interface_indexes = parseIndexes(
        indexes[p.id] ?? p.interface_indexes.join(", "),
      );
    await request("save_telemetry_config", draft);
    config = draft;
    saved = JSON.stringify(draft);
    for (const p of draft.snmp) indexes[p.id] = p.interface_indexes.join(", ");
    message = t("Telemetry configuration saved");
    await refreshStatus();
  }
  function addProfile() {
    config?.snmp.push({
      id: identifier(),
      name: "",
      address: "",
      port: 161,
      username: "",
      context: "",
      auth_protocol: "sha256",
      interface_indexes: [],
      interval_secs: 15,
      enabled: false,
    });
  }
  function isSaved(id: string) {
    return saved
      ? JSON.stringify(
          JSON.parse(saved).snmp.find((p: SnmpProfile) => p.id === id),
        ) === JSON.stringify(config?.snmp.find((p) => p.id === id))
      : false;
  }
  function toggleIndex(profile: SnmpProfile, index: number, checked: boolean) {
    profile.interface_indexes = checked
      ? [...profile.interface_indexes, index]
      : profile.interface_indexes.filter((i) => i !== index);
    indexes[profile.id] = profile.interface_indexes.join(", ");
  }
  async function loadHistory(
    profile = historyProfile,
    index = historyIndex,
    seconds = historySeconds,
  ) {
    const generation = ++historyGeneration;
    if (!profile || !index) return;
    try {
      const samples = await request<RouterSample[]>("router_history", {
        profile_id: profile,
        if_index: index,
        seconds,
      });
      if (mounted && generation === historyGeneration) history = samples;
      if (!Chart) Chart = (await import("@netpulse/ui/Chart.svelte")).default;
    } catch (e) {
      if (mounted) error = String(e instanceof Error ? e.message : e);
    }
  }
  function showHistory(id: string, index: number) {
    historyProfile = id;
    historyIndex = index;
    void loadHistory(id, index);
  }
  onMount(() => {
    mounted = true;
    action(async () => {
      const [c, s] = await Promise.all([
        request<TelemetryConfig>("telemetry_config"),
        request<TelemetryStatus>("telemetry_status"),
      ]);
      if (mounted) {
        config = c;
        status = s;
        saved = JSON.stringify(c);
        for (const p of c.snmp) indexes[p.id] = p.interface_indexes.join(", ");
      }
    });
    const timer = setInterval(() => {
      if (!document.hidden && !busy) void refreshStatus();
    }, 2000);
    return () => {
      mounted = false;
      ++historyGeneration;
      authPassword = "";
      privacyPassword = "";
      clearInterval(timer);
    };
  });
</script>

{#if error}<div class="error-banner" role="alert">
    <Info size={17} /><span>{error}</span>
  </div>{/if}
{#if message}<div class="success-banner" role="status">
    <Shield size={17} />{message}
  </div>{/if}
<div class="telemetry-toolbar">
  <div class="telemetry-tabs">
    <button onclick={onFlows}>
      <Activity size={15} />{t("Network flows")}
    </button><span class="active-tab">
      <Radio size={15} />{t("Telemetry sources")}
    </span>
  </div>
  <div class="telemetry-actions">
    {#if dirty}<span class="unsaved">{t("Unsaved changes")}</span>{/if}<button
      class="button primary"
      disabled={busy || !config}
      onclick={() => action(save)}
    >
      <Save size={16} />{t("Save configuration")}
    </button>
  </div>
</div>
{#if !config}<div class="empty-state">
    <RefreshCw size={25} />{t("Loading…")}
  </div>{:else}
  <section class="panel source-panel">
    <div class="panel-header">
      <div>
        <h2>{t("Flow collector")}</h2>
        <p>NetFlow v5 / v9 · IPFIX · sFlow v5</p>
      </div>
      <span class="badge" class:ok={status?.collector.state === "listening"}>
        {t(statusName(status?.collector.state ?? "starting"))}
      </span>
    </div>
    <div class="source-body">
      <div class="source-settings">
        <label class="checkbox-label">
          <span>{t("Enable UDP collection")}</span><input
            type="checkbox"
            bind:checked={config.collector.enabled}
          />
        </label><label>
          {t("Listen address")}<input
            aria-label={t("Listen address")}
            bind:value={config.collector.bind}
            placeholder="127.0.0.1:2055"
            spellcheck="false"
          />
        </label>
      </div>
      <p class="source-help">
        {t(
          "Disabled by default. Use an assigned LAN address to receive router exports, or loopback for local exporters. Ports must be 1024–65535.",
        )}
      </p>
      <div class="source-subheading">
        <h3>{t("Allowed exporters")}</h3>
        <button
          class="text-button"
          disabled={config.collector.exporters.length >= 32}
          onclick={() =>
            config?.collector.exporters.push({
              id: identifier(),
              name: "",
              address: "",
            })}
        >
          <Plus size={15} />{t("Add exporter")}
        </button>
      </div>
      {#each config.collector.exporters as exporter, index (exporter.id)}<div
          class="exporter-edit"
        >
          <label>
            {t("Exporter name")}<input
              aria-label={`${t("Exporter name")} ${index + 1}`}
              bind:value={exporter.name}
              maxlength="80"
              placeholder={t("Router or switch")}
            />
          </label><label>
            {t("Exporter IP")}<input
              aria-label={`${t("Exporter IP")} ${index + 1}`}
              bind:value={exporter.address}
              placeholder="192.0.2.1"
              spellcheck="false"
            />
          </label><button
            class="icon-button"
            aria-label={t("Remove exporter")}
            onclick={() =>
              config &&
              (config.collector.exporters = config.collector.exporters.filter(
                (e) => e.id !== exporter.id,
              ))}
          >
            <Trash2 size={17} />
          </button>
        </div>{:else}<div class="source-empty">
          {t(
            "No exporters configured. Unlisted sender addresses are rejected.",
          )}
        </div>{/each}
      <div class="telemetry-explanation">
        <Shield size={17} />
        <p>
          {t(
            "UDP flow exports are not authenticated. Allowlisting is an address filter; use a trusted management network and firewall rules.",
          )}
        </p>
      </div>
      {#if status?.collector.error}<div class="error-banner" role="alert">
          {status.collector.error}
        </div>{/if}
      <div class="collector-details">
        <span>
          {t("Active socket")}:
          <strong class="mono">{status?.collector.bind ?? "—"}</strong>
        </span><span>
          {t("Rejected senders")}:
          <strong>{status?.collector.rejected ?? 0}</strong>
        </span><span>
          {t("Dropped records")}:
          <strong>{status?.collector.dropped ?? 0}</strong>
        </span><span>
          {t("Session started")}:
          <strong>{time(status?.collector.started_at, language)}</strong>
        </span>
      </div>
    </div>
    {#if status?.collector.exporters.length}<div class="table-scroll">
        <table>
          <thead>
            <tr>
              <th>{t("Exporter")}</th><th>{t("Datagrams")}</th><th>
                {t("Persisted records (session)")}
              </th><th>{t("Missing templates")}</th><th>
                {t("Malformed")}
              </th><th>{t("Unsupported items")}</th><th>
                {t("Dropped records")}
              </th><th>{t("Duplicates")}</th><th>{t("Last received")}</th>
            </tr>
          </thead><tbody>
            {#each status.collector.exporters as stats}<tr>
                <td>
                  {config.collector.exporters.find((e) => e.id === stats.id)
                    ?.name ?? stats.id}
                </td><td>{stats.datagrams}</td><td>{stats.records}</td><td>
                  {stats.missing_templates}
                </td><td
                  title={`${t("Unsupported items")}: ${stats.unsupported}`}
                >
                  {stats.malformed}
                </td><td>{stats.unsupported}</td><td>{stats.dropped}</td><td>
                  {stats.duplicates}
                </td><td class="muted small-text">
                  {time(stats.last_seen, language)}
                </td>
              </tr>{/each}
          </tbody>
        </table>
      </div>{/if}
    <div class="panel-note">
      {t(
        "v9 and IPFIX need templates from the same exporter session. Collector counters reset only when collector configuration changes.",
      )}
    </div>
  </section>
  <div class="section-heading">
    <div>
      <h2>{t("SNMPv3 interfaces")}</h2>
      <p>
        {t(
          "Read-only IF-MIB counters over authenticated, encrypted SNMPv3. This does not measure traffic by client device.",
        )}
      </p>
    </div>
    <button
      class="button"
      disabled={config.snmp.length >= 8}
      onclick={addProfile}
    >
      <Plus size={16} />{t("Add SNMP profile")}
    </button>
  </div>
  {#if config.snmp.length === 0}<section class="panel empty-state">
      <Network size={30} />
      <h2>{t("No SNMP profiles")}</h2>
      <p>
        {t(
          "Add a router or switch, save its profile, unlock credentials, and discover the interface indexes to monitor.",
        )}
      </p>
    </section>{/if}
  {#each config.snmp as profile, index (profile.id)}{@const state =
      status?.snmp.find((s) => s.id === profile.id)}
    <section class="panel source-panel">
      <div class="panel-header">
        <h2>
          {profile.name || t("New SNMP profile")}<span
            class="badge"
            class:ok={state?.state === "online"}
          >
            {t(statusName(state?.state ?? "disabled"))}
          </span>
        </h2>
        <button
          class="icon-button"
          aria-label={t("Remove SNMP profile")}
          onclick={() =>
            config &&
            (config.snmp = config.snmp.filter((p) => p.id !== profile.id))}
        >
          <Trash2 size={17} />
        </button>
      </div>
      <div class="source-body">
        <div class="profile-grid">
          <label>
            {t("Profile name")}<input
              aria-label={`${t("Profile name")} ${index + 1}`}
              bind:value={profile.name}
              maxlength="80"
            />
          </label><label>
            {t("Device IP")}<input
              aria-label={`${t("Device IP")} ${index + 1}`}
              bind:value={profile.address}
              spellcheck="false"
              placeholder="192.0.2.1"
            />
          </label><label>
            {t("SNMP port")}<input
              type="number"
              aria-label={`${t("SNMP port")} ${index + 1}`}
              bind:value={profile.port}
              min="1"
              max="65535"
            />
          </label><label>
            {t("Username")}<input
              aria-label={`${t("Username")} ${index + 1}`}
              bind:value={profile.username}
              maxlength="32"
              autocomplete="off"
            />
          </label><label>
            {t("Authentication")}<select
              aria-label={`${t("Authentication")} ${index + 1}`}
              bind:value={profile.auth_protocol}
            >
              <option value="sha256">SHA-256</option><option value="sha1">
                SHA-1
              </option>
            </select>
          </label><label>
            {t("Context")}<input
              aria-label={`${t("Context")} ${index + 1}`}
              bind:value={profile.context}
              maxlength="64"
              placeholder={t("Default context")}
            />
          </label><label>
            {t("Poll interval (seconds)")}<input
              aria-label={`${t("Poll interval (seconds)")} ${index + 1}`}
              type="number"
              bind:value={profile.interval_secs}
              min="5"
              max="300"
            />
          </label><label class="indexes-input">
            {t("Interface indexes")}<input
              aria-label={`${t("Interface indexes")} ${index + 1}`}
              value={indexes[profile.id] ??
                profile.interface_indexes.join(", ")}
              oninput={(e) => (indexes[profile.id] = e.currentTarget.value)}
              placeholder="1, 2, 3"
            />
          </label><label class="checkbox-label">
            <span>{t("Enable polling")}</span><input
              type="checkbox"
              aria-label={`${t("Enable polling")} ${index + 1}`}
              bind:checked={profile.enabled}
            />
          </label>
        </div>
        <div class="snmp-actions">
          <span class="badge">
            authPriv · AES-128
          </span>{#if state?.credentials_available}<span class="badge ok">
              {t("Credentials in memory")}
            </span>{/if}<button
            class="button"
            disabled={busy || !isSaved(profile.id)}
            onclick={() => {
              secretId = secretId === profile.id ? "" : profile.id;
              authPassword = "";
              privacyPassword = "";
            }}
          >
            <LockKeyhole size={15} />{t("Unlock credentials")}
          </button><button
            class="button"
            disabled={busy || !isSaved(profile.id)}
            onclick={() =>
              action(async () => {
                discovered[profile.id] = await request<DiscoveredInterface[]>(
                  "snmp_discover",
                  { profile_id: profile.id },
                );
                message = t("Interface discovery completed");
              })}
          >
            <Search size={15} />{t("Discover interfaces")}
          </button><button
            class="text-button"
            disabled={busy || !isSaved(profile.id)}
            onclick={() =>
              action(async () => {
                await request("snmp_forget", { profile_id: profile.id });
                await refreshStatus();
                message = t("Credentials forgotten");
              })}
          >
            {t("Forget credentials")}
          </button>
        </div>
        {#if !isSaved(profile.id)}<p class="source-help">
            {t(
              "Save this profile before unlocking credentials or discovering interfaces.",
            )}
          </p>{/if}
        {#if secretId === profile.id}<form
            class="credentials-form"
            onsubmit={(e) => {
              e.preventDefault();
              void action(async () => {
                const payload = {
                  profile_id: profile.id,
                  credentials: {
                    auth_password: authPassword,
                    privacy_password: privacyPassword,
                  },
                };
                authPassword = "";
                privacyPassword = "";
                await request("snmp_credentials", payload);
                secretId = "";
                message = t(
                  "Credentials unlocked for this application session",
                );
                await refreshStatus();
              });
            }}
          >
            <label>
              {t("Authentication passphrase")}<input
                type="password"
                aria-label={t("Authentication passphrase")}
                bind:value={authPassword}
                minlength="8"
                maxlength="256"
                required
                autocomplete="new-password"
              />
            </label><label>
              {t("Privacy passphrase")}<input
                type="password"
                aria-label={t("Privacy passphrase")}
                bind:value={privacyPassword}
                minlength="8"
                maxlength="256"
                required
                autocomplete="new-password"
              />
            </label><button class="button primary" disabled={busy}>
              <LockKeyhole size={15} />{t("Unlock for this session")}
            </button>
            <p>
              {t(
                "Passphrases stay in process memory and are never written to SQLite or returned by the API. Enter them again after restarting the application.",
              )}
            </p>
          </form>{/if}
        {#if discovered[profile.id]}<div class="discovered-list">
            <h3>{t("Discovered interfaces (up to 128)")}</h3>
            {#if discovered[profile.id].length === 0}<p>
                {t("No interface names returned by this agent.")}
              </p>{/if}{#each discovered[profile.id] as item}<label>
                <input
                  type="checkbox"
                  checked={profile.interface_indexes.includes(item.index)}
                  disabled={!profile.interface_indexes.includes(item.index) &&
                    profile.interface_indexes.length >= 16}
                  onchange={(e) =>
                    toggleIndex(profile, item.index, e.currentTarget.checked)}
                /><span class="mono">{item.index}</span>{item.name}
              </label>{/each}
          </div>{/if}
        {#if state?.error}<div class="error-banner" role="alert">
            {state.error}
          </div>{/if}
        <p class="source-help">
          {t("Last successful poll")}: {time(state?.last_success, language)}. {t(
            "Counter64, uptime and discontinuity metadata are required to calculate a reliable rate.",
          )}
        </p>
        {#if state?.interfaces.length}<div class="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>{t("Interface")}</th><th>{t("Status")}</th><th>
                    {t("Download")}
                  </th><th>{t("Upload")}</th><th>{t("Total received")}</th><th>
                    {t("Total transmitted")}
                  </th><th></th>
                </tr>
              </thead><tbody>
                {#each state.interfaces as item}<tr>
                    <td>
                      <span class="mono">{item.if_index}</span> · {item.name ??
                        t("Unavailable")}
                    </td><td>
                      <span class="badge" class:ok={item.status === "online"}>
                        {t(statusName(item.status ?? "Unavailable"))}
                      </span>
                    </td><td class="mono green">{rate(item.download)}</td><td
                      class="mono blue"
                    >
                      {rate(item.upload)}
                    </td><td class="mono">{bytes(item.received)}</td><td
                      class="mono"
                    >
                      {bytes(item.transmitted)}
                    </td><td>
                      <button
                        class="text-button"
                        onclick={() => showHistory(profile.id, item.if_index)}
                      >
                        {t("History")}
                      </button>
                    </td>
                  </tr>{/each}
              </tbody>
            </table>
          </div>{:else if profile.interface_indexes.length}<div
            class="history-shortcuts"
          >
            {#each profile.interface_indexes as i}<button
                class="text-button"
                onclick={() => showHistory(profile.id, i)}
              >
                {t("History")} · {i}
              </button>{/each}
          </div>{/if}
      </div>
    </section>{/each}
  {#if historyProfile}<section class="panel">
      <div class="panel-header">
        <div>
          <h2>{t("Router interface history")}</h2>
          <p>
            {config.snmp.find((p) => p.id === historyProfile)?.name ??
              historyProfile} · {historyIndex}
          </p>
        </div>
        <select
          aria-label={t("Router history period")}
          value={historySeconds}
          onchange={(e) => {
            historySeconds = Number(e.currentTarget.value);
            void loadHistory(historyProfile, historyIndex, historySeconds);
          }}
        >
          <option value={3600}>{t("Last hour")}</option><option value={86400}>
            {t("Last 24 hours")}
          </option><option value={604800}>{t("Last 7 days")}</option>
        </select>
      </div>
      {#if Chart}{#key light}<Chart
            samples={history.map((s) => ({
              timestamp: s.timestamp,
              download: s.download,
              upload: s.upload,
              latency: null,
            }))}
            {light}
            empty={t("No stored interface measurements")}
          />{/key}{/if}
    </section>{/if}
{/if}
