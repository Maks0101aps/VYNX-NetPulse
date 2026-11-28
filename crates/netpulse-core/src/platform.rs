use netpulse_common::*;
use std::time::Duration;
use tokio::process::Command;

pub async fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).env("LC_ALL", "C").kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000);
    let out = tokio::time::timeout(Duration::from_secs(8), cmd.output())
        .await
        .map_err(|_| "Command timed out".to_string())?
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    if out.stdout.len() > 2_000_000 {
        return Err("System output exceeds limit".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
pub async fn neighbors() -> Result<Vec<Device>, String> {
    #[cfg(target_os = "linux")]
    {
        let s = output("ip", &["-j", "neigh", "show"]).await?;
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&s).map_err(|e| e.to_string())?;
        Ok(entries
            .iter()
            .filter_map(|v| {
                let ip = v["dst"].as_str()?.to_string();
                ip.parse::<std::net::IpAddr>().ok()?;
                let states = v["state"].as_array();
                let has = |state: &str| {
                    states.is_some_and(|a| a.iter().any(|s| s.as_str() == Some(state)))
                };
                let status = if has("REACHABLE") {
                    "online"
                } else if has("FAILED") {
                    "offline"
                } else {
                    "unknown"
                };
                Some(Device {
                    ip,
                    interface: v["dev"].as_str().unwrap_or("").into(),
                    mac: v["lladdr"].as_str().map(Into::into),
                    name: None,
                    kind: None,
                    manufacturer: None,
                    status: status.into(),
                    first_seen: now(),
                    last_seen: now(),
                    source: "OS neighbor table".into(),
                })
            })
            .take(4096)
            .collect())
    }
    #[cfg(target_os = "windows")]
    {
        let s = output("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", "ConvertTo-Json -InputObject @(Get-NetNeighbor | Where-Object {$_.IPAddress -notlike 'ff*'} | Select-Object IPAddress,LinkLayerAddress,State,InterfaceAlias) -Compress"]).await?;
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&s).map_err(|e| e.to_string())?;
        Ok(entries
            .iter()
            .filter_map(|v| {
                Some(Device {
                    ip: v["IPAddress"]
                        .as_str()?
                        .parse::<std::net::IpAddr>()
                        .ok()?
                        .to_string(),
                    interface: v["InterfaceAlias"].as_str().unwrap_or("").into(),
                    mac: v["LinkLayerAddress"].as_str().map(Into::into),
                    name: None,
                    kind: None,
                    manufacturer: None,
                    status: match v["State"].as_u64() {
                        Some(5) => "online",
                        Some(0) => "offline",
                        _ => "unknown",
                    }
                    .into(),
                    first_seen: now(),
                    last_seen: now(),
                    source: "OS neighbor table".into(),
                })
            })
            .take(4096)
            .collect())
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("Neighbor discovery is unavailable on this platform".into())
    }
}
pub async fn gateway() -> (Option<String>, Option<String>) {
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = output("ip", &["-j", "route", "show", "default"]).await {
            if let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(&s) {
                if let Some(v) = v.first() {
                    return (
                        v["gateway"].as_str().map(Into::into),
                        v["dev"].as_str().map(Into::into),
                    );
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(s) = output("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", "Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object RouteMetric | Select-Object -First 1 NextHop,InterfaceAlias | ConvertTo-Json -Compress"]).await {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) { return (v["NextHop"].as_str().map(Into::into),v["InterfaceAlias"].as_str().map(Into::into)); }
        }
    }
    (None, None)
}
pub async fn wireless(interface: Option<&Interface>) -> Wireless {
    let Some(i) = interface else {
        return Wireless {
            status: "unavailable".into(),
            detail: "No interface selected".into(),
            ..Default::default()
        };
    };
    if i.kind == "ethernet" || i.kind == "loopback" {
        return Wireless {
            status: "not_wireless".into(),
            detail: "Selected interface is not Wi-Fi".into(),
            ..Default::default()
        };
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = output("iw", &["dev", &i.name, "link"]).await {
            let mut w = Wireless {
                status: if s.contains("Connected to") {
                    "connected"
                } else {
                    "disconnected"
                }
                .into(),
                detail: "Reported by iw; fields may require OS permissions".into(),
                ..Default::default()
            };
            for line in s.lines().map(str::trim) {
                if let Some(v) = line.strip_prefix("SSID: ") {
                    w.ssid = Some(v.into());
                }
                if let Some(v) = line.strip_prefix("signal: ") {
                    w.signal_dbm = v.split_whitespace().next().and_then(|v| v.parse().ok());
                }
                if let Some(v) = line.strip_prefix("freq: ") {
                    w.frequency_mhz = v.parse().ok();
                }
                if let Some(v) = line.strip_prefix("tx bitrate: ") {
                    w.link_mbps = v.split_whitespace().next().and_then(|v| v.parse().ok());
                }
            }
            w.channel = w.frequency_mhz.and_then(|f| match f {
                2484 => Some(14),
                2412..=2472 => Some((f - 2407) / 5),
                5000..=5895 => Some((f - 5000) / 5),
                5955..=7115 => Some((f - 5950) / 5),
                _ => None,
            });
            return w;
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(s) = output("netsh.exe", &["wlan", "show", "interfaces"]).await {
        let mut fields = std::collections::HashMap::new();
        let mut selected = false;
        for line in s.lines() {
            if let Some((key, value)) = line.trim().split_once(':') {
                let key = key.trim();
                let value = value.trim();
                if key == "Name" {
                    selected = value == i.name;
                }
                if selected {
                    fields.insert(key.to_string(), value.to_string());
                }
            }
        }
        if let Some(state) = fields.get("State") {
            return Wireless {status:if state=="connected"{"connected"}else{"disconnected"}.into(),ssid:fields.get("SSID").cloned(),signal_percent:fields.get("Signal").and_then(|s|s.trim_end_matches('%').trim().parse::<u8>().ok()).filter(|s|*s<=100),channel:fields.get("Channel").and_then(|s|s.parse().ok()),link_mbps:fields.get("Transmit rate (Mbps)").and_then(|s|s.parse().ok()),detail:"Reported by Windows netsh. Localized output may be unavailable; signal is OS-reported percentage, not dBm.".into(),..Default::default()};
        }
    }
    Wireless { status:"unavailable".into(),detail:"Wi-Fi details unavailable: iw is missing, access is denied, or this OS adapter is unsupported".into(),..Default::default() }
}
