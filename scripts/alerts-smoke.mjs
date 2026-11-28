// Alert lifecycle against real OS measurements and an isolated local server/database.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import net from "node:net";
const directory = await mkdtemp(join(tmpdir(), "netpulse-alerts-"));
const reservation = net.createServer();
await new Promise((resolve, reject) =>
  reservation.once("error", reject).listen(0, "127.0.0.1", resolve),
);
const port = reservation.address().port;
await new Promise((resolve) => reservation.close(resolve));
const base = `http://127.0.0.1:${port}/api/`;
const binary = resolve(
  process.env.NETPULSE_BINARY ??
    `target/debug/netpulse-server${process.platform === "win32" ? ".exe" : ""}`,
);
let child;
let logs = "";
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function start() {
  child = spawn(binary, [], {
    env: {
      ...process.env,
      NETPULSE_BIND: `127.0.0.1:${port}`,
      NETPULSE_DB: join(directory, "alerts.db"),
    },
    stdio: ["ignore", "ignore", "pipe"],
  });
  child.stderr.on("data", (data) => {
    logs = (logs + data).slice(-4000);
  });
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
    await (response.status === 200 ? Promise.resolve("") : response.text()),
  );
  return response.json();
}
async function wait(predicate, description) {
  for (let i = 0; i < 120; i++) {
    if (await predicate()) return;
    await delay(250);
  }
  throw Error("Timeout: " + description);
}
try {
  await start();
  assert.deepEqual((await api("alerts")).rules, []);
  const rule = {
    id: "host-memory",
    name: "Host memory integration check",
    enabled: true,
    metric: "memory",
    mount: null,
    threshold: 1,
    recovery: 0,
    duration_secs: 5,
  };
  for (const bad of [
    { ...rule, recovery: 1 },
    { ...rule, duration_secs: 0 },
    { ...rule, metric: "unknown" },
    ...Array(1).fill(Array(33).fill(rule)),
  ]) {
    const payload = Array.isArray(bad) ? bad : [bad];
    const response = await fetch(base + "alerts/rules", {
      method: "PUT",
      headers: { "Content-Type": "application/json", Connection: "close" },
      body: JSON.stringify(payload),
    });
    assert.equal(response.status, 400);
    assert.equal(typeof (await response.json()).error, "string");
  }
  for (const query of [
    "limit=101",
    "limit=no",
    "before_id=-1",
    "unexpected=1",
  ]) {
    const response = await fetch(base + "alerts/history?" + query, {
      headers: { Connection: "close" },
    });
    assert.equal(response.status, 400);
    assert.equal(typeof (await response.json()).error, "string");
  }
  await api("alerts/rules", "PUT", [rule]);
  await wait(async () => {
    const status = await api("infrastructure/host");
    return status.sample?.memory_total > 0;
  }, "host memory");
  const host = (await api("infrastructure/host")).sample;
  assert.ok(
    ((host.memory_total - host.memory_available) / host.memory_total) * 100 >=
      1,
    "Test host needs at least 1% actual memory pressure",
  );
  await wait(
    async () => (await api("alerts")).rules[0].state === "firing",
    "sustained real memory alert",
  );
  let history = await api("alerts/history");
  assert.equal(history.length, 1);
  assert.equal(history[0].transition, "firing");
  assert.equal(history[0].metric, "memory");
  assert.ok(history[0].value >= 1);
  const firstId = history[0].id;
  const unrelated = {
    ...rule,
    id: "disabled-cpu",
    name: "Disabled CPU",
    metric: "cpu",
    enabled: false,
  };
  await api("alerts/rules", "PUT", [rule, unrelated]);
  await delay(5500);
  assert.equal(
    (await api("alerts/history")).length,
    1,
    "No repeat while firing; unrelated edits preserve state",
  );
  rule.enabled = false;
  await api("alerts/rules", "PUT", [rule, unrelated]);
  history = await api("alerts/history?limit=1");
  assert.equal(history[0].transition, "cancelled");
  assert.ok(history[0].id > firstId);
  const older = await api(`alerts/history?before_id=${history[0].id}`);
  assert.equal(older.length, 1);
  assert.equal(older[0].id, firstId);
  await stop();
  await start();
  assert.equal((await api("alerts")).rules.length, 2);
  assert.equal((await api("alerts")).rules[0].state, "disabled");
  assert.equal((await api("alerts/history")).length, 2);
  await api("history", "DELETE");
  assert.deepEqual(await api("alerts/history"), []);
  assert.equal((await api("alerts")).rules.length, 2);
  console.log(
    "PASS: real memory threshold/duration, one-shot transitions, unrelated-rule isolation, cancellation, cursor pagination, validation, restart persistence and history clearing.",
  );
} finally {
  await stop();
  await rm(directory, { recursive: true, force: true });
}
