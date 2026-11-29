<script lang="ts">
  import { onMount } from "svelte";
  import { Shield, KeyRound, Copy, Trash2, Check } from "lucide-svelte";
  import {
    request,
    desktop,
    type AuthStatus,
    type SessionSummary,
    type ApiTokenSummary,
    type ApiTokenIssued,
  } from "@netpulse/api-client";
  import { time } from "./telemetry/format";
  import { uk } from "./i18n";

  let {
    language = "en",
    onAuthUpdated,
  }: { language?: string; onAuthUpdated?: (st: AuthStatus) => void } = $props();
  const t = (s: string) => (language === "uk" ? (uk[s] ?? s) : s);

  let status = $state<AuthStatus | null>(null);
  let sessions = $state<SessionSummary[]>([]);
  let tokens = $state<ApiTokenSummary[]>([]);
  let enabled = $state(false);
  let username = $state("admin");
  let currentPassword = $state("");
  let newPassword = $state("");
  let sessionTtl = $state(43200);
  let allowedOriginsText = $state("");
  let tokenName = $state("");
  let tokenDays = $state("30");
  let issuedToken = $state<ApiTokenIssued | null>(null);
  let busy = $state(false);
  let error = $state("");
  let message = $state("");

  async function refresh() {
    try {
      const [st, sess, toks] = await Promise.all([
        request<AuthStatus>("auth_status"),
        request<SessionSummary[]>("auth_sessions"),
        request<ApiTokenSummary[]>("auth_tokens"),
      ]);
      status = st;
      enabled = st.auth_enabled;
      username = st.username ?? "admin";
      sessionTtl = st.session_ttl_secs;
      allowedOriginsText = st.allowed_origins.join(", ");
      sessions = sess;
      tokens = toks;
      onAuthUpdated?.(st);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    }
  }

  async function saveAuth(e: Event) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    error = "";
    message = "";
    try {
      await request("save_auth_settings", {
        enabled,
        username: username.trim(),
        current_password: currentPassword || null,
        new_password: newPassword || null,
        session_ttl_secs: Number(sessionTtl),
        allowed_origins: allowedOriginsText
          .split(",")
          .map((s) => s.trim())
          .filter(Boolean),
      });
      currentPassword = "";
      newPassword = "";
      message = t("Authentication settings saved");
      await refresh();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  async function issueToken(e: Event) {
    e.preventDefault();
    if (busy || !tokenName.trim()) return;
    busy = true;
    error = "";
    message = "";
    try {
      const days = tokenDays.trim() ? Number(tokenDays) : null;
      issuedToken = await request<ApiTokenIssued>("create_auth_token", {
        name: tokenName.trim(),
        expires_in_days: days,
      });
      tokenName = "";
      message = t("API token created");
      await refresh();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    void refresh();
  });
</script>

<section class="panel settings-panel remote-auth-panel">
  <div class="auth-header">
    <div>
      <h2>{t("Remote access & authentication")}</h2>
      <p class="small-text">
        {t(
          "Protect HTTP/WebSocket access with PBKDF2-SHA256 passwords, HttpOnly sessions, API tokens and TLS.",
        )}
      </p>
    </div>
    <div class="auth-badges">
      <span class="badge" class:ok={status?.auth_enabled}>
        {t(status?.auth_enabled ? "Auth enabled" : "Auth disabled")}
      </span>
      <span class="badge" class:ok={status?.tls_enabled}>
        {t(status?.tls_enabled ? "TLS active" : "Plain HTTP")}
      </span>
      <span class="badge">
        {t(status?.remote_mode ? "Remote bind" : "Loopback bind")}
      </span>
    </div>
  </div>

  {#if desktop}
    <p class="small-text">
      {t(
        "Desktop runs an embedded local core without an HTTP server. Remote authentication applies to netpulse-server.",
      )}
    </p>
  {/if}

  {#if error}<div class="error-banner" role="alert">{error}</div>{/if}
  {#if message}<div class="success-banner" role="status">
      <Shield size={16} />{message}
    </div>{/if}

  <form class="auth-form" onsubmit={saveAuth}>
    <label class="checkbox-label">
      <span>{t("Require authentication")}</span>
      <input
        type="checkbox"
        bind:checked={enabled}
        disabled={status?.remote_mode}
      />
    </label>
    <div class="auth-grid">
      <label>
        {t("Username")}
        <input
          bind:value={username}
          maxlength="64"
          required
          spellcheck="false"
        />
      </label>
      <label>
        {t("Session lifetime (seconds)")}
        <input type="number" min="300" max="604800" bind:value={sessionTtl} />
      </label>
      {#if status?.auth_enabled}
        <label>
          {t("Current password")}
          <input
            type="password"
            bind:value={currentPassword}
            required
            autocomplete="current-password"
          />
        </label>
      {/if}
      <label>
        {t(
          status?.has_password
            ? "New password (optional)"
            : "Password (8+ characters)",
        )}
        <input
          type="password"
          bind:value={newPassword}
          minlength="8"
          maxlength="256"
          required={enabled && !status?.has_password}
          autocomplete="new-password"
        />
      </label>
    </div>
    <label>
      {t("Allowed remote origins (comma-separated, optional)")}
      <input
        bind:value={allowedOriginsText}
        placeholder="https://netpulse.example.com:8750"
        spellcheck="false"
      />
    </label>
    <button class="button primary" disabled={busy}>
      <Check size={15} />{t("Save authentication")}
    </button>
  </form>

  <div class="auth-subpanel">
    <h3>{t("Personal API tokens")}</h3>
    {#if issuedToken}
      <div class="token-issued" role="status">
        <div>
          <strong>{issuedToken.summary.name}</strong>
          <p class="small-text">
            {t("Copy this API token now; only its SHA-256 hash is stored.")}
          </p>
        </div>
        <div class="token-row">
          <code class="mono">{issuedToken.token}</code>
          <button
            class="button"
            onclick={() => navigator.clipboard?.writeText(issuedToken!.token)}
          >
            <Copy size={14} />{t("Copy token")}
          </button>
        </div>
      </div>
    {/if}
    <form class="token-create" onsubmit={issueToken}>
      <input
        bind:value={tokenName}
        placeholder={t("Automation / CLI token name")}
        maxlength="80"
        required
      />
      <input
        type="number"
        min="1"
        max="365"
        bind:value={tokenDays}
        placeholder={t("Days")}
      />
      <button class="button" disabled={busy || !status?.auth_enabled}>
        <KeyRound size={14} />{t("Create API token")}
      </button>
    </form>
    {#if tokens.length}
      <div class="table-scroll">
        <table>
          <thead>
            <tr>
              <th>{t("Name")}</th>
              <th>{t("Prefix")}</th>
              <th>{t("Last used")}</th>
              <th>{t("Expires")}</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {#each tokens as tok (tok.id)}
              <tr>
                <td>{tok.name}</td>
                <td class="mono">{tok.prefix}…</td>
                <td class="small-text">{time(tok.last_used_at, language)}</td>
                <td class="small-text">
                  {tok.expires_at ? time(tok.expires_at, language) : t("Never")}
                </td>
                <td>
                  <button
                    class="icon-button"
                    aria-label={t("Revoke token")}
                    onclick={async () => {
                      await request("revoke_auth_token", { id: tok.id });
                      await refresh();
                    }}
                  >
                    <Trash2 size={15} />
                  </button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </div>

  {#if sessions.length}
    <div class="auth-subpanel">
      <h3>{t("Active sessions")}</h3>
      <div class="table-scroll">
        <table>
          <thead>
            <tr>
              <th>{t("Username")}</th>
              <th>{t("IP address")}</th>
              <th>{t("Last seen")}</th>
              <th>{t("Expires")}</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {#each sessions as s (s.id)}
              <tr>
                <td>
                  {s.username}
                  {#if s.current}<span class="badge ok">
                      {t("Current")}
                    </span>{/if}
                </td>
                <td class="mono">{s.peer_ip ?? "—"}</td>
                <td class="small-text">{time(s.last_used_at, language)}</td>
                <td class="small-text">{time(s.expires_at, language)}</td>
                <td>
                  <button
                    class="icon-button"
                    aria-label={t("Revoke session")}
                    onclick={async () => {
                      await request("revoke_auth_session", { id: s.id });
                      await refresh();
                    }}
                  >
                    <Trash2 size={15} />
                  </button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </div>
  {/if}

  <div class="auth-subpanel small-text">
    <strong>{t("Remote TLS server command")}</strong>
    <code class="mono cmd-snippet">
      NETPULSE_BIND=0.0.0.0:8750 NETPULSE_TLS_CERT=cert.pem
      NETPULSE_TLS_KEY=key.pem netpulse-server
    </code>
  </div>
</section>

<style>
  .remote-auth-panel {
    grid-column: 1 / -1;
  }
  .auth-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 16px;
    flex-wrap: wrap;
    margin-bottom: 16px;
  }
  .auth-badges {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .auth-form {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin-bottom: 20px;
  }
  .auth-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 14px;
  }
  .auth-form label {
    display: flex;
    flex-direction: column;
    gap: 6px;
    color: var(--muted);
    font-size: 12px;
  }
  .auth-form .checkbox-label {
    flex-direction: row;
    align-items: center;
    gap: 10px;
  }
  .auth-subpanel {
    border-top: 1px solid var(--border);
    padding-top: 16px;
    margin-top: 16px;
  }
  .auth-subpanel h3 {
    font-size: 14px;
    margin: 0 0 12px;
  }
  .token-create {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
    margin-bottom: 12px;
  }
  .token-create input:first-child {
    flex: 1;
    min-width: 180px;
  }
  .token-create input[type="number"] {
    width: 100px;
  }
  .token-issued {
    border: 1px solid #246957;
    border-radius: 6px;
    padding: 12px;
    margin-bottom: 12px;
  }
  .token-row,
  .cmd-snippet {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 8px;
    flex-wrap: wrap;
  }
  .token-row code,
  .cmd-snippet {
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 5px;
    background: var(--input);
    overflow-wrap: anywhere;
    font-size: 12px;
    display: block;
  }
  @media (max-width: 700px) {
    .auth-grid {
      grid-template-columns: 1fr;
    }
  }
</style>
