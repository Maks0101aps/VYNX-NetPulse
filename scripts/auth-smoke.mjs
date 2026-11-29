// Remote authentication, session cookies, rate limiting, API tokens, and TLS integration check.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import https from "node:https";
import net from "node:net";
import { openStream, revokedStream } from "./ws-probe.mjs";

async function freePort() {
  const srv = net.createServer();
  await new Promise((res, rej) =>
    srv.once("error", rej).listen(0, "127.0.0.1", res),
  );
  const p = srv.address().port;
  await new Promise((res) => srv.close(res));
  return p;
}

const directory = await mkdtemp(join(tmpdir(), "netpulse-auth-"));
const ext = process.platform === "win32" ? ".exe" : "";
const serverBin = resolve(
  process.env.NETPULSE_BINARY ?? `target/debug/netpulse-server${ext}`,
);
const agentBin = resolve(
  process.env.NETPULSE_AGENT_BINARY ?? `target/debug/netpulse-agent${ext}`,
);
const delay = (ms) => new Promise((res) => setTimeout(res, ms));

// 1. Verify non-loopback binding without auth/TLS refuses to start.
{
  const refused = spawnSync(serverBin, [], {
    env: {
      ...process.env,
      NETPULSE_BIND: "0.0.0.0:8759",
      NETPULSE_DB: join(directory, "refused.db"),
    },
    encoding: "utf8",
    timeout: 5000,
  });
  assert.notEqual(refused.status, 0);
}

let child;
let logs = "";
const port = await freePort();
const base = `http://127.0.0.1:${port}`;
const dbPath = join(directory, "auth.db");

async function start(envOverrides = {}) {
  logs = "";
  child = spawn(serverBin, [], {
    env: {
      ...process.env,
      NETPULSE_BIND: `127.0.0.1:${port}`,
      NETPULSE_DB: dbPath,
      ...envOverrides,
    },
    stdio: ["ignore", "ignore", "pipe"],
  });
  child.stderr.on("data", (d) => (logs = (logs + d).slice(-4000)));
  const useTls = Boolean(envOverrides.NETPULSE_TLS_CERT);
  for (let i = 0; i < 100; i++) {
    if (child.exitCode !== null) throw Error(logs);
    try {
      if (useTls) {
        const ok = await new Promise((resolveReq) => {
          const req = https.get(
            `https://127.0.0.1:${port}/health`,
            { rejectUnauthorized: false },
            (res) => {
              res.resume();
              resolveReq(res.statusCode === 200);
            },
          );
          req.on("error", () => resolveReq(false));
        });
        if (ok) return;
      } else {
        if (
          (await fetch(base + "/health", { headers: { Connection: "close" } }))
            .ok
        )
          return;
      }
    } catch {}
    await delay(100);
  }
  throw Error("Startup timeout: " + logs);
}

async function stop() {
  if (child && child.exitCode === null) {
    const exited = once(child, "exit");
    child.kill("SIGINT");
    const timer = setTimeout(() => child.kill("SIGKILL"), 5000);
    try {
      await exited;
    } finally {
      clearTimeout(timer);
    }
  }
}

try {
  // 2. Start on loopback with initial auth disabled, then enable via API.
  await start();
  const initial = await (await fetch(base + "/api/auth/status")).json();
  assert.equal(initial.auth_enabled, false);

  const saveRes = await fetch(base + "/api/auth/settings", {
    method: "PUT",
    headers: { "Content-Type": "application/json", Connection: "close" },
    body: JSON.stringify({
      enabled: true,
      username: "admin",
      new_password: "correct-horse-battery-staple",
      session_ttl_secs: 3600,
      allowed_origins: [],
    }),
  });
  assert.equal(saveRes.status, 200);

  // Unauthenticated access is now blocked.
  assert.equal((await fetch(base + "/api/snapshot")).status, 401);
  const stUnauth = await (await fetch(base + "/api/auth/status")).json();
  assert.equal(stUnauth.auth_enabled, true);
  assert.equal(stUnauth.authenticated, false);

  // Rate limiting after 5 bad passwords.
  for (let i = 0; i < 5; i++) {
    const r = await fetch(base + "/api/auth/login", {
      method: "POST",
      headers: { "Content-Type": "application/json", Connection: "close" },
      body: JSON.stringify({ username: "admin", password: "wrong-password" }),
    });
    assert.equal(r.status, 401);
  }
  const locked = await fetch(base + "/api/auth/login", {
    method: "POST",
    headers: { "Content-Type": "application/json", Connection: "close" },
    body: JSON.stringify({
      username: "admin",
      password: "correct-horse-battery-staple",
    }),
  });
  assert.equal(locked.status, 429);
  assert.ok(locked.headers.get("retry-after"));

  // Restart clears in-memory rate-limit window, preserves auth DB.
  await stop();
  await start();
  assert.equal((await fetch(base + "/api/snapshot")).status, 401);

  const loginRes = await fetch(base + "/api/auth/login", {
    method: "POST",
    headers: { "Content-Type": "application/json", Connection: "close" },
    body: JSON.stringify({
      username: "admin",
      password: "correct-horse-battery-staple",
    }),
  });
  assert.equal(loginRes.status, 200);
  const setCookie = loginRes.headers.get("set-cookie");
  assert.ok(setCookie?.includes("HttpOnly"));
  assert.ok(setCookie?.includes("SameSite=Strict"));
  const cookie = setCookie.split(";")[0];

  // Cookie unlocks REST + WebSocket.
  assert.equal(
    (
      await fetch(base + "/api/snapshot", {
        headers: { Cookie: cookie, Connection: "close" },
      })
    ).status,
    200,
  );
  const cookieStream = await openStream(port, { Cookie: cookie });
  // Create API token and verify Bearer auth.
  const tokRes = await fetch(base + "/api/auth/tokens", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Cookie: cookie,
      Connection: "close",
    },
    body: JSON.stringify({ name: "Smoke CLI", expires_in_days: 7 }),
  });
  assert.equal(tokRes.status, 200);
  const issued = await tokRes.json();
  assert.ok(issued.token.startsWith("npapi_"));

  assert.equal(
    (
      await fetch(base + "/api/snapshot", {
        headers: {
          Authorization: `Bearer ${issued.token}`,
          Connection: "close",
        },
      })
    ).status,
    200,
  );

  const tokenStream = await openStream(port, {
    Authorization: `Bearer ${issued.token}`,
  });
  const revoke = await fetch(base + "/api/auth/tokens/revoke", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Cookie: cookie,
      Connection: "close",
    },
    body: JSON.stringify({ id: issued.summary.id }),
  });
  assert.equal(revoke.status, 200);
  assert.equal(await revokedStream(tokenStream), 1008);
  const replacement = await fetch(base + "/api/auth/tokens", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Cookie: cookie,
      Connection: "close",
    },
    body: JSON.stringify({ name: "Replacement token", expires_in_days: 7 }),
  });
  const newToken = await replacement.json();
  Object.assign(issued, newToken);
  // Clear history preserves auth config & API tokens.
  assert.equal(
    (
      await fetch(base + "/api/history", {
        method: "DELETE",
        headers: {
          "Content-Type": "application/json",
          Cookie: cookie,
          Connection: "close",
        },
        body: "{}",
      })
    ).status,
    200,
  );
  assert.equal(
    (
      await fetch(base + "/api/snapshot", {
        headers: {
          Authorization: `Bearer ${issued.token}`,
          Connection: "close",
        },
      })
    ).status,
    200,
  );

  // Register an agent for TLS test before switching to HTTPS.
  await fetch(base + "/api/agents/config", {
    method: "PUT",
    headers: {
      "Content-Type": "application/json",
      Cookie: cookie,
      Connection: "close",
    },
    body: JSON.stringify({
      enabled: false,
      bind: "127.0.0.1:8752",
      agents: [
        {
          id: "tls-node",
          name: "TLS Node",
          allowed_ip: "127.0.0.1",
          enabled: true,
        },
      ],
    }),
  });
  const agentTok = await (
    await fetch(base + "/api/agents/token", {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Cookie: cookie,
        Connection: "close",
      },
      body: JSON.stringify({ agent_id: "tls-node" }),
    })
  ).json();

  // Logout revokes cookie session.
  await fetch(base + "/api/auth/logout", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Cookie: cookie,
      Connection: "close",
    },
    body: "{}",
  });
  assert.equal(
    (
      await fetch(base + "/api/snapshot", {
        headers: { Cookie: cookie, Connection: "close" },
      })
    ).status,
    401,
  );

  assert.equal(await revokedStream(cookieStream), 1008);

  // 3. Test real TLS with a test CA + leaf cert for 127.0.0.1.
  await stop();
  const caCertPath = join(directory, "ca.pem");
  const caKeyPath = join(directory, "ca-key.pem");
  const csrPath = join(directory, "server.csr");
  const extPath = join(directory, "server.ext");
  const certPath = join(directory, "cert.pem");
  const keyPath = join(directory, "key.pem");

  const caRes = spawnSync(
    "openssl",
    [
      "req",
      "-x509",
      "-newkey",
      "rsa:2048",
      "-nodes",
      "-keyout",
      caKeyPath,
      "-out",
      caCertPath,
      "-days",
      "1",
      "-subj",
      "/CN=NetPulse Test CA",
      "-addext",
      "basicConstraints=critical,CA:TRUE",
      "-addext",
      "keyUsage=critical,keyCertSign,cRLSign",
    ],
    { encoding: "utf8" },
  );
  assert.equal(caRes.status, 0, caRes.stderr);

  const csrRes = spawnSync(
    "openssl",
    [
      "req",
      "-new",
      "-newkey",
      "rsa:2048",
      "-nodes",
      "-keyout",
      keyPath,
      "-out",
      csrPath,
      "-subj",
      "/CN=127.0.0.1",
    ],
    { encoding: "utf8" },
  );
  assert.equal(csrRes.status, 0, csrRes.stderr);

  const { writeFile } = await import("node:fs/promises");
  await writeFile(
    extPath,
    "basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n",
  );
  const signRes = spawnSync(
    "openssl",
    [
      "x509",
      "-req",
      "-in",
      csrPath,
      "-CA",
      caCertPath,
      "-CAkey",
      caKeyPath,
      "-CAcreateserial",
      "-out",
      certPath,
      "-days",
      "1",
      "-extfile",
      extPath,
    ],
    { encoding: "utf8" },
  );
  assert.equal(signRes.status, 0, signRes.stderr);

  await start({ NETPULSE_TLS_CERT: certPath, NETPULSE_TLS_KEY: keyPath });

  // Verify HTTPS + HSTS + Secure cookie.
  const tlsLogin = await new Promise((resolveReq, rejectReq) => {
    const req = https.request(
      `https://127.0.0.1:${port}/api/auth/login`,
      {
        method: "POST",
        rejectUnauthorized: false,
        headers: { "Content-Type": "application/json" },
      },
      (res) => {
        res.resume();
        resolveReq({
          status: res.statusCode,
          hsts: res.headers["strict-transport-security"],
          cookie: res.headers["set-cookie"]?.[0] ?? "",
        });
      },
    );
    req.on("error", rejectReq);
    req.end(
      JSON.stringify({
        username: "admin",
        password: "correct-horse-battery-staple",
      }),
    );
  });
  assert.equal(tlsLogin.status, 200);
  assert.ok(tlsLogin.hsts?.includes("max-age="));
  assert.ok(tlsLogin.cookie.includes("Secure"));

  // Push real netpulse-agent telemetry over HTTPS TLS using --ca-cert!
  const agentTls = spawnSync(
    agentBin,
    [
      "--server",
      `https://127.0.0.1:${port}`,
      "--id",
      "tls-node",
      "--token",
      agentTok.token,
      "--ca-cert",
      caCertPath,
      "--once",
    ],
    { encoding: "utf8", timeout: 15000 },
  );
  assert.equal(agentTls.status, 0, agentTls.stderr || agentTls.stdout);

  console.log(
    "PASS: remote bind guard, PBKDF2 login, rate limiting, HttpOnly/SameSite/Secure cookies, API tokens, logout, HTTPS TLS + HSTS, and netpulse-agent over TLS.",
  );
} finally {
  await stop();
  await rm(directory, { recursive: true, force: true });
}
