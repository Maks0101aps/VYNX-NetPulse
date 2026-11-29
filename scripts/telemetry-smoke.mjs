// Real UDP collection and optional Net-SNMP interoperability, using disposable local state.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm, readFile, readdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import net from "node:net";
import dgram from "node:dgram";
const directory = await mkdtemp(join(tmpdir(), "netpulse-telemetry-"));
const tcp = net.createServer();
await new Promise((resolve, reject) =>
  tcp.once("error", reject).listen(0, "127.0.0.1", resolve),
);
const apiPort = tcp.address().port;
await new Promise((resolve) => tcp.close(resolve));
const reservation = dgram.createSocket("udp4");
await new Promise((resolve) => reservation.bind(0, "127.0.0.1", resolve));
const udpPort = reservation.address().port;
reservation.close();
const base = `http://127.0.0.1:${apiPort}/api/`;
const binary = resolve(
  process.env.NETPULSE_BINARY ??
    `target/debug/netpulse-server${process.platform === "win32" ? ".exe" : ""}`,
);
let child;
let sender = dgram.createSocket("udp4");
let logs = "";
async function start() {
  child = spawn(binary, [], {
    env: {
      ...process.env,
      NETPULSE_DB: join(directory, "telemetry.db"),
      NETPULSE_BIND: `127.0.0.1:${apiPort}`,
    },
    stdio: ["ignore", "ignore", "pipe"],
  });
  child.stderr.on("data", (d) => (logs += d));
  for (let i = 0; i < 100; i++) {
    if (child.exitCode !== null) throw Error("Server exited: " + logs);
    try {
      if ((await fetch(base.replace("/api/", "/health"))).ok) return;
    } catch {}
    await delay(50);
  }
  throw Error("Startup timeout");
}
async function stop() {
  const process = child;
  if (process && process.exitCode === null) {
    const exit = once(process, "exit");
    process.kill("SIGINT");
    const timer = setTimeout(() => process.kill("SIGKILL"), 5000);
    try {
      await exit;
    } finally {
      clearTimeout(timer);
    }
  }
}
const delay = (ms) => new Promise((r) => setTimeout(r, ms));
async function request(path, method = "GET", body, status = 200) {
  const r = await fetch(base + path, {
    method,
    headers: { "Content-Type": "application/json" },
    body: method === "GET" ? undefined : JSON.stringify(body ?? {}),
  });
  assert.equal(
    r.status,
    status,
    `${method} ${path}: ${r.status === status ? "" : await r.text()}`,
  );
  return r.json();
}
async function wait(predicate, description, timeout = 10000) {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    const s = await request("telemetry/status");
    if (predicate(s)) return s;
    await delay(50);
  }
  throw Error("Timed out: " + description);
}
function words(values) {
  return Buffer.concat(
    values.map((n) => {
      const b = Buffer.alloc(4);
      b.writeUInt32BE(n);
      return b;
    }),
  );
}
function v5() {
  const b = Buffer.alloc(72);
  b.writeUInt16BE(5);
  b.writeUInt16BE(1, 2);
  b.writeUInt32BE(1700000000, 8);
  b.set([192, 0, 2, 1], 24);
  b.set([198, 51, 100, 2], 28);
  b.writeUInt32BE(10, 40);
  b.writeUInt32BE(1000, 44);
  b.writeUInt16BE(40000, 56);
  b.writeUInt16BE(443, 58);
  b[62] = 6;
  return b;
}
function template() {
  const values = [256, 7, 8, 4, 12, 4, 1, 4, 2, 4, 4, 1, 7, 2, 11, 2];
  const b = Buffer.alloc(values.length * 2);
  values.forEach((v, i) => b.writeUInt16BE(v, i * 2));
  return b;
}
function flowData() {
  const b = Buffer.alloc(24);
  b.set([192, 0, 2, 1, 198, 51, 100, 2]);
  b.writeUInt32BE(1000, 8);
  b.writeUInt32BE(10, 12);
  b[16] = 6;
  b.writeUInt16BE(40000, 17);
  b.writeUInt16BE(443, 19);
  return b;
}
function packet(version, set, body, sequence = 1) {
  const header =
    version === 9
      ? Buffer.concat([
          Buffer.from([0, 9, 0, 1]),
          words([100, 1700000000, sequence, 42]),
        ])
      : Buffer.concat([
          Buffer.from([0, 10, 0, 0]),
          words([1700000000, sequence, 42]),
        ]);
  const setHeader = Buffer.alloc(4);
  setHeader.writeUInt16BE(set);
  setHeader.writeUInt16BE(body.length + 4, 2);
  const b = Buffer.concat([header, setHeader, body]);
  if (version === 10) b.writeUInt16BE(b.length, 2);
  return b;
}
function sflow() {
  const record = Buffer.concat([
    words([1001, 32, 128, 17]),
    Buffer.from([192, 0, 2, 9, 198, 51, 100, 10]),
    words([53000, 53, 0, 0]),
  ]);
  const sample = Buffer.concat([words([1, 1, 100, 1000, 0, 1, 2, 1]), record]);
  return Buffer.concat([
    words([5, 1]),
    Buffer.from([127, 0, 0, 1]),
    words([0, 1, 100, 1, 1, sample.length]),
    sample,
  ]);
}
const send = (b) =>
  new Promise((resolve, reject) =>
    sender.send(b, udpPort, "127.0.0.1", (e) => (e ? reject(e) : resolve())),
  );
try {
  await start();
  const config = await request("telemetry/config");
  assert.equal(config.collector.enabled, false);
  assert.deepEqual(config.snmp, []);
  await request(
    "telemetry/config",
    "PUT",
    {
      collector: { enabled: true, bind: `127.0.0.1:${udpPort}`, exporters: [] },
      snmp: [],
    },
    400,
  );
  config.collector = {
    enabled: true,
    bind: `127.0.0.1:${udpPort}`,
    exporters: [
      {
        id: "validation",
        name: "Local validation exporter",
        address: "127.0.0.1",
      },
    ],
  };
  config.snmp = [
    {
      id: "test-snmp",
      name: "Local read-only SNMP test",
      address: "127.0.0.1",
      port: Number(process.env.NETPULSE_SNMP_TEST_PORT ?? 1161),
      username: "netpulse-test",
      context: "",
      auth_protocol: "sha256",
      interface_indexes: [1],
      interval_secs: 5,
      enabled: false,
    },
  ];
  await request("telemetry/config", "PUT", config);
  await wait((s) => s.collector.state === "listening", "collector bind");
  await send(packet(10, 256, flowData(), 0));
  await wait(
    (s) => s.collector.exporters[0].missing_templates === 1,
    "missing-template counter",
  );
  for (const version of [9, 10]) {
    await send(packet(version, version === 9 ? 0 : 2, template()));
    await send(packet(version, 256, flowData(), 2));
  }
  await send(v5());
  await send(sflow());
  await wait(
    (s) => s.collector.exporters[0].records === 4,
    "all four export formats",
  );
  await send(v5());
  await wait(
    (s) => s.collector.exporters[0].duplicates === 1,
    "duplicate suppression",
  );
  await send(Buffer.from([0, 9, 0, 1]));
  await wait(
    (s) => s.collector.exporters[0].malformed === 1,
    "malformed datagram",
  );
  await request("telemetry/flows?endpoint=not-an-ip", "GET", undefined, 400);
  const invalidSecret = await request(
    "telemetry/snmp/credentials",
    "PUT",
    {
      profile_id: "test-snmp",
      credentials: {
        auth_password: 123456789,
        privacy_password: "NetPulseTestPriv",
      },
    },
    400,
  );
  assert.ok(!JSON.stringify(invalidSecret).includes("123456789"));
  const analytics = await request("telemetry/flows?seconds=3600");
  assert.equal(analytics.current.records, 4);
  assert.equal(analytics.current.reported_bytes, 3000);
  assert.equal(analytics.current.estimated_sample_bytes, 12800);
  assert.equal(analytics.records.filter((f) => f.format === "ipfix").length, 1);
  assert.equal(
    (await request("telemetry/flows?endpoint=192.0.2.1")).current.records,
    3,
  );
  assert.equal(
    (await request("telemetry/flows?protocol=17&port=53")).current
      .sample_records,
    1,
  );
  assert.equal(
    (await request("telemetry/flows?offset=2&limit=2")).records.length,
    2,
  );
  await request("telemetry/flows?seconds=-1", "GET", undefined, 400);
  await request("telemetry/snmp/credentials", "PUT", {
    profile_id: "test-snmp",
    credentials: {
      auth_password: "NetPulseTestAuth",
      privacy_password: "NetPulseTestPriv",
    },
  });
  assert.ok(
    !JSON.stringify(await request("telemetry/config")).includes(
      "NetPulseTestAuth",
    ),
  );
  if (process.env.NETPULSE_SNMP_TEST_PORT) {
    const interfaces = await request("telemetry/snmp/interfaces", "POST", {
      profile_id: "test-snmp",
    });
    assert.ok(interfaces.length);
    config.snmp[0].interface_indexes = interfaces
      .slice(0, 3)
      .map((i) => i.index);
    config.snmp[0].enabled = true;
    await request("telemetry/config", "PUT", config);
    const live = await wait(
      (s) => s.snmp[0].interfaces.some((i) => i.download !== null),
      "SNMPv3 Counter64 rates",
      15000,
    );
    assert.equal(live.snmp[0].state, "online");
    const history = await request(
      "telemetry/router-history?" +
        new URLSearchParams({
          profile_id: "test-snmp",
          if_index: String(interfaces[0].index),
          // One-second history buckets keep consecutive five-second polls distinct.
          // An hour uses six-second buckets and can correctly merge both readings.
          seconds: "600",
        }),
    );
    assert.ok(history.length >= 2);
  }
  await stop();
  for (const name of await readdir(directory)) {
    const data = await readFile(join(directory, name));
    assert.ok(!data.includes(Buffer.from("NetPulseTestAuth")));
    assert.ok(!data.includes(Buffer.from("NetPulseTestPriv")));
  }
  await start();
  assert.equal((await request("telemetry/flows")).current.records, 4);
  await request(
    "telemetry/snmp/interfaces",
    "POST",
    { profile_id: "test-snmp" },
    400,
  );
  if (process.env.NETPULSE_SNMP_TEST_PORT)
    await wait(
      (s) => s.snmp[0].state === "credentials_required",
      "credentials not persisted",
    );
  await request("history", "DELETE");
  assert.equal((await request("telemetry/flows")).retained_records, 0);
  assert.equal(
    (await request("telemetry/config")).collector.exporters[0].id,
    "validation",
  );
  config.collector.enabled = false;
  config.snmp[0].enabled = false;
  await request("telemetry/config", "PUT", config);
  await wait((s) => s.collector.state === "disabled", "collector shutdown");
  console.log(
    "PASS: real UDP NetFlow5/v9/IPFIX/sFlow, template handling, duplicate/malformed counters, filtered analytics, SQLite restart, secret non-persistence and history clearing" +
      (process.env.NETPULSE_SNMP_TEST_PORT
        ? ", plus Net-SNMP SHA-256/AES128 interoperability."
        : "."),
  );
} finally {
  try {
    sender.close();
  } catch {}
  await stop();
  await rm(directory, { recursive: true, force: true });
}
