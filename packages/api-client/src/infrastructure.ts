export interface HostDisk {
  mount: string;
  filesystem: string;
  total: number | null;
  available: number | null;
  removable: boolean;
}
export interface HostSample {
  timestamp: number;
  hostname: string | null;
  os: string | null;
  uptime_secs: number | null;
  logical_cpus: number;
  cpu_percent: number | null;
  memory_total: number | null;
  memory_available: number | null;
  swap_total: number | null;
  swap_used: number | null;
  disks: HostDisk[];
  disks_truncated: boolean;
}
export interface HostStatus {
  sample: HostSample | null;
  error: string | null;
}
export interface HostHistoryPoint {
  timestamp: number;
  cpu_percent: number | null;
  memory_percent: number | null;
  swap_percent: number | null;
}
