// Integration checks against a real core and a disposable SQLite database.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp, rm, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { once } from "node:events";
import http from "node:http";
import net from "node:net";
const directory = await mkdtemp(join(tmpdir(), "netpulse-smoke-"));
const reservation = net.createServer();
await new Promise((resolve, reject) =>
  reservation.once("error", reject).listen(0, "127.0.0.1", resolve),
);
const port = reservation.address().port;
await new Promise((resolve) => reservation.close(resolve));
const base = `http://127.0.0.1:${port}`;
const binary = resolve(
  process.env.NETPULSE_BINARY ??
    `target/debug/netpulse-server${process.platform === "win32" ? ".exe" : ""}`,
);
let child;
async function start() {
  child = spawn(binary, [], {
    env: {
      ...process.env,
      NETPULSE_DB: join(directory, "history with spaces.db"),
      NETPULSE_BIND: `127.0.0.1:${port}`,
    },
    stdio: ["ignore", "ignore", "pipe"],
  });
  let logs = "";
  child.stderr.on("data", (data) => (logs += data));
  for (let n = 0; n < 100; n++) {
    if (child.exitCode !== null) throw new Error(`Server exited: ${logs}`);
    try {
      if (
        (await fetch(base + "/health", { headers: { Connection: "close" } })).ok
      )
        return;
    } catch {}
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`Server did not start: ${logs}`);
}
async function stop() {
  const stopping = child;
  if (stopping && stopping.exitCode === null) {
    const exited = once(stopping, "exit");
    stopping.kill("SIGINT");
    const timer = setTimeout(() => stopping.kill("SIGKILL"), 5000);
    try {
      await exited;
    } finally {
      clearTimeout(timer);
    }
  }
}
const json = async (path, method = "GET", data) => {
  const r = await fetch(base + path, {
    method,
    // This harness deliberately restarts the server at the same address. Do not reuse
    // a pooled connection belonging to its previous process.
    headers: {
      Connection: "close",
      ...(method === "GET" ? {} : { "Content-Type": "application/json" }),
    },
    body: method === "GET" ? undefined : JSON.stringify(data ?? {}),
  }).catch((e) => {
    throw new Error(`${method} ${path}: ${e.message}`, { cause: e });
  });
  assert.equal(
    r.status,
    200,
    `${method} ${path}: ${await (r.status === 200 ? Promise.resolve("") : r.text())}`,
  );
  return r.json();
};
try {
  await start();
  assert.equal(
    (await json("/health")).version,
    JSON.parse(
      await readFile(new URL("../package.json", import.meta.url), "utf8"),
    ).version,
  );
  const index = await fetch(base);
  assert.equal(index.status, 200);
  assert.match(
    index.headers.get("content-security-policy"),
    /frame-ancestors 'none'/,
  );
  const hostStatus = await new Promise((resolve, reject) => {
    const r = http.get(
      base + "/api/snapshot",
      { headers: { Host: "attacker.example" } },
      (res) => {
        res.resume();
        resolve(res.statusCode);
      },
    );
    r.on("error", reject);
  });
  assert.equal(hostStatus, 403);
  assert.equal(
    (
      await fetch(base + "/api/settings", {
        method: "PUT",
        headers: {
          "Content-Type": "application/json",
          Origin: "https://attacker.example",
        },
        body: "{}",
      })
    ).status,
    403,
  );
  assert.equal(
    (
      await fetch(base + "/api/settings", {
        method: "PUT",
        headers: { "Content-Type": "text/plain" },
        body: "{}",
      })
    ).status,
    415,
  );
  assert.equal(
    (
      await fetch(base + "/api/settings", {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ interval_secs: 0 }),
      })
    ).status,
    400,
  );
  assert.equal(
    (await fetch(base + "/api/history?interface=lo&seconds=-1")).status,
    400,
  );
  assert.equal(
    (
      await fetch(base + "/api/diagnostics", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ target: "-c 100; whoami" }),
      })
    ).status,
    400,
  );
  const settings = await json("/api/settings");
  settings.language = "uk";
  await json("/api/settings", "PUT", settings);
  const socket = new WebSocket(base.replace("http", "ws") + "/api/stream");
  const frames = await new Promise((resolve, reject) => {
    const messages = [];
    const timeout = setTimeout(
      () => reject(new Error("WebSocket timeout")),
      10000,
    );
    socket.addEventListener("message", (e) => {
      messages.push(JSON.parse(e.data));
      if (messages.length === 3) {
        clearTimeout(timeout);
        resolve(messages);
      }
    });
    socket.addEventListener("error", reject, { once: true });
  });
  const data = frames[0];
  assert.ok(Array.isArray(data.devices));
  assert.ok(
    frames.slice(1).some((f) => !Object.hasOwn(f, "devices")),
    "Unchanged inventory should be omitted",
  );
  socket.close();
  assert.ok(data.interfaces.length > 0);
  assert.ok(data.timestamp > 0);
  for (const i of data.interfaces) {
    assert.ok(i.received >= 0);
    assert.ok(i.download === null || i.download >= 0);
  }
  await new Promise((r) => setTimeout(r, 2000));
  const current = await json("/api/snapshot");
  let host;
  for (let attempt = 0; attempt < 30; attempt++) {
    host = await json("/api/infrastructure/host");
    if (host.sample?.cpu_percent != null) break;
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
  assert.equal(host.error, null);
  assert.equal(typeof host.sample.cpu_percent, "number");
  assert.ok(host.sample.cpu_percent >= 0 && host.sample.cpu_percent <= 100);
  assert.ok(host.sample.logical_cpus > 0);
  assert.ok(host.sample.memory_total > 0);
  assert.ok(host.sample.memory_available <= host.sample.memory_total);
  assert.ok(host.sample.disks.length <= 128);
  const hostHistory = await json("/api/infrastructure/history?seconds=3600");
  assert.ok(hostHistory.length > 0 && hostHistory.length <= 601);
  const hostRecordedTime = hostHistory[0].timestamp;
  for (const query of [
    "seconds=-1",
    "seconds=invalid",
    "seconds=7776001",
    "unexpected=1",
  ]) {
    const response = await fetch(base + "/api/infrastructure/history?" + query);
    assert.equal(response.status, 400);
    assert.equal(typeof (await response.json()).error, "string");
  }
  const iface = current.interfaces[0].name;
  assert.ok(
    (
      await json(
        "/api/history?" +
          new URLSearchParams({ interface: iface, seconds: "3600" }),
      )
    ).length > 0,
  );
  const probe = await json("/api/diagnostics", "POST", { target: "localhost" });
  assert.equal(probe.target, "localhost");
  assert.equal(probe.checks[0].status, "ok");
  assert.equal(probe.checks.length, 5);
  assert.equal(
    (
      await json(
        "/api/diagnostics?interface=" +
          encodeURIComponent(iface) +
          "&seconds=3600",
      )
    ).length,
    1,
  );
  const inventory = await json("/api/devices/refresh", "POST");
  if (inventory[0])
    await json("/api/devices/name", "PUT", {
      ip: inventory[0].ip,
      interface: inventory[0].interface,
      name: "Smoke test device",
    });
  await stop();
  await start();
  assert.equal((await json("/api/settings")).language, "uk");
  assert.equal((await json("/api/snapshot")).diagnostic.target, "localhost");
  assert.ok(
    (await json("/api/infrastructure/history?seconds=3600")).some(
      (s) => s.timestamp === hostRecordedTime,
    ),
    "Host history survives restart",
  );
  await json("/api/history", "DELETE");
  assert.ok(
    (await json("/api/infrastructure/history?seconds=3600")).every(
      (s) => s.timestamp >= Math.floor(Date.now() / 1000) - 1,
    ),
    "Clear removes historical host measurements",
  );
  assert.equal((await json("/api/settings")).language, "uk");
  assert.equal(
    (
      await json(
        "/api/diagnostics?interface=" +
          encodeURIComponent(iface) +
          "&seconds=3600",
      )
    ).length,
    0,
  );
  if (inventory[0])
    assert.ok(
      (await json("/api/snapshot")).devices.some(
        (d) => d.name === "Smoke test device",
      ),
    );
  console.log(
    `PASS: real interface collection (${data.interfaces.length}), CPU/RAM/disk sampling and history, REST validation, Host/Origin guards, WebSocket, diagnostics, SQLite restart and history clearing.`,
  );
} finally {
  await stop();
  await rm(directory, { recursive: true, force: true });
}
