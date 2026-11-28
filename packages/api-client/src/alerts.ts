export interface AlertRule {
  id: string;
  name: string;
  enabled: boolean;
  metric: "cpu" | "memory" | "swap" | "disk";
  mount: string | null;
  threshold: number;
  recovery: number;
  duration_secs: number;
}
export interface AlertRuleStatus {
  rule: AlertRule;
  state: "disabled" | "unknown" | "normal" | "pending" | "firing";
  value: number | null;
  pending_since: number | null;
  firing_since: number | null;
}
export interface AlertStatus {
  rules: AlertRuleStatus[];
  last_evaluated: number | null;
  error: string | null;
}
export interface AlertEvent {
  id: number;
  timestamp: number;
  rule_id: string;
  name: string;
  metric: AlertRule["metric"];
  mount: string | null;
  transition: "firing" | "recovered" | "cancelled";
  value: number | null;
  threshold: number;
  recovery: number;
}
