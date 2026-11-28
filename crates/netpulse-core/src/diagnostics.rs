use crate::platform::output;
use netpulse_common::*;
use std::{
    net::IpAddr,
    time::{Duration, Instant},
};

pub fn validate_target(target: &str) -> Result<(), String> {
    if target.is_empty()
        || target.len() > 253
        || target.starts_with('-')
        || !target
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
    {
        return Err("Enter an IP address or hostname without a scheme, port or path".into());
    }
    if target.parse::<IpAddr>().is_err()
        && (target.contains(':')
            || target
                .split('.')
                .any(|s| s.is_empty() || s.len() > 63 || s.starts_with('-') || s.ends_with('-')))
    {
        return Err("Invalid host".into());
    }
    Ok(())
}
pub fn parse_ping_ms(text: &str) -> Option<f64> {
    // LC_ALL=C on Linux. Windows may use localized labels; unsupported output stays unavailable.
    for key in ["time=", "time<", "time = "] {
        if let Some((_, tail)) = text.split_once(key) {
            let value: String = tail
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
                .collect();
            return value.replace(',', ".").parse().ok();
        }
    }
    None
}
async fn ping(target: &str) -> Result<Option<f64>, String> {
    #[cfg(target_os = "windows")]
    let args = ["-n", "1", "-w", "1500", target];
    #[cfg(not(target_os = "windows"))]
    let args = ["-n", "-c", "1", "-W", "2", target];
    let s = output("ping", &args).await?;
    if !s.to_ascii_lowercase().contains("ttl=")
        && !s.contains("bytes from")
        && parse_ping_ms(&s).is_none()
    {
        return Err("No confirmed ICMP echo reply".into());
    }
    Ok(parse_ping_ms(&s))
}
pub async fn run(target: &str, gateway: Option<&str>) -> Result<Diagnostic, String> {
    validate_target(target)?;
    let mut checks = Vec::new();
    let started = Instant::now();
    let resolved = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((target, 443)),
    )
    .await;
    let address = match resolved {
        Ok(Ok(mut a)) => a.next(),
        _ => None,
    };
    checks.push(Check {
        name: "DNS resolution".into(),
        status: if address.is_some() { "ok" } else { "failed" }.into(),
        detail: address
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|| "Resolution failed or timed out".into()),
        duration_ms: started.elapsed().as_millis() as u64,
    });
    let started = Instant::now();
    let mut times = Vec::new();
    let mut replies = 0;
    let mut last_error = None;
    for _ in 0..4 {
        match ping(target).await {
            Ok(ms) => {
                replies += 1;
                if let Some(ms) = ms {
                    times.push(ms);
                }
            }
            Err(e) => last_error = Some(e),
        }
    }
    let ping_missing = last_error.as_ref().is_some_and(|e| {
        e.contains("No such file")
            || e.contains("os error 2")
            || e.contains("Permission")
            || e.contains("Operation not permitted")
    });
    let packet_loss = if ping_missing {
        None
    } else {
        Some((4 - replies) as f64 * 25.0)
    };
    let latency = if times.is_empty() {
        None
    } else {
        Some(times.iter().sum::<f64>() / times.len() as f64)
    };
    let jitter = if times.len() < 2 {
        None
    } else {
        Some(times.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (times.len() - 1) as f64)
    };
    checks.push(Check {
        name: "ICMP ping · 4 probes".into(),
        status: if ping_missing {
            "unavailable"
        } else if replies > 0 {
            "ok"
        } else {
            "failed"
        }
        .into(),
        detail: format!("{replies}/4 replies. {}", last_error.unwrap_or_default()),
        duration_ms: started.elapsed().as_millis() as u64,
    });
    let started = Instant::now();
    let result = if let Some(g) = gateway {
        ping(g).await.map(|_| g.to_string())
    } else {
        Err("Default gateway unavailable".into())
    };
    checks.push(Check {
        name: "Gateway".into(),
        status: if result.is_ok() { "ok" } else { "unavailable" }.into(),
        detail: result.unwrap_or_else(|e| e),
        duration_ms: started.elapsed().as_millis() as u64,
    });
    let started = Instant::now();
    let tcp = if let Some(a) = address {
        tokio::time::timeout(Duration::from_secs(4), tokio::net::TcpStream::connect(a))
            .await
            .is_ok_and(|r| r.is_ok())
    } else {
        false
    };
    checks.push(Check {
        name: "TCP connectivity · port 443".into(),
        status: if tcp { "ok" } else { "failed" }.into(),
        detail: "Checks the requested host only; does not establish global Internet health".into(),
        duration_ms: started.elapsed().as_millis() as u64,
    });
    let started = Instant::now();
    let host = if target.contains(':') {
        format!("[{target}]")
    } else {
        target.into()
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let result = client.head(format!("https://{host}/")).send().await;
    let (status, detail) = match result {
        Ok(r) => (
            if r.status().is_success() || r.status().is_redirection() {
                "ok"
            } else {
                "failed"
            },
            format!("HTTPS HEAD: {}", r.status()),
        ),
        Err(e) => ("failed", e.to_string()),
    };
    checks.push(Check {
        name: "HTTPS availability".into(),
        status: status.into(),
        detail,
        duration_ms: started.elapsed().as_millis() as u64,
    });
    Ok(Diagnostic {
        target: target.into(),
        timestamp: now(),
        latency,
        jitter,
        packet_loss,
        checks,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_command_arguments_and_urls() {
        for s in [
            "-c",
            "a;whoami",
            "https://example.com",
            "a b",
            "a/b",
            "a:80",
            "a..b",
            "",
        ] {
            assert!(validate_target(s).is_err(), "{s}");
        }
        for s in ["192.168.1.1", "::1", "example.com", "localhost"] {
            assert!(validate_target(s).is_ok(), "{s}");
        }
    }
    #[test]
    fn ping_units() {
        assert_eq!(parse_ping_ms("64 bytes time=12.34 ms"), Some(12.34));
        assert_eq!(parse_ping_ms("time<1ms"), Some(1.0));
        assert_eq!(parse_ping_ms("unreachable"), None);
    }
}
