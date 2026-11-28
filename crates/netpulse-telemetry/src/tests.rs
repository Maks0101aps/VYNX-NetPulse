use super::decoder::Decoder;
use std::net::SocketAddr;
fn peer(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}
fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|n| n.to_be_bytes()).collect()
}
pub fn v5() -> Vec<u8> {
    let mut b = vec![0; 72];
    b[..2].copy_from_slice(&5u16.to_be_bytes());
    b[2..4].copy_from_slice(&1u16.to_be_bytes());
    b[8..12].copy_from_slice(&1_700_000_000u32.to_be_bytes());
    b[24..28].copy_from_slice(&[192, 0, 2, 1]);
    b[28..32].copy_from_slice(&[198, 51, 100, 2]);
    b[40..44].copy_from_slice(&10u32.to_be_bytes());
    b[44..48].copy_from_slice(&1000u32.to_be_bytes());
    b[56..58].copy_from_slice(&12345u16.to_be_bytes());
    b[58..60].copy_from_slice(&443u16.to_be_bytes());
    b[62] = 6;
    b
}
fn packet(version: u16, domain: u32, set: u16, body: &[u8]) -> Vec<u8> {
    let mut b = if version == 10 {
        let mut b = vec![0, 10, 0, 0];
        b.extend(words(&[1_700_000_000, 1, domain]));
        b
    } else {
        let mut b = vec![0, 9, 0, 1];
        b.extend(words(&[100, 1_700_000_000, 1, domain]));
        b
    };
    b.extend(set.to_be_bytes());
    b.extend(((body.len() + 4) as u16).to_be_bytes());
    b.extend(body);
    if version == 10 {
        let length = b.len() as u16;
        b[2..4].copy_from_slice(&length.to_be_bytes());
    }
    b
}
fn template() -> Vec<u8> {
    let mut b = vec![];
    for n in [256u16, 6, 8, 4, 12, 4, 1, 4, 2, 4, 7, 2, 11, 2] {
        b.extend(n.to_be_bytes());
    }
    b
}
fn data() -> Vec<u8> {
    let mut b = vec![192, 0, 2, 1, 198, 51, 100, 2];
    b.extend(words(&[1000, 10]));
    b.extend(12345u16.to_be_bytes());
    b.extend(443u16.to_be_bytes());
    b
}
#[test]
fn decodes_v5_and_rejects_partial_counters() {
    let raw = v5();
    let mut d = Decoder::default();
    let r = d.decode(&raw, peer(2000), "router", 1).unwrap();
    let f = &r.records[0];
    assert_eq!(f.bytes, 1000);
    assert_eq!(f.packets, Some(10));
    assert_eq!(f.protocol, Some(6));
    assert_eq!(f.sampling_rate, Some(1));
    assert_eq!(f.dst_port, Some(443));
    assert!(d.decode(&raw, peer(2000), "router", 2).unwrap().duplicate);
    for length in 0..raw.len() {
        assert!(Decoder::default()
            .decode(&raw[..length], peer(2000), "router", 1)
            .is_err());
    }
}
#[test]
fn templates_are_scoped_to_transport_and_observation_domain() {
    for version in [9, 10] {
        let mut d = Decoder::default();
        let t = packet(version, 12, if version == 9 { 0 } else { 2 }, &template());
        let data = packet(version, 12, 256, &data());
        d.decode(&t, peer(2000), "a", 1).unwrap();
        let r = d.decode(&data, peer(2000), "a", 1).unwrap();
        assert_eq!(r.records[0].bytes, 1000);
        assert_eq!(r.records[0].protocol, None);
        assert_eq!(r.records[0].src_port, None);
        assert_eq!(
            d.decode(&data, peer(2001), "a", 1)
                .unwrap()
                .missing_templates,
            1
        );
        assert_eq!(
            d.decode(&packet(version, 13, 256, &self::data()), peer(2000), "a", 1)
                .unwrap()
                .missing_templates,
            1
        );
    }
}
pub fn sflow() -> Vec<u8> {
    let mut record = words(&[1001, 32, 128, 17]);
    record.extend([192, 0, 2, 9, 198, 51, 100, 10]);
    record.extend(words(&[53000, 53, 0, 0]));
    let mut sample = words(&[1, 1, 100, 1000, 0, 1, 2, 1]);
    sample.extend(record);
    let mut b = words(&[5, 1]);
    b.extend([127, 0, 0, 1]);
    b.extend(words(&[0, 1, 100, 1, 1, sample.len() as u32]));
    b.extend(sample);
    b
}
#[test]
fn sflow_samples_remain_estimates_and_payloads_are_not_retained() {
    let r = Decoder::default()
        .decode(&sflow(), peer(2000), "s", 1)
        .unwrap();
    let f = &r.records[0];
    assert_eq!(f.bytes, 128);
    assert_eq!(f.sampling_rate, Some(100));
    assert_eq!(f.measurement, "sample");
    assert_eq!(f.packets, Some(1));
    assert_eq!(f.protocol, Some(17));
    assert_eq!(f.dst_port, Some(53));
    for length in 0..sflow().len() {
        assert!(Decoder::default()
            .decode(&sflow()[..length], peer(2000), "s", 1)
            .is_err());
    }
}
#[test]
fn malformed_template_lengths_and_arbitrary_headers_do_not_panic() {
    let mut seed = 7u32;
    for len in 0..256 {
        let mut b = Vec::with_capacity(len);
        for _ in 0..len {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            b.push((seed >> 24) as u8);
        }
        for version in [5u32, 9, 10] {
            if len >= 4 {
                b[..4].copy_from_slice(&version.to_be_bytes());
            }
            let _ = Decoder::default().decode(&b, peer(2000), "s", 1);
        }
    }
    let mut t = template();
    t[2..4].copy_from_slice(&129u16.to_be_bytes());
    assert!(Decoder::default()
        .decode(&packet(10, 1, 2, &t), peer(2), "s", 1)
        .is_err());
}

#[tokio::test]
async fn collector_enforces_allowlist_deduplication_and_releases_socket() {
    use super::Telemetry;
    use netpulse_common::*;
    use netpulse_storage::Storage;
    use std::{path::Path, time::Duration};
    use tokio::net::UdpSocket;
    let reserved = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let bind = reserved.local_addr().unwrap();
    drop(reserved);
    let db = Storage::open(Path::new(":memory:")).await.unwrap();
    let manager = Telemetry::open(db.clone()).await.unwrap();
    let task = manager.start();
    let mut config = TelemetryConfig::default();
    config.collector.enabled = true;
    config.collector.bind = bind;
    config.collector.exporters = vec![Exporter {
        id: "test".into(),
        name: "Local test exporter".into(),
        address: "127.0.0.2".parse().unwrap(),
    }];
    manager.save_config(config.clone()).await.unwrap();
    async fn wait(manager: &Telemetry, predicate: impl Fn(&TelemetryStatus) -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if predicate(&*manager.status.read().await) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
    wait(&manager, |s| s.collector.state == "listening").await;
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    socket.send_to(&v5(), bind).await.unwrap();
    wait(&manager, |s| s.collector.rejected == 1).await;
    assert_eq!(
        db.flow_analytics(&FlowQuery::default())
            .await
            .unwrap()
            .current
            .records,
        0
    );
    config.collector.exporters[0].address = "127.0.0.1".parse().unwrap();
    manager.save_config(config.clone()).await.unwrap();
    wait(&manager, |s| {
        s.collector.state == "listening" && s.collector.rejected == 0
    })
    .await;
    socket.send_to(&v5(), bind).await.unwrap();
    wait(&manager, |s| s.collector.exporters[0].records == 1).await;
    socket.send_to(&v5(), bind).await.unwrap();
    wait(&manager, |s| s.collector.exporters[0].duplicates == 1).await;
    assert_eq!(
        db.flow_analytics(&FlowQuery::default())
            .await
            .unwrap()
            .current
            .records,
        1
    );
    config.snmp.push(SnmpProfile {
        id: "snmp".into(),
        name: "Disabled local SNMP test".into(),
        username: "test".into(),
        ..Default::default()
    });
    manager.save_config(config.clone()).await.unwrap();
    manager
        .set_credentials(super::snmp::CredentialInput {
            profile_id: "snmp".into(),
            credentials: super::snmp::Credentials {
                auth_password: "TestAuthPassword".into(),
                privacy_password: "TestPrivPassword".into(),
            },
        })
        .await
        .unwrap();
    wait(&manager, |s| {
        s.snmp.first().is_some_and(|p| p.credentials_available)
    })
    .await;
    assert_eq!(
        manager.status.read().await.collector.exporters[0].records,
        1,
        "Unrelated SNMP edits must preserve the collector session"
    );
    assert_eq!(
        manager.status.read().await.collector.exporters[0].duplicates,
        1
    );
    manager.clear_history().await.unwrap();
    assert_eq!(
        db.flow_analytics(&FlowQuery::default())
            .await
            .unwrap()
            .current
            .records,
        0
    );
    config.collector.enabled = false;
    manager.save_config(config).await.unwrap();
    wait(&manager, |s| s.collector.state == "disabled").await;
    let _rebound = UdpSocket::bind(bind).await.unwrap();
    manager.stop();
    task.await.unwrap();
}

#[test]
fn options_template_reuse_cannot_decode_counters_as_a_flow() {
    let mut decoder = Decoder::default();
    decoder
        .decode(&packet(10, 1, 2, &template()), peer(3000), "router", 1)
        .unwrap();
    let mut options = vec![];
    for field in [256u16, 1, 1, 8, 4] {
        options.extend(field.to_be_bytes());
    }
    decoder
        .decode(&packet(10, 1, 3, &options), peer(3000), "router", 1)
        .unwrap();
    let decoded = decoder
        .decode(&packet(10, 1, 256, &data()), peer(3000), "router", 1)
        .unwrap();
    assert!(decoded.records.is_empty());
    assert_eq!(decoded.unsupported, 1);
}

#[test]
fn raw_sflow_headers_do_not_double_count_a_packet_with_an_ip_summary() {
    let mut header = vec![0u8; 14 + 20 + 8];
    header[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    header[14] = 0x45;
    header[16..18].copy_from_slice(&114u16.to_be_bytes());
    header[23] = 17;
    header[26..30].copy_from_slice(&[192, 0, 2, 9]);
    header[30..34].copy_from_slice(&[198, 51, 100, 10]);
    header[34..36].copy_from_slice(&53000u16.to_be_bytes());
    header[36..38].copy_from_slice(&53u16.to_be_bytes());
    let mut raw = words(&[1, 128, 0, header.len() as u32]);
    raw.extend(header);
    while !raw.len().is_multiple_of(4) {
        raw.push(0);
    }
    let mut sample = words(&[1, 1, 100, 1000, 0, 1, 2, 2]);
    sample.extend(words(&[1, raw.len() as u32]));
    sample.extend(raw);
    sample.extend(words(&[1001, 32, 128, 17]));
    sample.extend([192, 0, 2, 9, 198, 51, 100, 10]);
    sample.extend(words(&[53000, 53, 0, 0]));
    let mut datagram = words(&[5, 1]);
    datagram.extend([127, 0, 0, 1]);
    datagram.extend(words(&[0, 1, 100, 1, 1, sample.len() as u32]));
    datagram.extend(sample);
    let decoded = Decoder::default()
        .decode(&datagram, peer(3000), "sflow", 1)
        .unwrap();
    assert_eq!(decoded.records.len(), 1);
    assert_eq!(decoded.records[0].dst_port, Some(53));
    assert_eq!(decoded.records[0].bytes, 128);
}

#[test]
fn older_template_messages_cannot_replace_newer_layouts() {
    fn stamped(mut bytes: Vec<u8>, version: u16, time: u32, sequence: u32) -> Vec<u8> {
        let at = if version == 9 { 8 } else { 4 };
        bytes[at..at + 4].copy_from_slice(&time.to_be_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&sequence.to_be_bytes());
        bytes
    }
    for version in [9, 10] {
        let template_set = if version == 9 { 0 } else { 2 };
        let mut decoder = Decoder::default();
        let mut newer = template();
        newer[4..6].copy_from_slice(&12u16.to_be_bytes());
        newer[8..10].copy_from_slice(&8u16.to_be_bytes());
        decoder
            .decode(
                &stamped(
                    packet(version, 1, template_set, &newer),
                    version,
                    1700000001,
                    2,
                ),
                peer(3001),
                "router",
                1,
            )
            .unwrap();
        decoder
            .decode(
                &stamped(
                    packet(version, 1, template_set, &template()),
                    version,
                    1700000000,
                    0,
                ),
                peer(3001),
                "router",
                1,
            )
            .unwrap();
        let decoded = decoder
            .decode(
                &stamped(packet(version, 1, 256, &data()), version, 1700000002, 3),
                peer(3001),
                "router",
                1,
            )
            .unwrap();
        assert_eq!(decoded.records[0].src, "198.51.100.2");
        let old = decoder
            .decode(
                &stamped(packet(version, 1, 256, &data()), version, 1700000000, 0),
                peer(3001),
                "router",
                1,
            )
            .unwrap();
        assert!(old.records.is_empty());
        assert_eq!(old.missing_templates, 1);
    }
}

#[test]
fn ipfix_ipv6_reduced_counters_and_variable_enterprise_fields_stay_aligned() {
    let mut definition = vec![];
    for field in [256u16, 6, 27, 16, 28, 16, 1, 2, 4, 1, 0x8001, 4] {
        definition.extend(field.to_be_bytes());
    }
    definition.extend(9u32.to_be_bytes());
    for field in [82u16, 65535] {
        definition.extend(field.to_be_bytes());
    }
    let mut body = vec![];
    body.extend(
        "2001:db8::1"
            .parse::<std::net::Ipv6Addr>()
            .unwrap()
            .octets(),
    );
    body.extend(
        "2001:db8::2"
            .parse::<std::net::Ipv6Addr>()
            .unwrap()
            .octets(),
    );
    body.extend(65500u16.to_be_bytes());
    body.push(6);
    body.extend(123456u32.to_be_bytes());
    body.extend([3, b'a', b'b', b'c']);
    while !body.len().is_multiple_of(4) {
        body.push(0);
    }
    let mut decoder = Decoder::default();
    decoder
        .decode(&packet(10, 1, 2, &definition), peer(3002), "router", 1)
        .unwrap();
    let decoded = decoder
        .decode(&packet(10, 1, 256, &body), peer(3002), "router", 1)
        .unwrap();
    assert_eq!(decoded.records.len(), 1);
    assert_eq!(decoded.records[0].src, "2001:db8::1");
    assert_eq!(decoded.records[0].bytes, 65500);
    assert_eq!(decoded.records[0].protocol, Some(6));
    // A total counter is not an interval delta and must not be accumulated as one.
    definition[12..14].copy_from_slice(&85u16.to_be_bytes());
    let mut other = Decoder::default();
    other
        .decode(&packet(10, 1, 2, &definition), peer(3003), "router", 1)
        .unwrap();
    let skipped = other
        .decode(&packet(10, 1, 256, &body), peer(3003), "router", 1)
        .unwrap();
    assert!(skipped.records.is_empty());
    assert_eq!(skipped.unsupported, 1);
}
