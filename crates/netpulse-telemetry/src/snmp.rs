use netpulse_common::*;
use serde::Deserialize;
use snmp2::{v3, AsyncSession, Oid, Value};
use std::{collections::HashMap, net::SocketAddr, time::Duration};
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Clone, Deserialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub struct Credentials {
    pub auth_password: String,
    pub privacy_password: String,
}
impl Credentials {
    pub fn validate(&self) -> Result<(), String> {
        if !(8..=256).contains(&self.auth_password.len())
            || !(8..=256).contains(&self.privacy_password.len())
        {
            Err("SNMPv3 passphrases must each contain 8–256 bytes".into())
        } else {
            Ok(())
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialInput {
    pub profile_id: String,
    pub credentials: Credentials,
}
fn numeric(value: &Value<'_>) -> Option<u64> {
    match value {
        Value::Counter64(n) => Some(*n),
        Value::Counter32(n) | Value::Unsigned32(n) | Value::Timeticks(n) => Some(*n as u64),
        Value::Integer(n) => u64::try_from(*n).ok(),
        _ => None,
    }
}
fn text(value: &Value<'_>) -> Option<String> {
    match value {
        Value::OctetString(bytes) => Some(
            String::from_utf8_lossy(bytes)
                .chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect(),
        ),
        _ => None,
    }
}
fn oid(path: &[u64]) -> Oid<'static> {
    Oid::from(path).expect("Static OID is valid")
}
fn interface_oid(column: u64, index: u32) -> Oid<'static> {
    oid(&[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, column, index as u64])
}
pub async fn connect(profile: &SnmpProfile, secret: &Credentials) -> Result<AsyncSession, String> {
    let security = v3::Security::new(profile.username.as_bytes(), secret.auth_password.as_bytes())
        .with_auth_protocol(if profile.auth_protocol == "sha1" {
            v3::AuthProtocol::Sha1
        } else {
            v3::AuthProtocol::Sha256
        })
        .with_auth(v3::Auth::AuthPriv {
            cipher: v3::Cipher::Aes128,
            privacy_password: secret.privacy_password.as_bytes().to_vec(),
        })
        .with_context_name(&profile.context);
    let mut session =
        AsyncSession::new_v3(SocketAddr::new(profile.address, profile.port), 1, security)
            .await
            .map_err(|e| format!("Cannot create SNMP session: {e}"))?;
    tokio::time::timeout(Duration::from_secs(3), session.init())
        .await
        .map_err(|_| "SNMPv3 discovery timed out")?
        .map_err(|e| format!("SNMPv3 initialization failed: {e}"))?;
    Ok(session)
}
pub async fn poll(
    session: &mut AsyncSession,
    profile: &SnmpProfile,
) -> Result<Vec<RouterSample>, String> {
    let uptime = oid(&[1, 3, 6, 1, 2, 1, 1, 3, 0]);
    let mut oids = vec![uptime.clone()];
    for &index in &profile.interface_indexes {
        for col in [1, 6, 10, 15, 19] {
            oids.push(interface_oid(col, index));
        }
        oids.push(oid(&[1, 3, 6, 1, 2, 1, 2, 2, 1, 8, index as u64]));
    }
    let refs: Vec<_> = oids.iter().collect();
    let response = tokio::time::timeout(Duration::from_secs(3), session.get_many(&refs))
        .await
        .map_err(|_| "SNMP request timed out")?
        .map_err(|e| format!("SNMP response rejected: {e}"))?;
    if response.error_status != 0 {
        return Err(format!(
            "SNMP response error {} at binding {}",
            response.error_status, response.error_index
        ));
    }
    let values: HashMap<String, Value<'_>> = response
        .varbinds
        .take(oids.len() + 1)
        .map(|(oid, value)| (oid.to_id_string(), value))
        .collect();
    let up = values
        .get(&uptime.to_id_string())
        .and_then(numeric)
        .and_then(|n| u32::try_from(n).ok());
    let timestamp = now();
    Ok(profile
        .interface_indexes
        .iter()
        .map(|&index| {
            let get = |col| {
                values
                    .get(&interface_oid(col, index).to_id_string())
                    .and_then(numeric)
            };
            // Counter32 values never substitute for the requested Counter64 objects.
            let counter = |col| match values.get(&interface_oid(col, index).to_id_string()) {
                Some(Value::Counter64(n)) => Some(*n),
                _ => None,
            };
            let state = values
                .get(&oid(&[1, 3, 6, 1, 2, 1, 2, 2, 1, 8, index as u64]).to_id_string())
                .and_then(numeric)
                .map(|n| {
                    match n {
                        1 => "online",
                        2 => "offline",
                        3 => "testing",
                        5 => "dormant",
                        6 => "not_present",
                        7 => "lower_layer_down",
                        _ => "unknown",
                    }
                    .into()
                });
            RouterSample {
                timestamp,
                profile_id: profile.id.clone(),
                if_index: index,
                name: values
                    .get(&interface_oid(1, index).to_id_string())
                    .and_then(text),
                status: state,
                received: counter(6),
                transmitted: counter(10),
                download: None,
                upload: None,
                speed_mbps: get(15),
                uptime_ticks: up,
                discontinuity_ticks: get(19).and_then(|n| u32::try_from(n).ok()),
            }
        })
        .collect())
}
pub fn apply_rates(current: &mut RouterSample, previous: &RouterSample, elapsed: f64) {
    current.download = None;
    current.upload = None;
    let continuous = current
        .uptime_ticks
        .zip(previous.uptime_ticks)
        .is_some_and(|(n, p)| n >= p)
        && current
            .discontinuity_ticks
            .zip(previous.discontinuity_ticks)
            .is_some_and(|(n, p)| n == p);
    if continuous && elapsed.is_finite() && elapsed > 0.0 {
        current.download = current
            .received
            .zip(previous.received)
            .and_then(|(n, p)| n.checked_sub(p))
            .map(|d| d as f64 / elapsed);
        current.upload = current
            .transmitted
            .zip(previous.transmitted)
            .and_then(|(n, p)| n.checked_sub(p))
            .map(|d| d as f64 / elapsed);
    }
}
pub async fn discover(
    profile: &SnmpProfile,
    secret: &Credentials,
) -> Result<Vec<DiscoveredInterface>, String> {
    let mut session = connect(profile, secret).await?;
    for base in [
        &[1, 3, 6, 1, 2, 1, 31, 1, 1, 1, 1][..],
        &[1, 3, 6, 1, 2, 1, 2, 2, 1, 2][..],
    ] {
        let mut cursor = oid(base);
        let root = cursor.clone();
        let mut out = vec![];
        for _ in 0..8 {
            let response =
                tokio::time::timeout(Duration::from_secs(3), session.getbulk(&[&cursor], 0, 16))
                    .await
                    .map_err(|_| "SNMP interface discovery timed out")?
                    .map_err(|e| format!("SNMP interface discovery failed: {e}"))?;
            if response.error_status != 0 {
                return Err(format!(
                    "SNMP discovery response error {}",
                    response.error_status
                ));
            }
            let mut next = None;
            let mut ended = false;
            for (id, value) in response.varbinds.take(16) {
                if !id.starts_with(&root)
                    || matches!(
                        value,
                        Value::EndOfMibView | Value::NoSuchObject | Value::NoSuchInstance
                    )
                {
                    ended = true;
                    break;
                }
                let parts: Vec<u64> = id.iter().ok_or("Invalid interface OID")?.collect();
                if parts.len() != base.len() + 1 {
                    ended = true;
                    break;
                }
                let index =
                    u32::try_from(*parts.last().unwrap()).map_err(|_| "Invalid interface index")?;
                if let Some(name) = text(&value) {
                    out.push(DiscoveredInterface { index, name });
                }
                next = Some(oid(&parts));
            }
            if ended || next.as_ref().is_none_or(|next| next == &cursor) {
                break;
            }
            cursor = next.unwrap();
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    Ok(vec![])
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resets_discontinuities_and_missing_counters_do_not_become_speeds() {
        let previous = RouterSample {
            timestamp: 1,
            profile_id: "r".into(),
            if_index: 1,
            name: None,
            status: None,
            received: Some(100),
            transmitted: Some(200),
            download: None,
            upload: None,
            speed_mbps: None,
            uptime_ticks: Some(100),
            discontinuity_ticks: Some(0),
        };
        let mut current = previous.clone();
        current.received = Some(150);
        current.transmitted = Some(300);
        current.uptime_ticks = Some(200);
        apply_rates(&mut current, &previous, 2.0);
        assert_eq!(current.download, Some(25.0));
        assert_eq!(current.upload, Some(50.0));
        current.download = None;
        current.discontinuity_ticks = Some(1);
        apply_rates(&mut current, &previous, 2.0);
        assert_eq!(current.download, None);
        current.discontinuity_ticks = Some(0);
        current.received = Some(10);
        apply_rates(&mut current, &previous, 2.0);
        assert_eq!(current.download, None);
    }
}
