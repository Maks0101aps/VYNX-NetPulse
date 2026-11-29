<script lang="ts">
  import { onMount } from "svelte";
  import {
    Container,
    Save,
    RefreshCw,
    Download,
    Search,
    Shield,
  } from "lucide-svelte";
  import {
    request,
    type DockerConfig,
    type DockerStatus,
    type ContainerHistoryPoint,
  } from "@netpulse/api-client";
  import {
    bytes,
    time,
    statusName,
    download,
    csvCell,
  } from "./telemetry/format";
  import { uk } from "./i18n";

  let {
    language = "en",
    light = false,
  }: { language?: string; light?: boolean } = $props();
  const t = (s: string) => (language === "uk" ? (uk[s] ?? s) : s);

  let config = $state<DockerConfig | null>(null);
  let status = $state<DockerStatus | null>(null);
  let saved = $state("");
  let search = $state("");
  let stateFilter = $state("all");
  let selectedId = $state("");
  let selectedName = $state("");
  let historySeconds = $state(3600);
  let history = $state<ContainerHistoryPoint[]>([]);
  let Chart = $state<any>(null);
  let busy = $state(false);
  let polling = false;
  let mounted = false;
  let error = $state("");
  let message = $state("");
  let historyGen = 0;

  const dirty = $derived(config != null && JSON.stringify(config) !== saved);
  const percent = (n: number | null | undefined) =>
    n == null ? "—" : `${n.toFixed(1)}%`;

  const filtered = $derived(
    (status?.containers ?? []).filter((c) => {
      const q = search.trim().toLowerCase();
      const matchesText =
        !q ||
        c.name.toLowerCase().includes(q) ||
        c.image.toLowerCase().includes(q) ||
        c.id.toLowerCase().includes(q);
      const matchesState = stateFilter === "all" || c.state === stateFilter;
      return matchesText && matchesState;
    }),
  );

  const chartSamples = $derived(
    history.map((s) => ({
      timestamp: s.timestamp,
      download: s.cpu_percent,
      upload: s.memory_percent,
      latency: null,
    })),
  );

  async function refreshStatus() {
    if (polling || !mounted) return;
    polling = true;
    try {
      const next = await request<DockerStatus>("docker_status");
      if (mounted) status = next;
    } catch (e) {
      if (mounted) error = String(e instanceof Error ? e.message : e);
    } finally {
      polling = false;
    }
  }

  async function loadHistory(id = selectedId, seconds = historySeconds) {
    const token = ++historyGen;
    if (!id) return;
    try {
      const points = await request<ContainerHistoryPoint[]>(
        "container_history",
        { container_id: id, seconds },
      );
      if (mounted && token === historyGen) history = points;
      if (!Chart) Chart = (await import("@netpulse/ui/Chart.svelte")).default;
    } catch (e) {
      if (mounted && token === historyGen)
        error = String(e instanceof Error ? e.message : e);
    }
  }

  async function save() {
    if (!config || busy) return;
    busy = true;
    error = "";
    message = "";
    try {
      const draft = structuredClone($state.snapshot(config));
      draft.endpoint = draft.endpoint?.trim() || null;
      const updated = await request<DockerConfig>("save_docker_config", draft);
      config = updated;
      saved = JSON.stringify(updated);
      message = t("Docker configuration saved");
      await refreshStatus();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  function exportCsv() {
    if (!selectedId || !history.length) return;
    const rows = [
      [
        "timestamp",
        "container_id",
        "cpu_percent",
        "memory_percent",
        "memory_usage_bytes",
      ],
      ...history.map((p) => [
        new Date(p.timestamp * 1000).toISOString(),
        selectedId,
        p.cpu_percent,
        p.memory_percent,
        p.memory_usage,
      ]),
    ];
    download(
      `netpulse-container-${selectedId}.csv`,
      rows.map((r) => r.map(csvCell).join(",")).join("\r\n"),
      "text/csv;charset=utf-8",
    );
  }

  onMount(() => {
    mounted = true;
    void (async () => {
      try {
        const [cfg, st] = await Promise.all([
          request<DockerConfig>("docker_config"),
          request<DockerStatus>("docker_status"),
        ]);
        if (mounted) {
          config = cfg;
          saved = JSON.stringify(cfg);
          status = st;
        }
      } catch (e) {
        if (mounted) error = String(e instanceof Error ? e.message : e);
      }
    })();
    const timer = setInterval(() => {
      if (!document.hidden && !busy) void refreshStatus();
    }, 5000);
    return () => {
      mounted = false;
      ++historyGen;
      clearInterval(timer);
    };
  });
</script>

{#if error}<div class="error-banner" role="alert">{error}</div>{/if}
{#if message}<div class="success-banner" role="status">
    <Shield size={17} />{message}
  </div>{/if}

<div class="docker-toolbar">
  <span class="badge">{t("Docker containers")}</span>
  <span class="small-text">
    {t("Read-only local Docker Engine API monitoring. Disabled by default.")}
  </span>
  <div class="docker-actions">
    <button
      class="button secondary"
      disabled={busy}
      onclick={() => refreshStatus()}
    >
      <RefreshCw size={14} />{t("Refresh")}
    </button>
    <button class="button primary" disabled={busy || !dirty} onclick={save}>
      <Save size={15} />{t("Save configuration")}
    </button>
  </div>
</div>

{#if !config}
  <div class="empty-state">
    <RefreshCw size={24} />{t("Loading…")}
  </div>
{:else}
  <section class="panel docker-config-panel">
    <div class="panel-header">
      <div>
        <h2>{t("Docker Engine connection")}</h2>
        <p class="mono">
          {status?.endpoint ?? t("OS default socket (/var/run/docker.sock)")}
          {#if status?.engine_version}
            · v{status.engine_version}{/if}
        </p>
      </div>
      <span class="badge" class:ok={status?.state === "connected"}>
        {t(statusName(status?.state ?? "disabled"))}
      </span>
    </div>
    <div class="docker-fields">
      <label class="checkbox-label">
        <span>{t("Enable Docker monitoring")}</span>
        <input type="checkbox" bind:checked={config.enabled} />
      </label>
      <label>
        {t("Endpoint override (optional)")}
        <input
          aria-label={t("Endpoint override (optional)")}
          value={config.endpoint ?? ""}
          oninput={(e) => (config!.endpoint = e.currentTarget.value || null)}
          placeholder="unix:///var/run/docker.sock"
          spellcheck="false"
        />
      </label>
      <label>
        {t("Poll interval (seconds)")}
        <input
          aria-label={t("Poll interval (seconds)")}
          type="number"
          min="5"
          max="300"
          bind:value={config.interval_secs}
        />
      </label>
    </div>
    {#if status?.error}
      <div class="error-banner" role="alert">{status.error}</div>
    {/if}
  </section>

  <div class="docker-stats">
    <section class="panel docker-stat">
      <div><Container size={16} />{t("Running containers")}</div>
      <strong>{status?.containers_running ?? 0}</strong>
      <small>{t("of")} {status?.containers_total ?? 0} {t("total")}</small>
    </section>
    <section class="panel docker-stat">
      <div>{t("Engine status")}</div>
      <strong>{t(statusName(status?.state ?? "disabled"))}</strong>
      <small>{status?.engine_version ?? t("Unavailable")}</small>
    </section>
    <section class="panel docker-stat">
      <div>{t("Updated")}</div>
      <strong class="small-strong">
        {time(status?.last_updated, language)}
      </strong>
      <small>{t("Bounded to 128 containers")}</small>
    </section>
  </div>

  <section class="panel">
    <div class="table-toolbar">
      <label class="search-box">
        <Search size={16} />
        <input bind:value={search} placeholder={t("Search containers…")} />
      </label>
      <select aria-label={t("Status")} bind:value={stateFilter}>
        <option value="all">{t("All statuses")}</option>
        <option value="running">{t("Running")}</option>
        <option value="exited">{t("Exited")}</option>
        <option value="paused">{t("Paused")}</option>
      </select>
    </div>
    <div class="table-scroll">
      <table>
        <thead>
          <tr>
            <th>{t("Container")}</th>
            <th>{t("Image")}</th>
            <th>{t("Status")}</th>
            <th>{t("CPU")}</th>
            <th>{t("Memory")}</th>
            <th>{t("Network Rx / Tx")}</th>
            <th>{t("Block R / W")}</th>
            <th>{t("PIDs")}</th>
            <th></th>
          </tr>
        </thead>
        <tbody>
          {#each filtered as c (c.id)}
            <tr>
              <td>
                <strong>{c.name}</strong>
                <small class="mono muted block-id">{c.id}</small>
              </td>
              <td class="mono small-text">{c.image}</td>
              <td>
                <span class="badge" class:ok={c.state === "running"}>
                  {c.state}
                </span>
                <small class="muted block-id">{c.status}</small>
              </td>
              <td class="mono">{percent(c.cpu_percent)}</td>
              <td class="mono">
                {bytes(c.memory_usage)}
                {#if c.memory_limit}
                  <small class="muted block-id">
                    / {bytes(c.memory_limit)} ({percent(c.memory_percent)})
                  </small>
                {/if}
              </td>
              <td class="mono small-text">
                {bytes(c.net_rx_bytes)} / {bytes(c.net_tx_bytes)}
              </td>
              <td class="mono small-text">
                {bytes(c.block_read_bytes)} / {bytes(c.block_write_bytes)}
              </td>
              <td class="mono">{c.pids ?? "—"}</td>
              <td>
                <button
                  class="text-button"
                  onclick={() => {
                    selectedId = c.id;
                    selectedName = c.name;
                    void loadHistory(c.id, historySeconds);
                  }}
                >
                  {t("History")}
                </button>
              </td>
            </tr>
          {:else}
            <tr>
              <td colspan="9" class="small-text">
                {t(
                  status?.enabled
                    ? "No matching containers"
                    : "Enable Docker monitoring to inspect local containers.",
                )}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </section>

  {#if selectedId}
    <section class="panel">
      <div class="panel-header">
        <div>
          <h2>
            {t("Container resource history")} · {selectedName || selectedId}
          </h2>
          <p class="mono">{selectedId}</p>
        </div>
        <div class="docker-actions">
          <select
            aria-label={t("History period")}
            value={historySeconds}
            onchange={(e) => {
              historySeconds = Number(e.currentTarget.value);
              void loadHistory(selectedId, historySeconds);
            }}
          >
            <option value={3600}>{t("Last hour")}</option>
            <option value={86400}>{t("Last 24 hours")}</option>
            <option value={604800}>{t("Last 7 days")}</option>
          </select>
          <button
            class="button secondary"
            disabled={!history.length}
            onclick={exportCsv}
          >
            <Download size={14} />CSV
          </button>
        </div>
      </div>
      <div class="docker-chart">
        {#if Chart}
          {#key `${selectedId}-${language}-${light}`}
            <Chart
              samples={chartSamples}
              {light}
              valueUnit="percent"
              percentMax={Math.max(
                100,
                ...history.map((s) => s.cpu_percent ?? 0),
              ) * 1.05}
              seriesLabels={[t("CPU"), t("Memory")]}
              chartLabel={t("Container resource history")}
              missing={t("Unavailable")}
              empty={t("Waiting for measurements")}
            />
          {/key}
        {/if}
      </div>
    </section>
  {/if}
{/if}

<style>
  .docker-toolbar,
  .docker-actions {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .docker-toolbar {
    margin-bottom: 16px;
  }
  .docker-actions {
    margin-left: auto;
  }
  .docker-config-panel {
    margin-bottom: 16px;
  }
  .docker-fields {
    padding: 0 20px 18px;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 16px;
    align-items: end;
  }
  .docker-fields label {
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--muted);
    font-size: 12px;
    min-width: 0;
  }
  .docker-fields .checkbox-label {
    flex-direction: row;
    align-items: center;
    gap: 10px;
    padding-bottom: 8px;
  }
  .docker-stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 16px;
    margin-bottom: 16px;
  }
  .docker-stat {
    padding: 18px;
    margin-bottom: 0;
  }
  .docker-stat div {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--muted);
    font-size: 13px;
  }
  .docker-stat strong {
    display: block;
    font-size: 24px;
    font-weight: 500;
    margin: 14px 0 8px;
  }
  .docker-stat .small-strong {
    font-size: 16px;
  }
  .docker-stat small {
    color: var(--muted);
    font-size: 12px;
  }
  .block-id {
    display: block;
    font-size: 11px;
  }
  .docker-chart {
    padding: 10px 18px 16px;
    min-height: 240px;
  }
  @media (max-width: 900px) {
    .docker-fields,
    .docker-stats {
      grid-template-columns: 1fr;
    }
  }
</style>
