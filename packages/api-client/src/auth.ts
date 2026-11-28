export interface AuthStatus {
  auth_enabled: boolean;
  authenticated: boolean;
  username: string | null;
  has_password: boolean;
  remote_mode: boolean;
  tls_enabled: boolean;
  session_ttl_secs: number;
  allowed_origins: string[];
  active_sessions: number;
}

export interface AuthSettingsInput {
  enabled: boolean;
  username: string;
  current_password?: string | null;
  new_password?: string | null;
  session_ttl_secs: number;
  allowed_origins: string[];
}

export interface SessionSummary {
  id: string;
  username: string;
  created_at: number;
  last_used_at: number;
  expires_at: number;
  peer_ip: string | null;
  current: boolean;
}

export interface ApiTokenSummary {
  id: string;
  name: string;
  prefix: string;
  created_at: number;
  last_used_at: number | null;
  expires_at: number | null;
}

export interface ApiTokenIssued {
  summary: ApiTokenSummary;
  token: string;
}
