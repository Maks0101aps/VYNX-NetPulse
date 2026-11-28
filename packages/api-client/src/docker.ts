export interface DockerConfig {
  enabled: boolean;
  endpoint: string | null;
  interval_secs: number;
}

export interface DockerContainer {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  created: number;
  ports: string[];
  cpu_percent: number | null;
  memory_usage: number | null;
  memory_limit: number | null;
  memory_percent: number | null;
  net_rx_bytes: number | null;
  net_tx_bytes: number | null;
  block_read_bytes: number | null;
  block_write_bytes: number | null;
  pids: number | null;
}

export interface DockerStatus {
  enabled: boolean;
  state: "disabled" | "starting" | "connected" | "unavailable" | "error";
  endpoint: string | null;
  engine_version: string | null;
  containers_running: number;
  containers_total: number;
  containers: DockerContainer[];
  containers_truncated: boolean;
  last_updated: number | null;
  error: string | null;
}

export interface ContainerHistoryPoint {
  timestamp: number;
  cpu_percent: number | null;
  memory_percent: number | null;
  memory_usage: number | null;
}
