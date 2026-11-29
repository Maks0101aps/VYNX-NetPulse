// Real netpulse-agent integration check against netpulse-server and disposable SQLite.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import net from "node:net";

async function freePort() {
  const srv = net.createServer();
  await new Promise((res, rej) =>
    srv.once("error", rej).listen(0, "127.0.0.1", res),
  );
  const p = srv.address().port;
  await new Promise((res) => srv.close(res));
  return p;
}

const directory = await mkdtemp(join(tmpdir(), "netpulse-agents-"));
const port = await freePort();
const agentPort = await freePort();
const base = `http://127.0.0.1:${port}/api/`;
const ext = process.platform === "win32" ? ".exe" : "";
const serverBin = resolve(
  process.env.NETPULSE_BINARY ?? `target/debug/netpulse-server${ext}`,
);
const agentBin = resolve(
  process.env.NETPULSE_AGENT_BINARY ?? `target/debug/netpulse-agent${ext}`,
);
let child;
let logs = "";
const delay = (ms) => new Promise((res) => setTimeout(res, ms));

async function start() {
  child = spawn(serverBin, [], {
    env: {
      ...process.env,
      NETPULSE_BIND: `127.0.0.1:${port}`,
      NETPULSE_DB: join(directory, "agents.db"),
    },
    stdio: ["ignore", "ignore", "pipe"],
  });
  child.stderr.on("data", (d) => (logs = (logs + d).slice(-4000)));
  for (let i = 0; i < 100; i++) {
    if (child.exitCode !== null) throw Error(logs);
    try {
      if (
        (
          await fetch(base.replace("/api/", "/health"), {
            headers: { Connection: "close" },
          })
        ).ok
      )
        return;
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

async function api(path, method = "GET", data) {
  const response = await fetch(base + path, {
    method,
    headers: {
      Connection: "close",
      ...(method === "GET" ? {} : { "Content-Type": "application/json" }),
    },
    body: method === "GET" ? undefined : JSON.stringify(data ?? {}),
  });
  assert.equal(
    response.status,
    200,
    `${method} ${path}: ${await (response.status === 200 ? Promise.resolve("") : response.text())}`,
  );
  return response.json();
}

try {
  for (const server of [
    "http://192.0.2.1:8750",
    "https://tester:marker-secret@example.invalid",
  ]) {
    const refused = spawnSync(
      agentBin,
      ["--server", server, "--id", "test", "--token", "npag_test", "--once"],
      { encoding: "utf8", timeout: 5000 },
    );
    assert.notEqual(refused.status, 0);
    assert.ok(!refused.stderr.includes("marker-secret"));
    assert.ok(refused.stderr.includes("HTTPS"));
  }
  await start();
  const initial = await api("agents/config");
  assert.equal(initial.enabled, false);
  assert.deepEqual(initial.agents, []);

  // Configure dedicated agent listener + one agent restricted to loopback.
  const cfg = await api("agents/config", "PUT", {
    enabled: true,
    bind: `127.0.0.1:${agentPort}`,
    agents: [
      {
        id: "edge-local",
        name: "Local Edge Test",
        allowed_ip: "127.0.0.1",
        enabled: true,
      },
    ],
  });
  assert.equal(cfg.enabled, true);
  assert.equal(cfg.agents[0].has_token, false);

  const issued = await api("agents/token", "POST", { agent_id: "edge-local" });
  assert.ok(issued.token.startsWith("npag_"));

  // Reject unauthenticated ingest on main server.
  const unauth = await fetch(base + "agents/ingest", {
    method: "POST",
    headers: { "Content-Type": "application/json", Connection: "close" },
    body: "{}",
  });
  assert.equal(unauth.status, 401);

  // Run real netpulse-agent --once against the main server.
  const res1 = spawnSync(
    agentBin,
    [
      "--server",
      `http://127.0.0.1:${port}`,
      "--id",
      "edge-local",
      "--token",
      issued.token,
      "--once",
    ],
    { encoding: "utf8", timeout: 15000 },
  );
  assert.equal(res1.status, 0, res1.stderr || res1.stdout);

  // Also test real netpulse-agent --once against the dedicated agent listener port.
  const res2 = spawnSync(
    agentBin,
    [
      "--server",
      `http://127.0.0.1:${agentPort}`,
      "--id",
      "edge-local",
      "--token",
      issued.token,
      "--once",
    ],
    { encoding: "utf8", timeout: 15000 },
  );
  assert.equal(res2.status, 0, res2.stderr || res2.stdout);

  const status = await api("agents");
  assert.equal(status.receiver_state, "listening");
  assert.equal(status.agents[0].state, "online");
  assert.equal(status.agents[0].reports_received, 2);
  assert.ok(status.agents[0].host.logical_cpus > 0);
  assert.ok(status.agents[0].host.cpu_percent >= 0);

  const history = await api("agents/history?agent_id=edge-local&seconds=3600");
  assert.ok(history.length >= 1);

  // Restart persistence: config & history survive restart.
  await stop();
  await start();
  const restarted = await api("agents");
  assert.equal(restarted.receiver_state, "listening");
  assert.equal(restarted.agents[0].agent.has_token, true);
  assert.ok(
    (await api("agents/history?agent_id=edge-local&seconds=3600")).length >= 1,
  );

  // Revoke token and verify agent is rejected.
  await api("agents/revoke", "POST", { agent_id: "edge-local" });
  const res3 = spawnSync(
    agentBin,
    [
      "--server",
      `http://127.0.0.1:${port}`,
      "--id",
      "edge-local",
      "--token",
      issued.token,
      "--once",
    ],
    { encoding: "utf8", timeout: 15000 },
  );
  assert.notEqual(res3.status, 0);

  // Clear history preserves agent config while removing samples.
  await api("history", "DELETE");
  assert.deepEqual(
    await api("agents/history?agent_id=edge-local&seconds=3600"),
    [],
  );
  assert.equal((await api("agents/config")).agents.length, 1);

  console.log(
    "PASS: netpulse-agent --once real OS telemetry, bearer token auth, dedicated listener, restart persistence, revocation and history clearing.",
  );
} finally {
  await stop();
  await rm(directory, { recursive: true, force: true });
}
