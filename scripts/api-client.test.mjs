import { test } from "node:test";
import assert from "node:assert/strict";

test("desktop subscription seeds a complete snapshot before exposing patches", async () => {
  const callbacks = new Map();
  let next = 0;
  let handler;
  let resolveSeed;
  let notifyRequested;
  const requested = new Promise((resolve) => (notifyRequested = resolve));
  const seed = new Promise((resolve) => (resolveSeed = resolve));
  globalThis.window = {
    __TAURI_INTERNALS__: {
      transformCallback(callback) {
        const id = ++next;
        callbacks.set(id, callback);
        return id;
      },
      async invoke(command, args) {
        if (command === "plugin:event|listen") {
          handler = callbacks.get(args.handler);
          return 1;
        }
        if (command === "plugin:event|unlisten") return;
        if (command === "netpulse_request" && args.action === "snapshot") {
          notifyRequested();
          return seed;
        }
        throw new Error(`Unexpected command: ${command}`);
      },
    },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
  };
  const { subscribe } = await import("../packages/api-client/src/index.ts");
  const states = [];
  const stop = subscribe(
    (state) => states.push(state),
    () => {},
  );
  await requested;
  handler({
    payload: { timestamp: 12, interfaces: [{ name: "new-interface" }] },
  });
  assert.equal(
    states.length,
    0,
    "A partial event must not reach the UI before initialization",
  );
  resolveSeed({
    timestamp: 11,
    uptime_secs: 1,
    interfaces: [],
    devices: [{ ip: "192.0.2.1" }],
    events: [],
    limitations: [],
    gateway: null,
    gateway_interface: null,
    wireless: { status: "unavailable" },
    diagnostic: null,
  });
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(states[0].timestamp, 12);
  assert.equal(states[0].devices[0].ip, "192.0.2.1");
  assert.deepEqual(states[0].limitations, []);
  handler({ payload: { timestamp: 13, interfaces: [] } });
  assert.equal(states.at(-1).devices[0].ip, "192.0.2.1");
  assert.equal(states.at(-1).timestamp, 13);
  stop();
  handler({ payload: { timestamp: 14 } });
  assert.equal(
    states.at(-1).timestamp,
    13,
    "Unsubscribed views must not receive updates",
  );
  delete globalThis.window;
});
