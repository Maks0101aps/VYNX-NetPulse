<script lang="ts">
  import { onMount } from "svelte";
  import { Plus, Trash2, Save, Bell, RefreshCw, Download } from "lucide-svelte";
  import {
    request,
    type AlertRule,
    type AlertStatus,
    type AlertEvent,
    type HostStatus,
  } from "@netpulse/api-client";
  import { time, download, csvCell } from "./telemetry/format";
  import { uk } from "./i18n";
  let { language = "en" }: { language?: string } = $props();
  const t = (s: string) => (language === "uk" ? (uk[s] ?? s) : s);
  const metricName = (s: AlertRule["metric"]) =>
    t(
      {
        cpu: "CPU utilization",
        memory: "Memory pressure",
        swap: "Swap usage",
        disk: "Disk capacity used",
      }[s],
    );
  const stateName = (s: string) =>
    t(
      {
        disabled: "Disabled",
        unknown: "Unknown",
        normal: "Normal",
        pending: "Pending",
        firing: "Firing",
        recovered: "Recovered",
        cancelled: "Cancelled",
      }[s] ?? s,
    );
  const percent = (v: number | null | undefined) =>
    v == null ? "—" : `${v.toFixed(1)}%`;
  let rules = $state<AlertRule[]>([]);
  let saved = $state("");
  let status = $state<AlertStatus | null>(null);
  let events = $state<AlertEvent[]>([]);
  let mounts = $state<string[]>([]);
  let cursors = $state<(number | undefined)[]>([undefined]);
  let error = $state("");
  let message = $state("");
  let loading = $state(false);
  let saving = $state(false);
  let ready = $state(false);
  let mounted = false;
  let generation = 0;
  const dirty = $derived(ready && JSON.stringify(rules) !== saved);
  async function load() {
    const token = ++generation;
    loading = true;
    try {
      const [current, history] = await Promise.all([
        request<AlertStatus>("alert_status"),
        request<AlertEvent[]>("alert_history", {
          before_id: cursors[cursors.length - 1],
          limit: 50,
        }),
      ]);
      if (!mounted || token !== generation) return;
      status = current;
      events = history;
      error = "";
      if (!ready || JSON.stringify(rules) === saved) {
        rules = current.rules.map((s) => ({ ...s.rule }));
        saved = JSON.stringify(rules);
        ready = true;
      }
    } catch (e) {
      if (mounted && token === generation)
        error = String(e instanceof Error ? e.message : e);
    } finally {
      if (mounted && token === generation) loading = false;
    }
  }
  async function save() {
    saving = true;
    error = "";
    message = "";
    try {
      await request("save_alert_rules", rules);
      saved = JSON.stringify(rules);
      message = t("Alert rules saved");
      await load();
    } catch (e) {
      error = String(e instanceof Error ? e.message : e);
    } finally {
      saving = false;
    }
  }
  function add() {
    rules.push({
      id: crypto.randomUUID(),
      name: "",
      enabled: false,
      metric: "cpu",
      mount: null,
      threshold: 85,
      recovery: 75,
      duration_secs: 30,
    });
    message = "";
  }
  function exportCsv() {
    const rows = [
      [
        "timestamp",
        "rule_id",
        "name",
        "metric",
        "mount",
        "transition",
        "value_percent",
        "threshold",
        "recovery",
      ],
      ...events.map((e) => [
        new Date(e.timestamp * 1000).toISOString(),
        e.rule_id,
        e.name,
        e.metric,
        e.mount,
        e.transition,
        e.value,
        e.threshold,
        e.recovery,
      ]),
    ];
    download(
      "netpulse-alert-page.csv",
      rows.map((r) => r.map(csvCell).join(",")).join("\r\n"),
      "text/csv;charset=utf-8",
    );
  }
  onMount(() => {
    mounted = true;
    void load();
    void request<HostStatus>("host_status")
      .then((s) => {
        if (mounted) mounts = s.sample?.disks.map((d) => d.mount) ?? [];
      })
      .catch(() => {});
    const tick = () => {
      if (!document.hidden && !loading && !saving) void load();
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
</script>

<div class="alerts-toolbar">
  <span class="badge">{t("Core host")}</span><span class="small-text">
    {t("Local rules · No external delivery")}
  </span>
  <div class="alert-actions">
    <button
      class="button"
      disabled={!ready || rules.length >= 32 || saving}
      onclick={add}
    >
      <Plus size={15} />{t("Add rule")}
    </button><button
      class="button primary"
      disabled={!dirty || saving}
      onclick={save}
    >
      <Save size={15} />{t("Save rules")}
    </button>
  </div>
</div>
<p class="alert-note small-text">
  {t(
    "Rules use fresh core-host measurements. The threshold must stay exceeded for the configured duration; recovery uses a lower threshold. Missing data is unknown, not healthy.",
  )}
</p>
{#if dirty}<p class="alert-unsaved" role="status">
    {t("Unsaved changes · Monitoring uses saved rules")}
  </p>{/if}
{#if message && !dirty}<p class="green" role="status">{message}</p>{/if}
{#if error || status?.error}<div class="error-banner" role="alert">
    {error || status?.error}
  </div>{/if}
{#if !ready}<div class="empty-state">
    {t("Loading…")}
  </div>{:else if !rules.length}<section class="panel empty-state">
    <Bell size={28} />
    <h2>{t("No alert rules")}</h2>
    <p>
      {t("Add a rule to monitor CPU, memory, swap or a selected filesystem.")}
    </p>
  </section>{/if}
{#each rules as rule, index (rule.id)}
  {@const live = status?.rules.find((s) => s.rule.id === rule.id)}
  <section class="panel alert-rule">
    <div class="panel-header">
      <strong>{rule.name || t("New alert rule")}</strong><span
        class="badge"
        class:alert-firing={live?.state === "firing"}
        class:alert-unknown={live?.state === "unknown"}
      >
        {live ? stateName(live.state) : t("Not saved")}
      </span><span class="small-text">{percent(live?.value)}</span><button
        class="icon-button"
        disabled={saving}
        aria-label={`${t("Remove rule")} ${index + 1}`}
        onclick={() => {
          rules = rules.filter((r) => r.id !== rule.id);
          message = "";
        }}
      >
        <Trash2 size={16} />
      </button>
    </div>
    <fieldset disabled={saving} class="alert-fields">
      <label>
        {t("Rule name")}<input
          aria-label={`${t("Rule name")} ${index + 1}`}
          maxlength="80"
          bind:value={rule.name}
          placeholder={t("CPU pressure")}
        />
      </label>
      <label>
        {t("Metric")}<select
          aria-label={`${t("Metric")} ${index + 1}`}
          value={rule.metric}
          onchange={(e) => {
            rule.metric = e.currentTarget.value as AlertRule["metric"];
            rule.mount = rule.metric === "disk" ? (mounts[0] ?? "") : null;
          }}
        >
          <option value="cpu">{t("CPU utilization")}</option><option
            value="memory"
          >
            {t("Memory pressure")}
          </option><option value="swap">{t("Swap usage")}</option><option
            value="disk"
          >
            {t("Disk capacity used")}
          </option>
        </select>
      </label>
      <label>
        {t("Trigger at (%)")}<input
          aria-label={`${t("Trigger at (%)")} ${index + 1}`}
          type="number"
          min="1"
          max="100"
          step="0.1"
          bind:value={rule.threshold}
        />
      </label>
      <label>
        {t("Recover at (%)")}<input
          aria-label={`${t("Recover at (%)")} ${index + 1}`}
          type="number"
          min="0"
          max="99.9"
          step="0.1"
          bind:value={rule.recovery}
        />
      </label>
      <label>
        {t("Duration (seconds)")}<input
          aria-label={`${t("Duration (seconds)")} ${index + 1}`}
          type="number"
          min="5"
          max="3600"
          bind:value={rule.duration_secs}
        />
      </label>
      <label class="alert-enable">
        <input
          aria-label={`${t("Enable rule")} ${index + 1}`}
          type="checkbox"
          bind:checked={rule.enabled}
        />{t("Enable rule")}
      </label>
      {#if rule.metric === "disk"}<label class="alert-mount">
          {t("Mount point")}<input
            aria-label={`${t("Mount point")} ${index + 1}`}
            list="alert-mounts"
            maxlength="1024"
            bind:value={rule.mount}
          />
        </label>{/if}
    </fieldset>
    {#if live?.firing_since}<p class="small-text alert-rule-note">
        {t("Firing since")}: {time(
          live.firing_since,
          language,
        )}{#if live.state === "unknown"}
          · {t("Waiting for fresh data")}{/if}
      </p>{:else if live?.pending_since}<p class="small-text alert-rule-note">
        {t("Pending since")}: {time(live.pending_since, language)}
      </p>{/if}
  </section>
{/each}
<datalist id="alert-mounts">
  {#each mounts as mount}<option value={mount}></option>{/each}
</datalist>
<section class="panel alert-history">
  <div class="panel-header">
    <h2>{t("Alert history")}</h2>
    <div class="alert-actions">
      <button
        class="button"
        disabled={loading}
        onclick={() => {
          cursors = [undefined];
          void load();
        }}
      >
        <RefreshCw size={14} />{t("Latest")}
      </button><button
        class="button"
        disabled={!events.length}
        onclick={exportCsv}
      >
        <Download size={14} />{t("Export page CSV")}
      </button>
    </div>
  </div>
  <div class="table-scroll">
    <table>
      <thead>
        <tr>
          <th>{t("Time")}</th><th>{t("Rule name")}</th><th>
            {t("Metric")}
          </th><th>{t("Transition")}</th><th>{t("Value")}</th><th>
            {t("Trigger / recovery")}
          </th>
        </tr>
      </thead><tbody>
        {#each events as event (event.id)}<tr>
            <td class="small-text">{time(event.timestamp, language)}</td><td>
              {event.name}
            </td><td>
              {metricName(event.metric)}{#if event.mount}<small
                  class="alert-history-mount mono"
                >
                  {event.mount}
                </small>{/if}
            </td><td>
              <span
                class="badge"
                class:alert-firing={event.transition === "firing"}
              >
                {stateName(event.transition)}
              </span>
            </td><td>{percent(event.value)}</td><td>
              {percent(event.threshold)} / {percent(event.recovery)}
            </td>
          </tr>{:else}<tr>
            <td colspan="6" class="small-text">
              {t("No alert transitions in this page")}
            </td>
          </tr>{/each}
      </tbody>
    </table>
  </div>
  <div class="alert-pagination">
    <button
      class="button"
      disabled={loading || cursors.length <= 1}
      onclick={() => {
        cursors = cursors.slice(0, -1);
        void load();
      }}
    >
      {t("Previous page")}
    </button><span class="small-text">{t("Page")} {cursors.length}</span><button
      class="button"
      disabled={loading || events.length < 50}
      onclick={() => {
        cursors = [...cursors, events[events.length - 1].id];
        void load();
      }}
    >
      {t("Older events")}
    </button>
  </div>
</section>
<p class="alert-note small-text">
  {t(
    "History retains up to 10,000 transitions within your retention setting. Editing or disabling a firing rule records cancellation. Restarting the core starts a fresh evaluation; clearing history preserves rules and current monitoring state.",
  )}
</p>
<p class="alert-note small-text">
  {t(
    "Desktop notifications follow the existing opt-in setting. Web keeps alerts in this dashboard; email, chat services and webhooks are not contacted.",
  )}
</p>

<style>
  .alerts-toolbar,
  .alert-actions,
  .alert-pagination {
    display: flex;
    gap: 12px;
    align-items: center;
    flex-wrap: wrap;
  }
  .alert-actions {
    margin-left: auto;
  }
  .alert-note {
    line-height: 1.7;
    margin: 14px 0 20px;
  }
  .alert-rule {
    margin-top: 16px;
  }
  .alert-rule .panel-header strong {
    flex: 1;
    overflow-wrap: anywhere;
    min-width: 0;
  }
  .alert-fields {
    border: 0;
    margin: 0;
    padding: 20px;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 18px;
  }
  .alert-fields label {
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--muted);
    font-size: 12px;
    min-width: 0;
  }
  .alert-fields input,
  .alert-fields select {
    width: 100%;
    min-width: 0;
  }
  .alert-fields .alert-enable {
    flex-direction: row;
    align-items: center;
    gap: 10px;
  }
  .alert-enable input {
    width: auto;
  }
  .alert-mount {
    grid-column: 1/-1;
  }
  .alert-unsaved {
    color: #c6a864;
    font-size: 13px;
    margin: 14px 0;
  }
  .alert-firing {
    color: #e59a80;
    border-color: #b66349;
  }
  .alert-unknown {
    color: var(--muted);
  }
  .alert-rule-note {
    padding: 0 20px 20px;
  }
  .alert-history {
    margin-top: 24px;
  }
  .alert-history-mount {
    display: block;
    max-width: 260px;
    overflow-wrap: anywhere;
    color: var(--muted);
  }
  .alert-pagination {
    padding: 16px 20px;
    justify-content: flex-end;
    border-top: 1px solid var(--border);
  }
  @media (max-width: 700px) {
    .alert-fields {
      grid-template-columns: repeat(2, minmax(0, 1fr));
      padding: 14px;
      gap: 14px;
    }
    .alert-history .panel-header {
      flex-wrap: wrap;
      gap: 12px;
    }
    .alert-history .alert-actions,
    .alerts-toolbar .alert-actions {
      margin-left: 0;
    }
    .alert-rule .panel-header {
      flex-wrap: wrap;
      gap: 10px;
    }
  }
</style>
