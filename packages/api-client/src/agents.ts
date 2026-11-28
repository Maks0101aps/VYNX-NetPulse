import type { HostSample } from "./infrastructure";
import type { DockerStatus } from "./docker";

export interface AgentPublicConfig {
  id: string;
  name: string;
  allowed_ip: string | null;
  enabled: boolean;
  has_token: boolean;
  token_prefix: string | null;
}

export interface AgentReceiverPublicConfig {
  enabled: boolean;
  bind: string;
  agents: AgentPublicConfig[];
}

export interface AgentRuleInput {
  id: string;
  name: string;
  allowed_ip: string | null;
  enabled: boolean;
}

export interface AgentConfigUpdate {
  enabled: boolean;
  bind: string;
  agents: AgentRuleInput[];
}

export interface AgentTokenIssued {
  agent_id: string;
  token: string;
  token_prefix: string;
}

export interface AgentInterfaceSummary {
  name: string;
  kind: string;
  status: string;
  received: number;
  transmitted: number;
  download: number | null;
  upload: number | null;
}

export interface AgentNodeStatus {
  agent: AgentPublicConfig;
  state: "disabled" | "waiting" | "online" | "stale";
  last_seen: number | null;
  agent_timestamp: number | null;
  agent_version: string | null;
  peer_ip: string | null;
  reports_received: number;
  host: HostSample | null;
  interfaces: AgentInterfaceSummary[];
  containers: DockerStatus | null;
  error: string | null;
}

export interface AgentStatus {
  receiver_state: string;
  receiver_bind: string | null;
  receiver_error: string | null;
  rejected_reports: number;
  agents: AgentNodeStatus[];
}
