<script lang="ts">
  import { onMount } from "svelte";
  import {
    Activity,
    Download,
    RefreshCw,
    Search,
    SlidersHorizontal,
    ChevronLeft,
    ChevronRight,
    Network,
    Database,
    Info,
  } from "lucide-svelte";
  import {
    request,
    type FlowAnalytics,
    type FlowQuery,
    type TelemetryConfig,
  } from "@netpulse/api-client";
  import { uk } from "../i18n";
  import { bytes, protocol, time, download, csvCell } from "./format";
  import FlowMap from "./FlowMap.svelte";
  let {
    language = "en",
    light = false,
    initialEndpoint = "",
    onSources,
  }: {
    language?: "en" | "uk";
    light?: boolean;
    initialEndpoint?: string;
    onSources: () => void;
  } = $props();
  const t = (s: string) => (language === "uk" ? (uk[s] ?? s) : s);
  let config = $state<TelemetryConfig | null>(null);
  let data = $state<FlowAnalytics | null>(null);
  let endpoint = $state("");
  let source = $state("");
  let proto = $state("");
  let port = $state<number | undefined>();
  let seconds = $state(3600);
  let offset = $state(0);
  let busy = $state(false);
  let error = $state("");
  let mounted = $state(false);
  let Chart = $state<any>(null);
  let generation = 0;
  let params = $derived<FlowQuery>({
    seconds,
    exporter_id: source || undefined,
    endpoint: endpoint.trim() || undefined,
    protocol: proto === "" ? undefined : Number(proto),
    port,
    offset,
    limit: 50,
  });
  let chartSamples = $derived.by(() => {
    if (!data) return [];
    const byTime = new Map(data.series.map((p) => [p.timestamp, p]));
    const points = [];
    for (
      let timestamp =
        Math.floor(data.from / data.bucket_secs) * data.bucket_secs;
      timestamp < data.to;
      timestamp += data.bucket_secs
    ) {
      const point = byTime.get(timestamp);
      points.push({
        timestamp,
        download: point?.reported_bytes ?? 0,
        upload: point?.estimated_sample_bytes ?? 0,
        latency: null,
      });
    }
    return points;
  });
  async function refresh(q: FlowQuery = params) {
    const token = ++generation;
    busy = true;
    try {
      const result = await request<FlowAnalytics>("flow_analytics", q);
      if (mounted && token === generation) {
        if ((q.offset ?? 0) > 0 && (q.offset ?? 0) >= result.matched_records) {
          offset = result.matched_records
            ? Math.floor((result.matched_records - 1) / 50) * 50
            : 0;
          return;
        }
        data = result;
        error = "";
      }
    } catch (e) {
      if (mounted && token === generation)
        error = e instanceof Error ? e.message : String(e);
    } finally {
      if (token === generation) busy = false;
    }
  }
  onMount(() => {
    mounted = true;
    request<TelemetryConfig>("telemetry_config")
      .then((c) => {
        if (mounted) config = c;
      })
      .catch((e) => (error = String(e)));
    const timer = setInterval(() => {
      if (!document.hidden && !busy && offset === 0) void refresh();
    }, 5000);
    return () => {
      mounted = false;
      ++generation;
      clearInterval(timer);
    };
  });
  $effect(() => {
    if (data?.current.records && !Chart)
      void import("@netpulse/ui/Chart.svelte").then((m) => {
        if (mounted) Chart = m.default;
      });
  });
  $effect(() => {
    endpoint = initialEndpoint;
    offset = 0;
  });
  $effect(() => {
    const q = params;
    if (mounted) {
      ++generation;
      data = null;
      error = "";
      const timer = setTimeout(() => void refresh(q), 150);
      return () => clearTimeout(timer);
    }
  });
  function csv() {
    if (!data) return;
    const header = [
      "received_at",
      "exporter",
      "format",
      "source",
      "destination",
      "source_port",
      "destination_port",
      "ip_protocol",
      "reported_bytes",
      "packets",
      "measurement",
      "sampling_rate",
    ];
    const rows = data.records.map((f) =>
      [
        new Date(f.timestamp * 1000).toISOString(),
        f.exporter_id,
        f.format,
        f.src,
        f.dst,
        f.src_port,
        f.dst_port,
        f.protocol,
        f.bytes,
        f.packets,
        f.measurement,
        f.sampling_rate,
      ]
        .map(csvCell)
        .join(","),
    );
    download(
      "netpulse-flow-page.csv",
      [header.join(","), ...rows].join("\n"),
      "text/csv",
    );
  }
  function selectEndpoint(address: string) {
    endpoint = address;
    offset = 0;
  }
</script>

{#if error}<div class="error-banner" role="alert">
    <Info size={17} /><span>{error}</span>
  </div>{/if}
<div class="telemetry-toolbar">
  <div class="telemetry-tabs">
    <span class="active-tab">
      <Activity size={15} />{t("Network flows")}
    </span><button onclick={onSources}>
      <SlidersHorizontal size={15} />{t("Telemetry sources")}
    </button>
  </div>
  <div class="telemetry-actions">
    <button
      class="button"
      disabled={busy}
      onclick={() => refresh()}
      aria-label={t("Refresh flow analytics")}
    >
      <RefreshCw size={15} class={busy ? "spin" : ""} />{t("Refresh")}
    </button><button
      class="button"
      disabled={!data?.records.length}
      onclick={csv}
    >
      <Download size={15} />{t("Export page CSV")}
    </button><button
      class="button"
      disabled={!data}
      onclick={() =>
        data &&
        download(
          "netpulse-flow-analytics.json",
          JSON.stringify(data, null, 2),
          "application/json",
        )}
    >
      JSON
    </button>
  </div>
</div>
<section class="panel flow-filters">
  <label>
    {t("Exporter")}<select
      aria-label={t("Exporter")}
      value={source}
      onchange={(e) => {
        source = e.currentTarget.value;
        offset = 0;
      }}
    >
      <option value="">
        {t("All exporters")}
      </option>{#each config?.collector.exporters ?? [] as exporter}<option
          value={exporter.id}
        >
          {exporter.name}
        </option>{/each}
    </select>
  </label><label class="endpoint-filter">
    {t("Endpoint IP")}<span class="search-box">
      <Search size={16} /><input
        aria-label={t("Endpoint IP")}
        value={endpoint}
        oninput={(e) => {
          endpoint = e.currentTarget.value;
          offset = 0;
        }}
        placeholder="192.0.2.1 / 2001:db8::1"
        spellcheck="false"
      />
    </span>
  </label><label>
    {t("IP protocol")}<select
      aria-label={t("IP protocol")}
      value={proto}
      onchange={(e) => {
        proto = e.currentTarget.value;
        offset = 0;
      }}
    >
      <option value="">
        {t("All protocols")}
      </option>{#each [6, 17, 1, 58, 47, 50, 132] as p}<option
          value={String(p)}
        >
          {protocol(p)}
        </option>{/each}
    </select>
  </label><label>
    {t("Port")}<input
      aria-label={t("Port")}
      type="number"
      min="0"
      max="65535"
      bind:value={port}
      oninput={() => (offset = 0)}
      placeholder="—"
    />
  </label><label>
    {t("Period")}<select
      aria-label={t("Period")}
      value={seconds}
      onchange={(e) => {
        seconds = Number(e.currentTarget.value);
        offset = 0;
      }}
    >
      <option value={300}>{t("Last 5 minutes")}</option><option value={3600}>
        {t("Last hour")}
      </option><option value={86400}>{t("Last 24 hours")}</option><option
        value={604800}
      >
        {t("Last 7 days")}
      </option>
    </select>
  </label>
</section>
<div class="telemetry-explanation">
  <Info size={16} />
  <p>
    {t(
      "Volumes are exporter observations received in this period. Flow counters and sampled estimates are separate; overlapping exporters can observe the same traffic.",
    )}
  </p>
</div>
{#if !data}<div class="empty-state">
    <Activity size={28} />
    <p>{t("Loading flow observations…")}</p>
  </div>
{:else}
  <div class="metric-grid">
    <div class="metric">
      <div class="metric-label">
        {t("Exported flow bytes")}<Download size={17} class="green" />
      </div>
      <div class="flow-metric-value">{bytes(data.current.reported_bytes)}</div>
      <div class="metric-foot">
        {data.reported_change_pct == null
          ? t("No previous-period baseline")
          : `${data.reported_change_pct >= 0 ? "+" : ""}${data.reported_change_pct.toFixed(1)}% · ${t("vs previous period")}`}
      </div>
    </div>
    <div class="metric">
      <div class="metric-label">
        {t("sFlow estimated bytes")}<Activity size={17} class="blue" />
      </div>
      <div class="flow-metric-value">
        {bytes(data.current.estimated_sample_bytes)}
      </div>
      <div class="metric-foot">
        {data.current.sample_records}
        {t("packet samples")}
      </div>
    </div>
    <div class="metric">
      <div class="metric-label">
        {t("Received records")}<Network size={17} />
      </div>
      <div class="flow-metric-value">
        {data.current.records.toLocaleString(
          language === "uk" ? "uk-UA" : "en-GB",
        )}
      </div>
      <div class="metric-foot">{t("Selected filters")}</div>
    </div>
    <div class="metric">
      <div class="metric-label">
        {t("Retained observations")}<Database size={17} />
      </div>
      <div class="flow-metric-value">
        {data.retained_records.toLocaleString(
          language === "uk" ? "uk-UA" : "en-GB",
        )}
      </div>
      <div class="metric-foot">
        {t("Since")}
        {time(data.retained_since, language)}
      </div>
    </div>
  </div>
  {#if data.retained_records >= data.record_limit}<div class="limitations">
      {t(
        "The storage limit has been reached. Older observations are removed; historical comparisons may be incomplete.",
      )}
    </div>{/if}
  {#if data.current.sampling_unknown}<div class="panel-note standalone-note">
      {data.current.sampling_unknown}
      {t(
        "records do not provide a sampling rate. Reported flow counters are not scaled.",
      )}
    </div>{/if}
  {#if data.current.records === 0}<section class="panel empty-state">
      <Network size={32} />
      <h2>{t("No flow observations in this period")}</h2>
      <p>
        {t(
          "Add an allowed exporter, enable the collector, then configure your router to export flows to its address. No device traffic is inferred from host counters.",
        )}
      </p>
      <button class="button primary" onclick={onSources}>
        {t("Configure telemetry sources")}
      </button>
    </section>
  {:else}
    <section class="panel">
      <div class="panel-header">
        <div>
          <h2>{t("Observed traffic volume")}</h2>
          <p>
            {t(
              "Buckets use collector receipt time; exporter delivery can be delayed.",
            )}
          </p>
        </div>
        <div class="legend">
          <span class="legend-dot green-bg"></span>{t("Flow counters")}<span
            class="legend-dot blue-bg"
          ></span>{t("sFlow estimate")}
        </div>
      </div>
      {#if Chart}{#key light}<Chart
            samples={chartSamples}
            {light}
            valueUnit="bytes"
            seriesLabels={[t("Flow counters"), t("sFlow estimate")]}
          />{/key}{/if}
      <div class="chart-footer">
        <span>{t("Bytes per bucket")} · {data.bucket_secs}s</span><span>
          {time(data.from, language)} — {time(data.to, language)}
        </span>
      </div>
    </section>
    <section class="panel">
      <div class="panel-header">
        <div>
          <h2>{t("Top observed paths")}</h2>
          <p>
            {t(
              "Select an address to filter observations. These are communication paths, not physical links.",
            )}
          </p>
        </div>
      </div>
      <div class="flow-map-scroll">
        <FlowMap
          conversations={data.conversations}
          onSelect={selectEndpoint}
          sourceLabel={t("Sources")}
          destinationLabel={t("Destinations")}
        />
      </div>
    </section>
    <div class="two-column flow-summaries">
      <section class="panel">
        <div class="panel-header">
          <h2>{t("Traffic by endpoint")}</h2>
          <span class="badge">{t("Top 20")}</span>
        </div>
        <div class="table-scroll">
          <table>
            <thead>
              <tr>
                <th>{t("Endpoint")}</th><th>{t("Flow sent / received")}</th><th>
                  {t("Sample estimate sent / received")}
                </th>
              </tr>
            </thead><tbody>
              {#each data.endpoints as e}<tr>
                  <td>
                    <button
                      class="text-button mono"
                      onclick={() => selectEndpoint(e.address)}
                    >
                      {e.address}
                    </button>
                  </td><td class="mono">
                    {bytes(e.reported_sent)} / {bytes(e.reported_received)}
                  </td><td class="mono muted">
                    {bytes(e.estimated_sent)} / {bytes(e.estimated_received)}
                  </td>
                </tr>{/each}
            </tbody>
          </table>
        </div>
      </section>
      <section class="panel">
        <div class="panel-header">
          <h2>{t("Protocol distribution")}</h2>
          <span class="badge">{t("Top 32")}</span>
        </div>
        <div class="table-scroll">
          <table>
            <thead>
              <tr>
                <th>{t("IP protocol")}</th><th>{t("Flow counters")}</th><th>
                  {t("sFlow estimate")}
                </th>
              </tr>
            </thead><tbody>
              {#each data.protocols as p}<tr>
                  <td>{t(protocol(p.protocol))}</td><td class="mono">
                    {bytes(p.reported_bytes)}
                  </td><td class="mono muted">
                    {bytes(p.estimated_sample_bytes)}
                  </td>
                </tr>{/each}
            </tbody>
          </table>
        </div>
        <div class="panel-note">
          {t(
            "Protocol numbers are exported metadata. Applications are not identified from port numbers.",
          )}
        </div>
      </section>
    </div>
    <section class="panel">
      <div class="panel-header">
        <h2>{t("Flow records")}</h2>
        <span class="muted small-text">{t("Latest records first")}</span>
      </div>
      <div class="table-scroll">
        <table>
          <thead>
            <tr>
              <th>{t("Received")}</th><th>{t("Source endpoint")}</th><th>
                {t("Destination endpoint")}
              </th><th>{t("IP protocol")}</th><th>{t("Reported bytes")}</th><th>
                {t("Sampling")}
              </th><th>{t("Exporter / format")}</th>
            </tr>
          </thead><tbody>
            {#each data.records as f}<tr>
                <td class="muted small-text">
                  {time(f.timestamp, language)}
                </td><td>
                  <button
                    class="text-button mono"
                    onclick={() => selectEndpoint(f.src)}
                  >
                    {f.src}{f.src_port != null ? ` · ${f.src_port}` : ""}
                  </button>
                </td><td>
                  <button
                    class="text-button mono"
                    onclick={() => selectEndpoint(f.dst)}
                  >
                    {f.dst}{f.dst_port != null ? ` · ${f.dst_port}` : ""}
                  </button>
                </td><td>{t(protocol(f.protocol))}</td><td class="mono">
                  {bytes(f.bytes)}
                </td><td>
                  <span
                    class="badge"
                    class:ok={f.measurement === "flow" && f.sampling_rate === 1}
                  >
                    {f.measurement === "sample"
                      ? t("Packet sample")
                      : t("Flow counter")} · {f.sampling_rate
                      ? `1:${f.sampling_rate}`
                      : t("Unknown")}
                  </span>
                </td><td class="small-text">
                  {config?.collector.exporters.find(
                    (e) => e.id === f.exporter_id,
                  )?.name ?? f.exporter_address}<small class="record-format">
                    {f.format} · {t("Domain")}
                    {f.observation_domain}
                  </small>
                </td>
              </tr>{/each}
          </tbody>
        </table>
      </div>
      <div class="pagination">
        <span>
          {offset + 1}–{Math.min(
            offset + data.records.length,
            data.matched_records,
          )} / {data.matched_records}
        </span>
        <div>
          <button
            class="button"
            disabled={offset === 0 || busy}
            onclick={() => (offset = Math.max(0, offset - 50))}
            aria-label={t("Previous page")}
          >
            <ChevronLeft size={15} />
          </button><button
            class="button"
            disabled={offset + 50 >= data.matched_records || busy}
            onclick={() => (offset += 50)}
            aria-label={t("Next page")}
          >
            <ChevronRight size={15} />
          </button>
        </div>
      </div>
    </section>
  {/if}
  <div class="panel-note standalone-note">
    {t("Previous period")} · {bytes(data.previous.reported_bytes)}
    {t("flow counters")} · {bytes(data.previous.estimated_sample_bytes)}
    {t("sample estimates")}. {t(
      "Comparisons describe retained observations, not guaranteed network coverage.",
    )}
  </div>
{/if}
