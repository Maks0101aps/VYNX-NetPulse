// Drives the actual Tauri executable through the platform WebDriver, never a mock IPC backend.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdtemp, mkdir, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
const output = resolve(
  process.env.NETPULSE_DESKTOP_EVIDENCE ?? "target/desktop-evidence",
);
await mkdir(output, { recursive: true });
const directory = await mkdtemp(join(tmpdir(), "netpulse-desktop-"));
const executable = resolve(
  process.env.NETPULSE_DESKTOP_BINARY ??
    `target/release/netpulse-desktop${process.platform === "win32" ? ".exe" : ""}`,
);
const port = process.env.NETPULSE_DRIVER_PORT ?? "4444";
const base = `http://127.0.0.1:${port}`;
const windows = process.platform === "win32";
const debugPort = process.env.NETPULSE_WEBVIEW_PORT ?? "9222";
let logs = "",
  session;
const application = windows
  ? spawn(executable, [], {
      env: {
        ...process.env,
        TAURI_WEBVIEW_AUTOMATION: "true",
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${debugPort}`,
        WEBVIEW2_USER_DATA_FOLDER: join(directory, "webview"),
      },
      stdio: ["ignore", "pipe", "pipe"],
    })
  : undefined;
if (application) {
  for (const stream of [application.stdout, application.stderr])
    stream.on("data", (d) => {
      logs = (logs + d).slice(-20000);
    });
  application.on("error", (e) => {
    logs += e.message;
  });
}
const driver = spawn(
  windows
    ? "msedgedriver.exe"
    : (process.env.NETPULSE_TAURI_DRIVER ?? "tauri-driver"),
  windows
    ? [
        `--port=${port}`,
        "--verbose",
        `--log-path=${join(output, "webview2.log")}`,
      ]
    : ["--port", port],
  {
    env: {
      ...process.env,
      XDG_DATA_HOME: directory,
      TAURI_WEBVIEW_AUTOMATION: "true",
    },
    stdio: ["ignore", "pipe", "pipe"],
  },
);
for (const stream of [driver.stdout, driver.stderr])
  stream.on("data", (d) => {
    logs = (logs + d).slice(-20000);
  });
driver.on("error", (e) => {
  logs += e.message;
});
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function command(method, path, data) {
  const r = await fetch(base + path, {
    method,
    headers: { "Content-Type": "application/json" },
    body: data === undefined ? undefined : JSON.stringify(data),
    signal: AbortSignal.timeout(
      method === "POST" && path === "/session" ? 180000 : 45000,
    ),
  });
  const result = await r.json();
  if (!r.ok || result.value?.error) throw Error(JSON.stringify(result));
  return result.value;
}
const execute = (script, args = []) =>
  command("POST", `/session/${session}/execute/sync`, { script, args });
async function ipc(action, payload = {}) {
  return command("POST", `/session/${session}/execute/async`, {
    script:
      'const done=arguments[arguments.length-1]; window.__TAURI_INTERNALS__.invoke("netpulse_request",{action:arguments[0],payload:arguments[1]}).then(value=>done({value}),error=>done({error:String(error)}));',
    args: [action, payload],
  }).then((result) => {
    if (result.error) throw Error(result.error);
    return result.value;
  });
}
async function waitFor(fn, description) {
  for (let i = 0; i < 60; i++) {
    if (driver.exitCode !== null) throw Error("tauri-driver exited: " + logs);
    if (application && application.exitCode !== null)
      throw Error("Desktop exited: " + application.exitCode + "\n" + logs);
    try {
      const result = await fn();
      if (result) return result;
    } catch {}
    await delay(500);
  }
  throw Error("Timed out: " + description + "\n" + logs);
}
async function screenshot(name) {
  await execute(
    'if(!document.getElementById("evidence-mask")){const style=document.createElement("style");style.id="evidence-mask";style.textContent=".event strong,.detail-list dd,.device-name,td.mono,.host-toolbar>.small-text,.host-mount{visibility:hidden!important}";document.head.append(style);}',
  );
  await delay(500);
  const bytes = await command("GET", `/session/${session}/screenshot`);
  await writeFile(
    join(output, `${process.platform}-${name}.png`),
    Buffer.from(bytes, "base64"),
  );
}
try {
  await waitFor(() => command("GET", "/status"), "native driver readiness");
  if (windows)
    await waitFor(async () => {
      const r = await fetch(`http://127.0.0.1:${debugPort}/json/version`, {
        signal: AbortSignal.timeout(2000),
      });
      return r.ok;
    }, "actual WebView2 process debugging endpoint");
  const created = await command("POST", "/session", {
    capabilities: {
      alwaysMatch: windows
        ? {
            browserName: "webview2",
            "ms:edgeOptions": { debuggerAddress: `127.0.0.1:${debugPort}` },
          }
        : { "tauri:options": { application: executable } },
    },
  });
  session = created.sessionId;
  assert.ok(session);
  await command("POST", `/session/${session}/timeouts`, {
    script: 20000,
    implicit: 0,
    pageLoad: 30000,
  });
  await waitFor(
    () =>
      execute(
        'return document.querySelector("h1")?.textContent.includes("Network overview")',
      ),
    "rendered overview",
  );
  const snapshot = await waitFor(async () => {
    const s = await ipc("snapshot");
    return s.interfaces?.length ? s : null;
  }, "real OS interfaces");
  assert.ok(snapshot.timestamp > 0);
  assert.ok(
    await execute(
      'const sidebar=document.querySelector("aside"); return sidebar.scrollWidth<=sidebar.clientWidth;',
    ),
    "Sidebar must fit the native window width",
  );
  const host = await waitFor(async () => {
    const s = await ipc("host_status");
    return s.sample?.memory_total > 0 && s.sample.cpu_percent != null
      ? s.sample
      : null;
  }, "real CPU and memory readings");
  assert.ok(host.cpu_percent >= 0 && host.cpu_percent <= 100);
  assert.ok(host.memory_available <= host.memory_total);
  await waitFor(
    () => execute('return document.querySelectorAll(".uplot").length>0'),
    "rendered chart",
  );
  await screenshot("overview");
  await execute(
    'Array.from(document.querySelectorAll("aside button")).find(e=>e.textContent.trim()==="Infrastructure").click();',
  );
  await waitFor(
    () => execute('return document.querySelectorAll(".host-stat").length===4'),
    "Infrastructure UI through IPC",
  );
  await screenshot("infrastructure");
  assert.ok(Array.isArray((await ipc("agent_status")).agents));
  assert.ok(Array.isArray((await ipc("alert_status")).rules));
  assert.equal((await ipc("docker_status")).state, "disabled");
  await execute(
    'Array.from(document.querySelectorAll("aside button")).find(e=>e.textContent.trim()==="Settings").click();',
  );
  await waitFor(
    () =>
      execute(
        'return document.body.textContent.includes("Remote access & authentication")',
      ),
    "Settings UI",
  );
  const auth = await ipc("auth_status");
  assert.equal(auth.authenticated, true);
  await writeFile(
    join(output, `${process.platform}-result.json`),
    JSON.stringify(
      {
        platform: process.platform,
        executable,
        passed: true,
        interfaces: snapshot.interfaces.length,
        logical_cpus: host.logical_cpus,
        checks: [
          "native Tauri window",
          "real CPU/RAM/interface IPC",
          "chart rendering",
          "infrastructure/agent/alert/docker IPC",
          "settings",
        ],
        screenshots: [
          `${process.platform}-overview.png`,
          `${process.platform}-infrastructure.png`,
        ],
      },
      null,
      2,
    ),
  );
  console.log(
    "PASS: actual Tauri process, OS metrics, rendered charts, infrastructure IPC and Settings on " +
      process.platform,
  );
} catch (error) {
  if (windows) {
    const diagnostics = spawnSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        `
      Get-Process netpulse-desktop,msedgewebview2 -ErrorAction SilentlyContinue | Select-Object Id,ProcessName,MainWindowTitle,Responding | ConvertTo-Json
      Get-CimInstance Win32_Process | Where-Object {$_.Name -match '^(netpulse-desktop|msedgewebview2)\\.exe$'} | Select-Object Name,CommandLine | ConvertTo-Json
      Add-Type -AssemblyName System.Windows.Forms,System.Drawing
      $bounds=[System.Windows.Forms.SystemInformation]::VirtualScreen
      $bitmap=New-Object System.Drawing.Bitmap($bounds.Width,$bounds.Height)
      $graphics=[System.Drawing.Graphics]::FromImage($bitmap)
      $graphics.CopyFromScreen($bounds.Location,[System.Drawing.Point]::Empty,$bounds.Size)
      $bitmap.Save($env:NETPULSE_DIAGNOSTIC_SCREEN)
      $graphics.Dispose(); $bitmap.Dispose()
    `,
      ],
      {
        env: {
          ...process.env,
          NETPULSE_DIAGNOSTIC_SCREEN: join(
            output,
            "windows-screen-failure.png",
          ),
        },
        encoding: "utf8",
        timeout: 15000,
      },
    );
    await writeFile(
      join(output, "windows-processes.txt"),
      (diagnostics.stdout ?? "") + "\n" + (diagnostics.stderr ?? ""),
    );
  }
  await writeFile(
    join(output, `${process.platform}-failure.txt`),
    String(error) + "\n" + logs,
  );
  if (session) await screenshot("failure").catch(() => {});
  throw error;
} finally {
  if (session) await command("DELETE", `/session/${session}`).catch(() => {});
  driver.kill();
  application?.kill();
  await writeFile(join(output, `${process.platform}-driver.log`), logs);
  await rm(directory, {
    recursive: true,
    force: true,
    maxRetries: 5,
    retryDelay: 200,
  }).catch(() => {});
}
