<script lang="ts">
  import { onMount } from "svelte";
  import {
    Cpu,
    MemoryStick,
    HardDrive,
    Clock,
    Download,
    RefreshCw,
  } from "lucide-svelte";
  import {
    request,
    type HostStatus,
    type HostHistoryPoint,
  } from "@netpulse/api-client";
  import { bytes, time, download, csvCell } from "./telemetry/format";
  import { uk } from "./i18n";
  import Agents from "./Agents.svelte";
  import Docker from "./Docker.svelte";
  let {
    language = "en",
    light = false,
  }: { language?: string; light?: boolean } = $props();
  const t = (s: string) => (language === "uk" ? (uk[s] ?? s) : s);
  let tab = $state<"host" | "agents" | "docker">("host");
  let status = $state<HostStatus | null>(null);
  let history = $state<HostHistoryPoint[]>([]);
  let error = $state("");
  let seconds = $state(3600);
  let busy = $state(false);
  let mounted = $state(false);
  let clock = $state(Date.now() / 1000);
  let generation = 0;
  let Chart = $state<any>(null);
  const percent = (n: number | null | undefined) =>
    n == null ? t("Unavailable") : `${n.toFixed(1)}%`;
  const capacity = (
    total: number | null | undefined,
    available: number | null | undefined,
  ) =>
    total && available != null && available <= total
      ? ((total - available) / total) * 100
      : null;
  const uptime = (n: number | null | undefined) =>
    n == null
      ? t("Unavailable")
      : `${Math.floor(n / 86400)}d ${Math.floor((n % 86400) / 3600)}h ${Math.floor((n % 3600) / 60)}m`;
  const host = $derived(status?.sample);
  const stale = $derived(host != null && clock - host.timestamp > 20);
  const samples = $derived(
    history.flatMap((s, index) => {
      const point = {
        timestamp: s.timestamp,
        download: s.cpu_percent,
        upload: s.memory_percent,
        latency: null,
      };
      const previous = history[index - 1];
      return previous &&
        s.timestamp - previous.timestamp >
          Math.max(15, Math.floor(seconds / 600) * 2)
        ? [
            {
              timestamp: previous.timestamp + 1,
              download: null,
              upload: null,
              latency: null,
            },
            point,
          ]
        : [point];
    }),
  );
  async function load() {
    const token = ++generation;
    busy = true;
    try {
      const [current, points] = await Promise.all([
        request<HostStatus>("host_status"),
        request<HostHistoryPoint[]>("host_history", { seconds }),
      ]);
      if (mounted && token === generation) {
        status = current;
        history = points;
        error = "";
      }
    } catch (e) {
      if (mounted && token === generation)
        error = String(e instanceof Error ? e.message : e);
    } finally {
      if (mounted && token === generation) busy = false;
    }
  }
  function exportCsv() {
    const rows = [
      ["timestamp", "cpu_percent", "memory_percent", "swap_percent"],
      ...history.map((s) => [
        new Date(s.timestamp * 1000).toISOString(),
        s.cpu_percent,
        s.memory_percent,
        s.swap_percent,
      ]),
    ];
    download(
      "netpulse-host-history.csv",
      rows.map((row) => row.map(csvCell).join(",")).join("\r\n"),
      "text/csv;charset=utf-8",
    );
  }
  onMount(() => {
    mounted = true;
    void import("@netpulse/ui/Chart.svelte").then((m) => {
      if (mounted) Chart = m.default;
    });
    const tick = () => {
      clock = Date.now() / 1000;
      if (!document.hidden && !busy) void load();
    };
    const timer = setInterval(tick, 5000);
    document.addEventListener("visibilitychange", tick);
    return () => {
      mounted = false;
      generation++;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", tick);
    };
  });
  $effect(() => {
    seconds;
    if (mounted) void load();
  });
</script>

<div class="infra-tabs" role="tablist">
  <button
    class:active-tab={tab === "host"}
    role="tab"
    aria-selected={tab === "host"}
    onclick={() => (tab = "host")}
  >
    <Cpu size={15} />{t("Core host")}
  </button>
  <button
    class:active-tab={tab === "agents"}
    role="tab"
    aria-selected={tab === "agents"}
    onclick={() => (tab = "agents")}
  >
    <HardDrive size={15} />{t("Remote agents")}
  </button>
  <button
    class:active-tab={tab === "docker"}
    role="tab"
    aria-selected={tab === "docker"}
    onclick={() => (tab = "docker")}
  >
    <MemoryStick size={15} />{t("Docker")}
  </button>
</div>
{#if tab === "agents"}
  <Agents {language} {light} />
{:else if tab === "docker"}
  <Docker {language} {light} />
{:else}
<div class="host-toolbar">
  <span class="badge">{t("Core host")}</span>
  <span class="small-text">
    {host?.hostname ?? t("Waiting for measurements")}
  </span>
  <div class="host-actions">
    <button class="button secondary" disabled={busy} onclick={() => load()}>
      <RefreshCw size={14} />{t("Refresh")}
    </button>
    <button
      class="button secondary"
      disabled={!history.length}
      onclick={exportCsv}
    >
      <Download size={14} />CSV
    </button>
    <button
      class="button secondary"
      disabled={!status}
      onclick={() =>
        download(
          "netpulse-host.json",
          JSON.stringify({ status, history }, null, 2),
          "application/json",
        )}
    >
      JSON
    </button>
  </div>
</div>
<p class="small-text host-description">
  {t(
    "Metrics belong to the computer running the NetPulse core. Desktop and Web can monitor different hosts.",
  )}
</p>
{#if error || status?.error}<div class="error-banner" role="alert">
    {error || status?.error}
  </div>{/if}
{#if stale}<div class="host-stale" role="status">
    {t("Measurements are stale. Last values remain visible.")}
  </div>{/if}
<div class="host-stats">
  <section class="panel host-stat">
    <div><Cpu size={16} />{t("CPU utilization")}</div>
    <strong>{percent(host?.cpu_percent)}</strong><small>
      {host?.logical_cpus || "—"}
      {t("Logical CPUs")}
    </small>
  </section>
  <section class="panel host-stat">
    <div><MemoryStick size={16} />{t("Memory pressure")}</div>
    <strong>
      {percent(capacity(host?.memory_total, host?.memory_available))}
    </strong><small>
      {bytes(host?.memory_available)}
      {t("available of")}
      {bytes(host?.memory_total)}
    </small>
  </section>
  <section class="panel host-stat">
    <div><HardDrive size={16} />{t("Swap usage")}</div>
    <strong>
      {host?.swap_total === 0
        ? t("No swap configured")
        : percent(
            host?.swap_total && host?.swap_used != null
              ? (host.swap_used / host.swap_total) * 100
              : null,
          )}
    </strong><small>{bytes(host?.swap_used)} / {bytes(host?.swap_total)}</small>
  </section>
  <section class="panel host-stat">
    <div><Clock size={16} />{t("System uptime")}</div>
    <strong>{uptime(host?.uptime_secs)}</strong><small>
      {host?.os ?? t("Unavailable")}
    </small>
  </section>
</div>
<section class="panel">
  <div class="panel-header host-chart-header">
    <h2>{t("Host resource history")}</h2>
    <div class="host-chart-tools">
      <span class="host-legend">● {t("CPU")}</span><span
        class="host-legend memory"
      >
        ● {t("Memory")}
      </span><label>
        <span class="sr-only">{t("History period")}</span><select
          aria-label={t("History period")}
          bind:value={seconds}
        >
          <option value={3600}>{t("Last hour")}</option><option value={86400}>
            {t("Last 24 hours")}
          </option><option value={604800}>{t("Last 7 days")}</option>
        </select>
      </label>
    </div>
  </div>
  <div class="host-chart">
    {#if Chart}{#key `${language}-${light}`}<Chart
          {samples}
          {light}
          valueUnit="percent"
          seriesLabels={[t("CPU"), t("Memory")]}
          chartLabel={t("Host resource history")}
          missing={t("Unavailable")}
          empty={t("Waiting for measurements")}
        />{/key}{/if}
  </div>
  <div class="host-footnote small-text">
    {t(
      "Memory pressure is total minus OS-available memory. It is not the sum of process memory.",
    )}
  </div>
</section>
<section class="panel host-disks">
  <div class="panel-header">
    <h2>{t("Mounted filesystems")}</h2>
    <span class="small-text">
      {t("Updated")}: {time(host?.timestamp, language)}
    </span>
  </div>
  <div class="table-scroll">
    <table>
      <thead>
        <tr>
          <th>{t("Mount point")}</th><th>{t("Filesystem")}</th><th>
            {t("Capacity used")}
          </th><th>{t("Available")}</th><th>{t("Total")}</th>
        </tr>
      </thead><tbody>
        {#each host?.disks ?? [] as disk}<tr>
            <td class="mono host-mount">
              {disk.mount}{#if disk.removable}<small>
                  {t("Removable")}
                </small>{/if}
            </td><td>{disk.filesystem || t("Unavailable")}</td><td>
              <div class="host-capacity">
                {#if capacity(disk.total, disk.available) != null}<meter
                    min="0"
                    max="100"
                    value={capacity(disk.total, disk.available) ?? 0}
                    aria-label={`${disk.mount} ${t("Capacity used")}`}
                  ></meter>{/if}<span>
                  {percent(capacity(disk.total, disk.available))}
                </span>
              </div>
            </td><td>{bytes(disk.available)}</td><td>{bytes(disk.total)}</td>
          </tr>{:else}<tr>
            <td colspan="5" class="small-text">
              {t(
                host
                  ? "No filesystems reported by the OS"
                  : "Waiting for measurements",
              )}
            </td>
          </tr>{/each}
      </tbody>
    </table>
  </div>
  <div class="host-footnote small-text">
    {t(
      "Mounts can share physical storage; capacities are not summed. Disk history and temperature are not collected.",
    )}{#if host?.disks_truncated}
      {t("Showing the first 128 mounts.")}{/if}
  </div>
</section>
<p class="small-text host-description">
  {t(
    "Collected every five seconds without enumerating processes or reading file contents. CPU needs two readings. History contains up to 601 averaged points and retains at most 100,000 samples within the retention setting.",
  )}
</p>
{/if}

<style>
  .infra-tabs {
    display: flex;
    gap: 8px;
    margin-bottom: 18px;
    flex-wrap: wrap;
  }
  .infra-tabs button {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 8px 14px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    color: var(--muted);
    font-size: 13px;
  }
  .infra-tabs button.active-tab {
    color: var(--green);
    border-color: #29c9a344;
    background: #1d6d5424;
  }
  .host-toolbar,
  .host-actions,
  .host-chart-tools,
  .host-capacity {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .host-toolbar {
    margin-bottom: 12px;
  }
  .host-actions {
    margin-left: auto;
  }
  .host-description {
    line-height: 1.7;
    margin: 12px 0 20px;
  }
  .host-stats {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 16px;
    margin-bottom: 20px;
  }
  .host-stat {
    padding: 20px;
    min-width: 0;
  }
  .host-stat div {
    display: flex;
    align-items: center;
    gap: 9px;
    color: var(--muted);
    font-size: 13px;
  }
  .host-stat strong {
    display: block;
    font-size: 26px;
    font-weight: 500;
    margin: 20px 0 12px;
    overflow-wrap: anywhere;
  }
  .host-stat small {
    color: var(--muted);
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .host-chart {
    padding: 10px 18px 0;
    min-height: 240px;
  }
  .host-legend {
    color: #25c9a3;
    font-size: 12px;
  }
  .host-legend.memory {
    color: #7e9fff;
  }
  .host-footnote {
    padding: 16px 20px;
    border-top: 1px solid var(--border);
    line-height: 1.7;
  }
  .host-disks {
    margin-top: 20px;
  }
  .host-capacity {
    flex-wrap: nowrap;
    min-width: 160px;
  }
  meter {
    width: 100px;
    height: 9px;
    accent-color: #25c9a3;
  }
  .host-mount {
    max-width: 340px;
    overflow-wrap: anywhere;
  }
  .host-mount small {
    display: block;
    color: var(--muted);
  }
  .host-stale {
    margin: 12px 0;
    padding: 14px;
    border: 1px solid #907036;
    border-radius: 6px;
    color: #cfad67;
  }
  @media (max-width: 1100px) {
    .host-stats {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
  @media (max-width: 600px) {
    .host-stats {
      gap: 10px;
    }
    .host-stat {
      padding: 14px;
    }
    .host-stat strong {
      font-size: 21px;
    }
    .host-actions {
      margin-left: 0;
    }
    .host-chart-header {
      align-items: flex-start;
      gap: 12px;
      flex-wrap: wrap;
    }
    .host-chart {
      padding: 4px;
    }
    .host-chart-tools {
      gap: 8px;
    }
  }
</style>
