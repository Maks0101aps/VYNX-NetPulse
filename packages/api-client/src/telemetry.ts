export interface Exporter {
  id: string;
  name: string;
  address: string;
}
export interface SnmpProfile {
  id: string;
  name: string;
  address: string;
  port: number;
  username: string;
  context: string;
  auth_protocol: "sha256" | "sha1";
  interface_indexes: number[];
  interval_secs: number;
  enabled: boolean;
}
export interface TelemetryConfig {
  collector: { enabled: boolean; bind: string; exporters: Exporter[] };
  snmp: SnmpProfile[];
}
export interface FlowRecord {
  timestamp: number;
  export_time: number | null;
  exporter_id: string;
  exporter_address: string;
  observation_domain: number;
  format: string;
  src: string;
  dst: string;
  src_port: number | null;
  dst_port: number | null;
  protocol: number | null;
  bytes: number;
  packets: number | null;
  measurement: "flow" | "sample";
  sampling_rate: number | null;
  input_if: number | null;
  output_if: number | null;
}
export interface ExporterStatus {
  id: string;
  last_seen: number | null;
  datagrams: number;
  records: number;
  malformed: number;
  missing_templates: number;
  unsupported: number;
  duplicates: number;
  dropped: number;
}
export interface RouterSample {
  timestamp: number;
  profile_id: string;
  if_index: number;
  name: string | null;
  status: string | null;
  received: number | null;
  transmitted: number | null;
  download: number | null;
  upload: number | null;
  speed_mbps: number | null;
  uptime_ticks: number | null;
  discontinuity_ticks: number | null;
}
export interface SnmpStatus {
  id: string;
  credentials_available: boolean;
  state: string;
  last_success: number | null;
  error: string | null;
  interfaces: RouterSample[];
}
export interface TelemetryStatus {
  collector: {
    state: string;
    bind: string | null;
    started_at: number | null;
    rejected: number;
    dropped: number;
    error: string | null;
    exporters: ExporterStatus[];
  };
  snmp: SnmpStatus[];
}
export interface DiscoveredInterface {
  index: number;
  name: string;
}
export interface FlowTotals {
  records: number;
  reported_bytes: number;
  estimated_sample_bytes: number;
  sample_records: number;
  sampling_unknown: number;
}
export interface EndpointTraffic {
  address: string;
  reported_sent: number;
  reported_received: number;
  estimated_sent: number;
  estimated_received: number;
  records: number;
}
export interface Conversation {
  src: string;
  dst: string;
  protocol: number | null;
  reported_bytes: number;
  estimated_sample_bytes: number;
  records: number;
}
export interface FlowAnalytics {
  from: number;
  to: number;
  bucket_secs: number;
  current: FlowTotals;
  previous: FlowTotals;
  reported_change_pct: number | null;
  series: {
    timestamp: number;
    reported_bytes: number;
    estimated_sample_bytes: number;
  }[];
  endpoints: EndpointTraffic[];
  protocols: {
    protocol: number | null;
    reported_bytes: number;
    estimated_sample_bytes: number;
    records: number;
  }[];
  conversations: Conversation[];
  records: FlowRecord[];
  matched_records: number;
  retained_records: number;
  retained_since: number | null;
  record_limit: number;
}
export interface FlowQuery {
  seconds?: number;
  exporter_id?: string;
  endpoint?: string;
  protocol?: number;
  port?: number;
  offset?: number;
  limit?: number;
}
