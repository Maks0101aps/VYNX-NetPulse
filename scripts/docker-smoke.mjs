// Docker Engine API integration check against a real local HTTP socket server and netpulse-server.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import http from "node:http";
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

const directory = await mkdtemp(join(tmpdir(), "netpulse-docker-"));
const port = await freePort();
const base = `http://127.0.0.1:${port}/api/`;
const ext = process.platform === "win32" ? ".exe" : "";
const serverBin = resolve(
  process.env.NETPULSE_BINARY ?? `target/debug/netpulse-server${ext}`,
);

// Start a local Docker Engine API HTTP server over loopback TCP.
const dockerServer = http.createServer((req, res) => {
  res.setHeader("Content-Type", "application/json");
  if (req.url === "/version") {
    res.end(JSON.stringify({ Version: "27.4.0" }));
  } else if (req.url === "/containers/json?all=1") {
    res.end(
      JSON.stringify([
        {
          Id: "0123456789abcdef0123456789abcdef",
          Names: ["/netpulse-proxy"],
          Image: "caddy:2-alpine",
          State: "running",
          Status: "Up 2 minutes",
          Created: 1700000000,
          Ports: [
            {
              IP: "127.0.0.1",
              PrivatePort: 443,
              PublicPort: 8443,
              Type: "tcp",
            },
          ],
        },
      ]),
    );
  } else if (
    req.url ===
    "/containers/0123456789abcdef0123456789abcdef/stats?stream=false"
  ) {
    res.end(
      JSON.stringify({
        cpu_stats: {
          cpu_usage: { total_usage: 300000000 },
          system_cpu_usage: 1000000000,
          online_cpus: 2,
        },
        precpu_stats: {
          cpu_usage: { total_usage: 100000000 },
          system_cpu_usage: 500000000,
        },
        memory_stats: {
          usage: 52428800,
          limit: 268435456,
          stats: { inactive_file: 2428800 },
        },
        networks: { eth0: { rx_bytes: 2048, tx_bytes: 1024 } },
        blkio_stats: {
          io_service_bytes_recursive: [
            { op: "read", value: 8192 },
            { op: "write", value: 4096 },
          ],
        },
        pids_stats: { current: 9 },
      }),
    );
  } else {
    res.statusCode = 404;
    res.end(JSON.stringify({ message: "not found" }));
  }
});
await new Promise((res) => dockerServer.listen(0, "127.0.0.1", res));
const dockerPort = dockerServer.address().port;

let child;
let logs = "";
const delay = (ms) => new Promise((res) => setTimeout(res, ms));

async function start() {
  child = spawn(serverBin, [], {
    env: {
      ...process.env,
      NETPULSE_BIND: `127.0.0.1:${port}`,
      NETPULSE_DB: join(directory, "docker.db"),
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

async function wait(predicate, description) {
  for (let i = 0; i < 40; i++) {
    if (await predicate()) return;
    await delay(250);
  }
  throw Error("Timeout: " + description);
}

try {
  await start();
  const initial = await api("docker");
  assert.equal(initial.enabled, false);
  assert.equal(initial.state, "disabled");

  // Reject non-loopback TCP endpoint.
  const bad = await fetch(base + "docker/config", {
    method: "PUT",
    headers: { "Content-Type": "application/json", Connection: "close" },
    body: JSON.stringify({
      enabled: true,
      endpoint: "tcp://192.0.2.10:2375",
      interval_secs: 10,
    }),
  });
  assert.equal(bad.status, 400);

  await api("docker/config", "PUT", {
    enabled: true,
    endpoint: `tcp://127.0.0.1:${dockerPort}`,
    interval_secs: 5,
  });

  await wait(
    async () => (await api("docker")).state === "connected",
    "docker connected status",
  );

  const status = await api("docker");
  assert.equal(status.engine_version, "27.4.0");
  assert.equal(status.containers_running, 1);
  assert.equal(status.containers[0].name, "netpulse-proxy");
  assert.equal(status.containers[0].pids, 9);
  assert.ok(Math.abs(status.containers[0].cpu_percent - 80.0) < 0.01);
  assert.equal(status.containers[0].memory_usage, 50000000);

  const history = await api(
    "docker/history?container_id=0123456789abcdef0123456789abcdef&seconds=3600",
  );
  assert.ok(history.length >= 1);

  await stop();
  await start();
  const cfgAfter = await api("docker/config");
  assert.equal(cfgAfter.enabled, true);
  assert.ok(
    (
      await api(
        "docker/history?container_id=0123456789abcdef0123456789abcdef&seconds=3600",
      )
    ).length >= 1,
  );

  await api("history", "DELETE");
  assert.deepEqual(
    await api(
      "docker/history?container_id=0123456789abcdef0123456789abcdef&seconds=3600",
    ),
    [],
  );
  assert.equal((await api("docker/config")).enabled, true);

  console.log(
    "PASS: Docker Engine API collection, cgroup CPU/memory stats, endpoint validation, restart persistence and history clearing.",
  );
} finally {
  await stop();
  dockerServer.close();
  await rm(directory, { recursive: true, force: true });
}
