export const bytes = (v: number | null | undefined) => {
  if (v == null) return "—";
  const i = v > 0 ? Math.min(4, Math.floor(Math.log(v) / Math.log(1024))) : 0;
  return `${(v / 1024 ** i).toFixed(i ? 2 : 0)} ${["B", "KiB", "MiB", "GiB", "TiB"][i]}`;
};
export const protocol = (v: number | null) =>
  v == null
    ? "Unknown"
    : ({
        1: "ICMP",
        6: "TCP",
        17: "UDP",
        47: "GRE",
        50: "ESP",
        58: "ICMPv6",
        132: "SCTP",
      }[v] ?? `IP ${v}`);
export const rate = (v: number | null | undefined) =>
  v == null ? "—" : `${((v * 8) / 1e6).toFixed(3)} Mbps`;
export const time = (v: number | null | undefined, language: string) =>
  v
    ? new Date(v * 1000).toLocaleString(language === "uk" ? "uk-UA" : "en-GB")
    : "—";
export const csvCell = (v: unknown) => {
  let text = v == null ? "" : String(v);
  if (/^[=+\-@\t\r]/.test(text)) text = "'" + text;
  return '"' + text.replaceAll('"', '""') + '"';
};
export function download(name: string, content: string, type: string) {
  const url = URL.createObjectURL(new Blob([content], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export const statusName = (s: string) =>
  ({
    disabled: "Disabled",
    starting: "Starting",
    listening: "Listening",
    connected: "Connected",
    unavailable: "Unavailable",
    error: "Error",
    limited: "Limited",
    credentials_required: "Credentials required",
    not_present: "Not present",
    lower_layer_down: "Lower layer down",
  })[s] ?? s;
