<script lang="ts">
  import { Activity, LockKeyhole, Shield } from "lucide-svelte";
  import { request } from "@netpulse/api-client";
  import { uk } from "./i18n";

  let {
    language = "en",
    onSuccess,
    onLanguageChange,
  }: {
    language?: "en" | "uk";
    onSuccess: () => void;
    onLanguageChange: (lang: "en" | "uk") => void;
  } = $props();

  const t = (s: string) => (language === "uk" ? (uk[s] ?? s) : s);

  let username = $state("admin");
  let password = $state("");
  let busy = $state(false);
  let error = $state("");

  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    error = "";
    try {
      await request("auth_login", { username, password });
      password = "";
      onSuccess();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      busy = false;
    }
  }
</script>

<main class="login-shell">
  <section class="panel login-card">
    <div class="login-brand">
      <span class="brand-mark"><Activity size={23} strokeWidth={2.5} /></span>
      <div>
        <strong>VYNX NetPulse</strong>
        <small>{t("Authenticated remote access")}</small>
      </div>
      <select
        aria-label={t("Language")}
        value={language}
        onchange={(e) =>
          onLanguageChange(e.currentTarget.value === "uk" ? "uk" : "en")}
      >
        <option value="en">EN</option>
        <option value="uk">UK</option>
      </select>
    </div>

    <h1>{t("Sign in")}</h1>
    <p class="small-text">
      {t("Enter your administrator credentials to view host, agent and network telemetry.")}
    </p>

    {#if error}
      <div class="error-banner" role="alert">{error}</div>
    {/if}

    <form class="login-form" onsubmit={submit}>
      <label>
        {t("Username")}
        <input
          bind:value={username}
          autocomplete="username"
          required
          maxlength="64"
          spellcheck="false"
        />
      </label>
      <label>
        {t("Password")}
        <input
          type="password"
          bind:value={password}
          autocomplete="current-password"
          required
          maxlength="256"
        />
      </label>
      <button class="button primary" disabled={busy}>
        <LockKeyhole size={16} />{t(busy ? "Signing in…" : "Sign in")}
      </button>
    </form>

    <div class="login-foot small-text">
      <Shield size={14} />
      <span>{t("Session cookies use HttpOnly and SameSite=Strict.")}</span>
    </div>
  </section>
</main>

<style>
  .login-shell {
    min-height: 100vh;
    display: grid;
    place-items: center;
    padding: 24px;
  }
  .login-card {
    width: 100%;
    max-width: 420px;
    padding: 28px;
    margin: 0;
  }
  .login-brand {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 24px;
  }
  .login-brand > div {
    flex: 1;
  }
  .login-brand small {
    display: block;
    color: var(--muted);
    font-size: 12px;
  }
  .login-card h1 {
    font-size: 1.5rem;
    margin-bottom: 8px;
  }
  .login-form {
    display: flex;
    flex-direction: column;
    gap: 16px;
    margin: 20px 0;
  }
  .login-form label {
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--muted);
    font-size: 12px;
  }
  .login-form input {
    width: 100%;
  }
  .login-foot {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-top: 16px;
    border-top: 1px solid var(--border);
  }
</style>
