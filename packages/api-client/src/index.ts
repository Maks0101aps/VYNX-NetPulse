export type * from "./telemetry";
export type * from "./infrastructure";
export type * from "./alerts";
export type * from "./agents";
export type * from "./docker";
export type * from "./auth";
export interface Interface {
  name: string;
  kind: string;
  addresses: string[];
  mac: string | null;
  status: string;
  received: number;
  transmitted: number;
  download: number | null;
  upload: number | null;
  session_received: number;
  session_transmitted: number;
}
export interface Device {
  ip: string;
  interface: string;
  mac: string | null;
  name: string | null;
  kind: string | null;
  manufacturer: string | null;
  status: string;
  first_seen: number;
  last_seen: number;
  source: string;
}
export interface Sample {
  timestamp: number;
  interface: string;
  download: number | null;
  upload: number | null;
  latency: number | null;
  packet_loss: number | null;
  received: number;
  transmitted: number;
}
export interface NetworkEvent {
  timestamp: number;
  kind: string;
  message: string;
}
export interface Settings {
  theme: "dark" | "light" | "system";
  language: "en" | "uk";
  interface: string | null;
  interval_secs: number;
  retention_days: number;
  desktop_notifications: boolean;
}
export interface Diagnostic {
  target: string;
  timestamp: number;
  latency: number | null;
  jitter: number | null;
  packet_loss: number | null;
  checks: {
    name: string;
    status: string;
    detail: string;
    duration_ms: number;
  }[];
}
export interface Snapshot {
  timestamp: number;
  uptime_secs: number;
  interfaces: Interface[];
  devices: Device[];
  gateway: string | null;
  gateway_interface: string | null;
  wireless: {
    status: string;
    ssid: string | null;
    signal_dbm: number | null;
    signal_percent: number | null;
    frequency_mhz: number | null;
    channel: number | null;
    link_mbps: number | null;
    detail: string;
  };
  events: NetworkEvent[];
  diagnostic: Diagnostic | null;
  limitations: string[];
}
export const desktop = "__TAURI_INTERNALS__" in window;
export const defaultSettings: Settings = {
  theme: "dark",
  language: "en",
  interface: null,
  interval_secs: 1,
  retention_days: 7,
  desktop_notifications: false,
};
const routes: Record<string, [string, string]> = {
  auth_status: ["GET", "auth/status"],
  auth_login: ["POST", "auth/login"],
  auth_logout: ["POST", "auth/logout"],
  save_auth_settings: ["PUT", "auth/settings"],
  auth_sessions: ["GET", "auth/sessions"],
  revoke_auth_session: ["POST", "auth/sessions/revoke"],
  auth_tokens: ["GET", "auth/tokens"],
  create_auth_token: ["POST", "auth/tokens"],
  revoke_auth_token: ["POST", "auth/tokens/revoke"],
  agent_status: ["GET", "agents"],
  agent_config: ["GET", "agents/config"],
  save_agent_config: ["PUT", "agents/config"],
  agent_issue_token: ["POST", "agents/token"],
  agent_revoke_token: ["POST", "agents/revoke"],
  agent_history: ["GET", "agents/history"],
  docker_status: ["GET", "docker"],
  docker_config: ["GET", "docker/config"],
  save_docker_config: ["PUT", "docker/config"],
  container_history: ["GET", "docker/history"],
  alert_status: ["GET", "alerts"],
  save_alert_rules: ["PUT", "alerts/rules"],
  alert_history: ["GET", "alerts/history"],
  host_status: ["GET", "infrastructure/host"],
  host_history: ["GET", "infrastructure/history"],
  snapshot: ["GET", "snapshot"],
  telemetry_config: ["GET", "telemetry/config"],
  save_telemetry_config: ["PUT", "telemetry/config"],
  telemetry_status: ["GET", "telemetry/status"],
  flow_analytics: ["GET", "telemetry/flows"],
  router_history: ["GET", "telemetry/router-history"],
  snmp_credentials: ["PUT", "telemetry/snmp/credentials"],
  snmp_forget: ["POST", "telemetry/snmp/forget"],
  snmp_discover: ["POST", "telemetry/snmp/interfaces"],
  settings: ["GET", "settings"],
  save_settings: ["PUT", "settings"],
  history: ["GET", "history"],
  refresh: ["POST", "devices/refresh"],
  rename: ["PUT", "devices/name"],
  diagnose: ["POST", "diagnostics"],
  diagnostic_history: ["GET", "diagnostics"],
  clear: ["DELETE", "history"],
};
let unauthorizedHandler: (() => void) | undefined;
export function setUnauthorizedHandler(fn?: () => void) {
  unauthorizedHandler = fn;
}
export async function request<T>(
  action: string,
  payload?: unknown,
): Promise<T> {
  if (desktop) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>("netpulse_request", { action, payload });
  }
  const [method, path] = routes[action];
  const query =
    method === "GET" && payload
      ? "?" +
        new URLSearchParams(
          Object.entries(payload)
            .filter(([, v]) => v !== undefined && v !== null && v !== "")
            .map(([k, v]) => [k, String(v)]),
        )
      : "";
  const controller = new AbortController();
  const timer = setTimeout(
    () => controller.abort(),
    action === "diagnose" ? 60000 : action === "snmp_discover" ? 20000 : 15000,
  );
  try {
    const response = await fetch("/api/" + path + query, {
      method,
      headers: method === "GET" ? {} : { "Content-Type": "application/json" },
      body: method === "GET" ? undefined : JSON.stringify(payload ?? {}),
      signal: controller.signal,
    });
    if (!response.ok) {
      if (response.status === 401 && action !== "auth_login") {
        unauthorizedHandler?.();
      }
      let message = `Request failed (${response.status})`;
      try {
        const body = await response.json();
        message = body.error ?? message;
      } catch {}
      throw new Error(message);
    }
    return (await response.json()) as T;
  } finally {
    clearTimeout(timer);
  }
}
export function subscribe(
  onData: (s: Snapshot) => void,
  onStatus: (connected: boolean) => void,
): () => void {
  let latest: Snapshot | undefined;
  let pending: Partial<Snapshot> = {};
  let stopped = false;
  const deliver = (patch: Partial<Snapshot>) => {
    if (stopped) return;
    // Tauri can emit patches before the view subscribes; never expose an incomplete state.
    if (!latest && (!patch.devices || !patch.events || !patch.limitations)) {
      pending = { ...pending, ...patch };
      return;
    }
    latest = { ...latest, ...patch } as Snapshot;
    onData(latest);
  };
  let socket: WebSocket | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let unlisten: (() => void) | undefined;
  if (desktop) {
    import("@tauri-apps/api/event")
      .then(async ({ listen }) => {
        const off = await listen<Snapshot>("netpulse:snapshot", (e) => {
          onStatus(true);
          deliver(e.payload);
        });
        if (stopped) {
          off();
          return;
        }
        unlisten = off;
        // Register first, then seed. Buffer updates while IPC is in flight so no change is lost.
        const seed = await request<Snapshot>("snapshot");
        if (stopped) return;
        const buffered = latest ?? pending;
        latest =
          (buffered.timestamp ?? 0) > seed.timestamp
            ? { ...seed, ...buffered }
            : seed;
        pending = {};
        onData(latest);
        onStatus(true);
      })
      .catch(() => onStatus(false));
  } else {
    const connect = () => {
      if (stopped) return;
      socket = new WebSocket(
        `${location.protocol === "https:" ? "wss:" : "ws:"}//${location.host}/api/stream`,
      );
      socket.onopen = () => onStatus(true);
      socket.onmessage = (e) => {
        try {
          deliver(JSON.parse(e.data));
        } catch {
          onStatus(false);
        }
      };
      socket.onclose = (event) => {
        onStatus(false);
        if (event.code === 1008) {
          unauthorizedHandler?.();
          return;
        }
        if (!stopped) timer = setTimeout(connect, 2500);
      };
      socket.onerror = () => socket?.close();
    };
    connect();
  }
  return () => {
    stopped = true;
    if (timer) clearTimeout(timer);
    socket?.close();
    unlisten?.();
  };
}
