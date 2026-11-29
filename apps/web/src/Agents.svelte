<script lang="ts">
  import { onMount } from "svelte";
  import {
    Plus,
    Trash2,
    Save,
    KeyRound,
    RefreshCw,
    Server,
    Copy,
    Shield,
    Download,
  } from "lucide-svelte";
  import {
    request,
    type AgentReceiverPublicConfig,
    type AgentConfigUpdate,
    type AgentStatus,
    type AgentTokenIssued,
    type HostHistoryPoint,
  } from "@netpulse/api-client";
  import {
    bytes,
    rate,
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

  let config = $state<AgentConfigUpdate | null>(null);
  let publicConfig = $state<AgentReceiverPublicConfig | null>(null);
  let status = $state<AgentStatus | null>(null);
  let saved = $state("");
  let issuedToken = $state<AgentTokenIssued | null>(null);
  let selectedId = $state("");
  let historySeconds = $state(3600);
  let history = $state<HostHistoryPoint[]>([]);
  let Chart = $state<any>(null);
  let busy = $state(false);
  let polling = false;
  let mounted = false;
  let error = $state("");
  let message = $state("");
  let historyGen = 0;

  const dirty = $derived(config != null && JSON.stringify(config) !== saved);
  const selectedNode = $derived(
    status?.agents.find((a) => a.agent.id === selectedId) ?? null,
  );
  const percent = (n: number | null | undefined) =>
    n == null ? t("Unavailable") : `${n.toFixed(1)}%`;
  const capacity = (
    total: number | null | undefined,
    available: number | null | undefined,
  ) =>
    total && available != null && available <= total
      ? ((total - available) / total) * 100
      : null;

  const chartSamples = $derived(
    history.map((s) => ({
      timestamp: s.timestamp,
      download: s.cpu_percent,
      upload: s.memory_percent,
      latency: null,
    })),
  );

  function toUpdate(pub: AgentReceiverPublicConfig): AgentConfigUpdate {
    return {
      enabled: pub.enabled,
      bind: pub.bind,
      agents: pub.agents.map((a) => ({
        id: a.id,
        name: a.name,
        allowed_ip: a.allowed_ip,
        enabled: a.enabled,
      })),
    };
  }

  async function refreshStatus() {
    if (polling || !mounted) return;
    polling = true;
    try {
      const next = await request<AgentStatus>("agent_status");
      if (mounted) status = next;
    } catch (e) {
      if (mounted) error = String(e instanceof Error ? e.message : e);
    } finally {
      polling = false;
    }
  }

  async function loadHistory(agentId = selectedId, seconds = historySeconds) {
    const token = ++historyGen;
    if (!agentId) return;
    try {
      const points = await request<HostHistoryPoint[]>("agent_history", {
        agent_id: agentId,
        seconds,
      });
      if (mounted && token === historyGen) history = points;
      if (!Chart) Chart = (await import("@netpulse/ui/Chart.svelte")).default;
    } catch (e) {
      if (mounted && token === historyGen)
        error = String(e instanceof Error ? e.message : e);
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

  async function save() {
    if (!config) return;
    const draft = structuredClone($state.snapshot(config));
    for (const a of draft.agents) {
      if (a.allowed_ip === "") a.allowed_ip = null;
    }
    const updated = await request<AgentReceiverPublicConfig>(
      "save_agent_config",
      draft,
    );
    publicConfig = updated;
    config = toUpdate(updated);
    saved = JSON.stringify(config);
    message = t("Agent configuration saved");
    await refreshStatus();
  }

  function addAgent() {
    if (!config) return;
    const shortId =
      "agent-" + crypto.randomUUID().replaceAll("-", "").slice(0, 8);
    config.agents.push({
      id: shortId,
      name: "",
      allowed_ip: null,
      enabled: true,
    });
  }

  function isSaved(id: string) {
    if (!saved || !config) return false;
    const prev = (JSON.parse(saved) as AgentConfigUpdate).agents.find(
      (a) => a.id === id,
    );
    const cur = config.agents.find((a) => a.id === id);
    return Boolean(prev && cur && JSON.stringify(prev) === JSON.stringify(cur));
  }

  function exportHistoryCsv() {
    if (!selectedId || !history.length) return;
    const rows = [
      [
        "timestamp",
        "agent_id",
        "cpu_percent",
        "memory_percent",
        "swap_percent",
      ],
      ...history.map((s) => [
        new Date(s.timestamp * 1000).toISOString(),
        selectedId,
        s.cpu_percent,
        s.memory_percent,
        s.swap_percent,
      ]),
    ];
    download(
      `netpulse-agent-${selectedId}.csv`,
      rows.map((r) => r.map(csvCell).join(",")).join("\r\n"),
      "text/csv;charset=utf-8",
    );
  }

  onMount(() => {
    mounted = true;
    void action(async () => {
      const [cfg, st] = await Promise.all([
        request<AgentReceiverPublicConfig>("agent_config"),
        request<AgentStatus>("agent_status"),
      ]);
      if (mounted) {
        publicConfig = cfg;
        config = toUpdate(cfg);
        saved = JSON.stringify(config);
        status = st;
        if (st.agents.length) {
          selectedId = st.agents[0].agent.id;
          void loadHistory(selectedId, historySeconds);
        }
      }
    });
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
{#if issuedToken}
  <section class="panel token-banner" role="status">
    <div class="panel-header">
      <div>
        <h2>
          {t("One-time agent token")} ·
          <span class="mono">{issuedToken.agent_id}</span>
        </h2>
        <p>
          {t(
            "Copy this token now. Only its SHA-256 hash is stored in SQLite; it cannot be shown again.",
          )}
        </p>
      </div>
      <button
        class="button"
        onclick={() => navigator.clipboard?.writeText(issuedToken!.token)}
      >
        <Copy size={14} />{t("Copy token")}
      </button>
    </div>
    <div class="token-body">
      <code class="mono token-value">{issuedToken.token}</code>
      <code class="mono token-cmd">
        netpulse-agent --server http://127.0.0.1:8750 --id {issuedToken.agent_id}
        --token {issuedToken.token}
      </code>
    </div>
  </section>
{/if}

<div class="agents-toolbar">
  <span class="badge">{t("Remote agents")}</span>
  <span class="small-text">
    {t(
      "Token-authenticated push telemetry from lightweight netpulse-agent nodes.",
    )}
  </span>
  <div class="agent-actions">
    <button
      class="button"
      disabled={busy || !config || config.agents.length >= 64}
      onclick={addAgent}
    >
      <Plus size={15} />{t("Add agent")}
    </button>
    <button
      class="button primary"
      disabled={busy || !dirty}
      onclick={() => action(save)}
    >
      <Save size={15} />{t("Save configuration")}
    </button>
  </div>
</div>

{#if !config}
  <div class="empty-state">
    <RefreshCw size={24} />{t("Loading…")}
  </div>
{:else}
  <section class="panel agent-panel">
    <div class="panel-header">
      <div>
        <h2>{t("Dedicated agent ingest listener")}</h2>
        <p>
          {t(
            "The dedicated HTTP listener is loopback-only. Remote agents use the server HTTPS endpoint /api/agents/ingest or an SSH tunnel.",
          )}
        </p>
      </div>
      <span class="badge" class:ok={status?.receiver_state === "listening"}>
        {t(statusName(status?.receiver_state ?? "disabled"))}
      </span>
    </div>
    <div class="agent-receiver-grid">
      <label class="checkbox-label">
        <span>{t("Enable dedicated listener")}</span>
        <input type="checkbox" bind:checked={config.enabled} />
      </label>
      <label>
        {t("Listen address")}
        <input
          aria-label={t("Listen address")}
          bind:value={config.bind}
          placeholder="127.0.0.1:8751"
          spellcheck="false"
        />
      </label>
      <div class="receiver-meta small-text">
        <span>
          {t("Active socket")}:
          <strong class="mono">{status?.receiver_bind ?? "—"}</strong>
        </span>
        <span>
          {t("Rejected reports")}:
          <strong>{status?.rejected_reports ?? 0}</strong>
        </span>
      </div>
    </div>
    {#if status?.receiver_error}
      <div class="error-banner" role="alert">{status.receiver_error}</div>
    {/if}
  </section>

  {#if config.agents.length === 0}
    <section class="panel empty-state">
      <Server size={28} />
      <h2>{t("No remote agents")}</h2>
      <p>
        {t(
          "Add an agent, save the configuration, issue a bearer token, and run netpulse-agent on the remote host.",
        )}
      </p>
    </section>
  {/if}

  {#each config.agents as agent, index (agent.id)}
    {@const pub = publicConfig?.agents.find((a) => a.id === agent.id)}
    {@const live = status?.agents.find((a) => a.agent.id === agent.id)}
    <section class="panel agent-panel">
      <div class="panel-header">
        <div>
          <strong>{agent.name || agent.id}</strong>
          <span class="badge" class:ok={live?.state === "online"}>
            {t(
              {
                disabled: "Disabled",
                waiting: "Waiting",
                online: "Online",
                stale: "Stale",
              }[live?.state ?? "waiting"] ?? "Waiting",
            )}
          </span>
          {#if pub?.has_token}
            <span class="badge ok mono">{pub.token_prefix ?? "token"}…</span>
          {:else}
            <span class="badge">{t("No token")}</span>
          {/if}
        </div>
        <div class="agent-actions">
          {#if live?.host}
            <button
              class="text-button"
              onclick={() => {
                selectedId = agent.id;
                void loadHistory(agent.id, historySeconds);
              }}
            >
              {t("History")}
            </button>
          {/if}
          <button
            class="icon-button"
            disabled={busy}
            aria-label={`${t("Remove agent")} ${index + 1}`}
            onclick={() => {
              if (!config) return;
              config.agents = config.agents.filter((a) => a.id !== agent.id);
              if (selectedId === agent.id) selectedId = "";
            }}
          >
            <Trash2 size={16} />
          </button>
        </div>
      </div>

      <div class="agent-fields">
        <label>
          {t("Agent ID")}
          <input
            aria-label={`${t("Agent ID")} ${index + 1}`}
            bind:value={agent.id}
            maxlength="48"
            spellcheck="false"
          />
        </label>
        <label>
          {t("Agent name")}
          <input
            aria-label={`${t("Agent name")} ${index + 1}`}
            bind:value={agent.name}
            maxlength="80"
            placeholder={t("Web server 01")}
          />
        </label>
        <label>
          {t("Allowed source IP (optional)")}
          <input
            aria-label={`${t("Allowed source IP (optional)")} ${index + 1}`}
            value={agent.allowed_ip ?? ""}
            oninput={(e) =>
              (agent.allowed_ip = e.currentTarget.value.trim() || null)}
            placeholder="192.0.2.10"
            spellcheck="false"
          />
        </label>
        <label class="checkbox-label">
          <span>{t("Enable agent")}</span>
          <input type="checkbox" bind:checked={agent.enabled} />
        </label>
      </div>

      <div class="agent-token-bar">
        <button
          class="button"
          disabled={busy || !isSaved(agent.id)}
          onclick={() =>
            action(async () => {
              issuedToken = await request<AgentTokenIssued>(
                "agent_issue_token",
                { agent_id: agent.id },
              );
              publicConfig =
                await request<AgentReceiverPublicConfig>("agent_config");
              await refreshStatus();
              message = t("Agent token generated");
            })}
        >
          <KeyRound size={15} />
          {pub?.has_token ? t("Rotate token") : t("Generate token")}
        </button>
        {#if pub?.has_token}
          <button
            class="text-button"
            disabled={busy || !isSaved(agent.id)}
            onclick={() =>
              action(async () => {
                await request("agent_revoke_token", { agent_id: agent.id });
                if (issuedToken?.agent_id === agent.id) issuedToken = null;
                publicConfig =
                  await request<AgentReceiverPublicConfig>("agent_config");
                await refreshStatus();
                message = t("Agent token revoked");
              })}
          >
            {t("Revoke token")}
          </button>
        {/if}
        {#if !isSaved(agent.id)}
          <span class="small-text">
            {t("Save configuration before issuing a token.")}
          </span>
        {/if}
      </div>

      {#if live?.host}
        <div class="agent-metrics-strip">
          <div>
            <span>{t("Hostname")}</span>
            <strong class="mono">{live.host.hostname ?? "—"}</strong>
          </div>
          <div>
            <span>{t("CPU utilization")}</span>
            <strong>{percent(live.host.cpu_percent)}</strong>
          </div>
          <div>
            <span>{t("Memory pressure")}</span>
            <strong>
              {percent(
                capacity(live.host.memory_total, live.host.memory_available),
              )}
            </strong>
          </div>
          <div>
            <span>{t("Last received")}</span>
            <strong class="small-text">{time(live.last_seen, language)}</strong>
          </div>
          <div>
            <span>{t("Reports")}</span>
            <strong>{live.reports_received}</strong>
          </div>
        </div>
      {/if}
    </section>
  {/each}

  {#if selectedNode?.host}
    <section class="panel">
      <div class="panel-header">
        <div>
          <h2>{t("Agent resource history")} · {selectedNode.agent.name}</h2>
          <p class="mono">
            {selectedNode.host.os ?? t("Unavailable")} · {selectedNode.peer_ip ??
              "—"} · v{selectedNode.agent_version ?? "?"}
          </p>
        </div>
        <div class="agent-actions">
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
            onclick={exportHistoryCsv}
          >
            <Download size={14} />CSV
          </button>
        </div>
      </div>
      <div class="agent-chart">
        {#if Chart}
          {#key `${selectedId}-${language}-${light}`}
            <Chart
              samples={chartSamples}
              {light}
              valueUnit="percent"
              seriesLabels={[t("CPU"), t("Memory")]}
              chartLabel={t("Agent resource history")}
              missing={t("Unavailable")}
              empty={t("Waiting for measurements")}
            />
          {/key}
        {/if}
      </div>
      {#if selectedNode.interfaces.length}
        <div class="table-scroll">
          <table>
            <thead>
              <tr>
                <th>{t("Interface")}</th>
                <th>{t("Status")}</th>
                <th>{t("Download")}</th>
                <th>{t("Upload")}</th>
                <th>{t("Total received")}</th>
                <th>{t("Total transmitted")}</th>
              </tr>
            </thead>
            <tbody>
              {#each selectedNode.interfaces as item}
                <tr>
                  <td class="mono">{item.name}</td>
                  <td>
                    <span class="badge" class:ok={item.status === "online"}>
                      {t(item.status)}
                    </span>
                  </td>
                  <td class="mono green">{rate(item.download)}</td>
                  <td class="mono blue">{rate(item.upload)}</td>
                  <td class="mono">{bytes(item.received)}</td>
                  <td class="mono">{bytes(item.transmitted)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
      {#if selectedNode.containers?.containers.length}
        <div class="table-scroll">
          <table>
            <thead>
              <tr>
                <th>{t("Container")}</th>
                <th>{t("Image")}</th>
                <th>{t("Status")}</th>
                <th>{t("CPU")}</th>
                <th>{t("Memory")}</th>
              </tr>
            </thead>
            <tbody>
              {#each selectedNode.containers.containers as c (c.id)}
                <tr>
                  <td class="mono">{c.name}</td>
                  <td class="mono small-text">{c.image}</td>
                  <td>
                    <span class="badge" class:ok={c.state === "running"}>
                      {c.state}
                    </span>
                  </td>
                  <td class="mono">
                    {c.cpu_percent == null
                      ? "—"
                      : `${c.cpu_percent.toFixed(1)}%`}
                  </td>
                  <td class="mono">{bytes(c.memory_usage)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  {/if}
{/if}

<style>
  .agents-toolbar,
  .agent-actions,
  .agent-token-bar {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .agents-toolbar {
    margin-bottom: 16px;
  }
  .agent-actions {
    margin-left: auto;
  }
  .agent-panel {
    margin-bottom: 16px;
  }
  .agent-panel .panel-header > div:first-child {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .agent-receiver-grid,
  .agent-fields {
    padding: 0 20px 18px;
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 16px;
    align-items: end;
  }
  .agent-receiver-grid label,
  .agent-fields label {
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--muted);
    font-size: 12px;
    min-width: 0;
  }
  .agent-receiver-grid .checkbox-label,
  .agent-fields .checkbox-label {
    flex-direction: row;
    align-items: center;
    gap: 10px;
    padding-bottom: 8px;
  }
  .receiver-meta {
    display: flex;
    flex-direction: column;
    gap: 6px;
    grid-column: span 2;
  }
  .agent-token-bar {
    padding: 0 20px 18px;
  }
  .token-banner {
    border-color: #246957;
    margin-bottom: 16px;
  }
  .token-body {
    padding: 0 20px 18px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .token-value,
  .token-cmd {
    display: block;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--input);
    overflow-wrap: anywhere;
    font-size: 12px;
  }
  .agent-metrics-strip {
    display: grid;
    grid-template-columns: repeat(5, minmax(0, 1fr));
    gap: 12px;
    padding: 14px 20px;
    border-top: 1px solid var(--border);
  }
  .agent-metrics-strip span {
    display: block;
    font-size: 11px;
    color: var(--muted);
    margin-bottom: 4px;
  }
  .agent-chart {
    padding: 10px 18px 16px;
    min-height: 240px;
  }
  @media (max-width: 900px) {
    .agent-receiver-grid,
    .agent-fields,
    .agent-metrics-strip {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .receiver-meta {
      grid-column: 1 / -1;
    }
  }
</style>
