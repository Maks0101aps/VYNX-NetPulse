//! Bounded UDP decoders. Only flow metadata and packet header fields leave this module.
use netpulse_common::FlowRecord;
use std::{
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::{Duration, Instant},
};
const MAX_RECORDS: usize = 2048;
const TEMPLATE_TTL: Duration = Duration::from_secs(1800);
type Result<T> = std::result::Result<T, &'static str>;
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pub pos: usize,
}
impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or("Truncated datagram")?;
        let out = &self.data[self.pos..end];
        self.pos = end;
        Ok(out)
    }
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn padded(&mut self, n: usize) -> Result<&'a [u8]> {
        let b = self.take(n)?;
        self.take((4 - n % 4) % 4)?;
        Ok(b)
    }
    fn padding(&self) -> bool {
        self.data[self.pos..].iter().all(|&b| b == 0)
    }
}
#[derive(Clone)]
struct Field {
    id: u16,
    len: u16,
    enterprise: bool,
}
struct Template {
    fields: Vec<Field>,
    options: bool,
    updated: Instant,
    stamp: (u32, u32),
}
#[derive(Hash, Eq, PartialEq, Clone)]
struct Scope {
    peer: SocketAddr,
    domain: u32,
    version: u16,
}
struct Source {
    templates: HashMap<u16, Template>,
    last: Instant,
    uptime: Option<u32>,
}
#[derive(Default)]
pub struct Decoder {
    sources: HashMap<Scope, Source>,
    recent: VecDeque<(SocketAddr, u64, Instant)>,
}
pub struct Decoded {
    pub records: Vec<FlowRecord>,
    pub missing_templates: u64,
    pub unsupported: u64,
    pub duplicate: bool,
}
impl Decoder {
    pub fn decode(
        &mut self,
        bytes: &[u8],
        peer: SocketAddr,
        exporter: &str,
        timestamp: i64,
    ) -> Result<Decoded> {
        if bytes.len() > 65535 || bytes.len() < 4 {
            return Err("Invalid datagram length");
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        let hash = h.finish();
        let clock = Instant::now();
        while self
            .recent
            .front()
            .is_some_and(|e| clock.duration_since(e.2) > Duration::from_secs(120))
        {
            self.recent.pop_front();
        }
        if self.recent.iter().any(|e| e.0 == peer && e.1 == hash) {
            return Ok(Decoded {
                records: vec![],
                missing_templates: 0,
                unsupported: 0,
                duplicate: true,
            });
        }
        let decoded = if bytes[..4] == [0, 0, 0, 5] {
            super::sflow::decode(bytes, peer, exporter, timestamp)?
        } else {
            match u16::from_be_bytes([bytes[0], bytes[1]]) {
                5 => decode_v5(bytes, peer, exporter, timestamp)?,
                9 | 10 => self.template_packet(bytes, peer, exporter, timestamp)?,
                _ => return Err("Unsupported export protocol"),
            }
        };
        if self.recent.len() >= 1024 {
            self.recent.pop_front();
        }
        self.recent.push_back((peer, hash, clock));
        Ok(decoded)
    }
    fn template_packet(
        &mut self,
        bytes: &[u8],
        peer: SocketAddr,
        exporter: &str,
        timestamp: i64,
    ) -> Result<Decoded> {
        let mut r = Reader::new(bytes);
        let version = r.u16()?;
        let length_or_count = r.u16()?;
        let (uptime, export_time, sequence, domain) = if version == 9 {
            let uptime = r.u32()?;
            let time = r.u32()?;
            let sequence = r.u32()?;
            (Some(uptime), time, sequence, r.u32()?)
        } else {
            if length_or_count as usize != bytes.len() {
                return Err("IPFIX length does not match UDP datagram");
            }
            let time = r.u32()?;
            let sequence = r.u32()?;
            (None, time, sequence, r.u32()?)
        };
        let stamp = (export_time, sequence);
        let scope = Scope {
            peer,
            domain,
            version,
        };
        let clock = Instant::now();
        self.sources
            .retain(|_, s| clock.duration_since(s.last) < TEMPLATE_TTL);
        if !self.sources.contains_key(&scope) && self.sources.len() >= 64 {
            if let Some(key) = self
                .sources
                .iter()
                .min_by_key(|(_, s)| s.last)
                .map(|(k, _)| k.clone())
            {
                self.sources.remove(&key);
            }
        }
        let source = self.sources.entry(scope).or_insert_with(|| Source {
            templates: HashMap::new(),
            last: clock,
            uptime,
        });
        if uptime.zip(source.uptime).is_some_and(|(n, o)| n < o) {
            source.templates.clear();
        }
        source.uptime = uptime;
        source.last = clock;
        source
            .templates
            .retain(|_, t| clock.duration_since(t.updated) < TEMPLATE_TTL);
        let mut out = Decoded {
            records: vec![],
            missing_templates: 0,
            unsupported: 0,
            duplicate: false,
        };
        while r.remaining() > 0 {
            if r.remaining() < 4 {
                return Err("Truncated flow set");
            }
            let id = r.u16()?;
            let len = r.u16()? as usize;
            if len < 4 {
                return Err("Invalid flow set length");
            }
            let set = r.take(len - 4)?;
            if (version == 9 && id == 0) || (version == 10 && id == 2) {
                let mut t = Reader::new(set);
                while t.remaining() >= 4 {
                    let template_id = t.u16()?;
                    let count = t.u16()? as usize;
                    if count == 0 && version == 10 {
                        if template_id == 2 {
                            source.templates.clear();
                        } else {
                            source.templates.remove(&template_id);
                        }
                        continue;
                    }
                    if template_id < 256 || count == 0 || count > 128 {
                        return Err("Invalid or excessive template fields");
                    }
                    let mut fields = Vec::with_capacity(count);
                    for _ in 0..count {
                        let raw = t.u16()?;
                        let len = t.u16()?;
                        let enterprise = version == 10 && raw & 0x8000 != 0;
                        if enterprise {
                            t.u32()?;
                        }
                        if len == 0 {
                            return Err("Zero length template field");
                        }
                        fields.push(Field {
                            id: if enterprise { raw & 0x7fff } else { raw },
                            len,
                            enterprise,
                        });
                    }
                    if source
                        .templates
                        .get(&template_id)
                        .is_some_and(|t| older(stamp, t.stamp))
                    {
                        out.unsupported += 1;
                        continue;
                    }
                    if source.templates.len() >= 256 && !source.templates.contains_key(&template_id)
                    {
                        if let Some(key) = source
                            .templates
                            .iter()
                            .min_by_key(|(_, v)| v.updated)
                            .map(|(k, _)| *k)
                        {
                            source.templates.remove(&key);
                        }
                    }
                    source.templates.insert(
                        template_id,
                        Template {
                            fields,
                            options: false,
                            updated: clock,
                            stamp,
                        },
                    );
                }
                if !t.padding() {
                    return Err("Invalid template padding");
                }
            } else if (version == 9 && id == 1) || (version == 10 && id == 3) {
                let mut options = Reader::new(set);
                while options.remaining() >= 6 {
                    let template_id = options.u16()?;
                    let first = options.u16()? as usize;
                    let second = options.u16()? as usize;
                    if template_id < 256 {
                        return Err("Invalid options template ID");
                    }
                    if version == 9 {
                        if first == 0
                            || !first.is_multiple_of(4)
                            || !second.is_multiple_of(4)
                            || (first + second) / 4 > 128
                        {
                            return Err("Invalid v9 options template");
                        }
                        for _ in 0..(first + second) / 4 {
                            options.u16()?;
                            if options.u16()? == 0 {
                                return Err("Zero-length options field");
                            }
                        }
                    } else {
                        if first == 0 || first > 128 || second == 0 || second > first {
                            return Err("Invalid IPFIX options template");
                        }
                        for _ in 0..first {
                            let field = options.u16()?;
                            if options.u16()? == 0 {
                                return Err("Zero-length options field");
                            }
                            if field & 0x8000 != 0 {
                                options.u32()?;
                            }
                        }
                    }
                    if source
                        .templates
                        .get(&template_id)
                        .is_some_and(|t| older(stamp, t.stamp))
                    {
                        out.unsupported += 1;
                        continue;
                    }
                    if source.templates.len() >= 256 && !source.templates.contains_key(&template_id)
                    {
                        if let Some(key) = source
                            .templates
                            .iter()
                            .min_by_key(|(_, v)| v.updated)
                            .map(|(k, _)| *k)
                        {
                            source.templates.remove(&key);
                        }
                    }
                    source.templates.insert(
                        template_id,
                        Template {
                            fields: vec![],
                            options: true,
                            updated: clock,
                            stamp,
                        },
                    );
                    out.unsupported += 1;
                }
                if !options.padding() {
                    return Err("Invalid options template padding");
                }
            } else if id >= 256 {
                let Some(template) = source.templates.get(&id) else {
                    out.missing_templates += 1;
                    continue;
                };
                if older(stamp, template.stamp) {
                    out.missing_templates += 1;
                    continue;
                }
                if template.options {
                    out.unsupported += 1;
                    continue;
                }
                let min_len: usize = template
                    .fields
                    .iter()
                    .map(|f| if f.len == 65535 { 1 } else { f.len as usize })
                    .sum();
                let mut d = Reader::new(set);
                while d.remaining() >= min_len {
                    if d.remaining() <= 3 && d.padding() {
                        break;
                    }
                    if out.records.len() >= MAX_RECORDS {
                        return Err("Too many flow records");
                    }
                    let mut flow = base_record(
                        peer,
                        exporter,
                        timestamp,
                        domain,
                        if version == 9 { "netflow9" } else { "ipfix" },
                    );
                    flow.export_time = Some(export_time as i64);
                    let mut src = None;
                    let mut dst = None;
                    let mut octets = None;
                    for field in &template.fields {
                        let len = if field.len == 65535 {
                            let short = d.u8()?;
                            if short == 255 {
                                d.u16()? as usize
                            } else {
                                short as usize
                            }
                        } else {
                            field.len as usize
                        };
                        let value = d.take(len)?;
                        if field.enterprise {
                            continue;
                        }
                        match field.id {
                            8 if len == 4 => {
                                src = Some(IpAddr::V4(Ipv4Addr::from(
                                    <[u8; 4]>::try_from(value).unwrap(),
                                )))
                            }
                            12 if len == 4 => {
                                dst = Some(IpAddr::V4(Ipv4Addr::from(
                                    <[u8; 4]>::try_from(value).unwrap(),
                                )))
                            }
                            27 if len == 16 => {
                                src = Some(IpAddr::V6(Ipv6Addr::from(
                                    <[u8; 16]>::try_from(value).unwrap(),
                                )))
                            }
                            28 if len == 16 => {
                                dst = Some(IpAddr::V6(Ipv6Addr::from(
                                    <[u8; 16]>::try_from(value).unwrap(),
                                )))
                            }
                            1 => octets = unsigned(value),
                            2 => flow.packets = unsigned(value),
                            4 => flow.protocol = unsigned(value).and_then(|v| u8::try_from(v).ok()),
                            7 => {
                                flow.src_port = unsigned(value).and_then(|v| u16::try_from(v).ok())
                            }
                            11 => {
                                flow.dst_port = unsigned(value).and_then(|v| u16::try_from(v).ok())
                            }
                            10 => {
                                flow.input_if = unsigned(value).and_then(|v| u32::try_from(v).ok())
                            }
                            14 => {
                                flow.output_if = unsigned(value).and_then(|v| u32::try_from(v).ok())
                            }
                            34 => {
                                flow.sampling_rate = unsigned(value)
                                    .and_then(|v| u32::try_from(v).ok())
                                    .filter(|v| *v > 0)
                            }
                            _ => {}
                        }
                    }
                    if let (Some(src), Some(dst), Some(bytes)) = (src, dst, octets) {
                        if bytes > i64::MAX as u64
                            || flow.packets.is_some_and(|v| v > i64::MAX as u64)
                        {
                            return Err("Counter exceeds storage limit");
                        }
                        flow.src = src.to_string();
                        flow.dst = dst.to_string();
                        flow.bytes = bytes;
                        normalize_ports(&mut flow);
                        out.records.push(flow);
                    } else {
                        out.unsupported += 1;
                    }
                }
                if d.remaining() > 3 || !d.padding() {
                    return Err("Invalid data record or padding");
                }
            } else {
                out.unsupported += 1;
            }
        }
        Ok(out)
    }
}
fn older((time, sequence): (u32, u32), (known_time, known_sequence): (u32, u32)) -> bool {
    time < known_time
        || (time == known_time
            && sequence != known_sequence
            && known_sequence.wrapping_sub(sequence) < 0x8000_0000)
}
fn unsigned(value: &[u8]) -> Option<u64> {
    if value.is_empty() || value.len() > 8 {
        return None;
    }
    Some(value.iter().fold(0u64, |n, b| (n << 8) | *b as u64))
}
pub(crate) fn base_record(
    peer: SocketAddr,
    exporter: &str,
    timestamp: i64,
    domain: u32,
    format: &str,
) -> FlowRecord {
    FlowRecord {
        timestamp,
        export_time: None,
        exporter_id: exporter.into(),
        exporter_address: peer.to_string(),
        observation_domain: domain,
        format: format.into(),
        src: String::new(),
        dst: String::new(),
        src_port: None,
        dst_port: None,
        protocol: None,
        bytes: 0,
        packets: None,
        measurement: "flow".into(),
        sampling_rate: None,
        input_if: None,
        output_if: None,
    }
}
pub(crate) fn normalize_ports(f: &mut FlowRecord) {
    if !matches!(f.protocol, Some(6 | 17 | 132)) {
        f.src_port = None;
        f.dst_port = None;
    }
}
fn decode_v5(bytes: &[u8], peer: SocketAddr, exporter: &str, timestamp: i64) -> Result<Decoded> {
    let mut r = Reader::new(bytes);
    r.u16()?;
    let count = r.u16()? as usize;
    if count == 0 || count > 30 || bytes.len() != 24 + count * 48 {
        return Err("Invalid NetFlow v5 record count or length");
    }
    r.u32()?;
    let export_time = r.u32()?;
    r.u32()?;
    r.u32()?;
    let engine_type = r.u8()?;
    let engine_id = r.u8()?;
    let sampling = r.u16()?;
    let domain = ((engine_type as u32) << 8) | engine_id as u32;
    let rate = if sampling >> 14 == 0 {
        Some(1)
    } else {
        Some((sampling & 0x3fff) as u32).filter(|v| *v > 0)
    };
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        let mut f = base_record(peer, exporter, timestamp, domain, "netflow5");
        f.export_time = Some(export_time as i64);
        f.sampling_rate = rate;
        f.src = Ipv4Addr::from(<[u8; 4]>::try_from(r.take(4)?).unwrap()).to_string();
        f.dst = Ipv4Addr::from(<[u8; 4]>::try_from(r.take(4)?).unwrap()).to_string();
        r.take(4)?;
        f.input_if = Some(r.u16()? as u32);
        f.output_if = Some(r.u16()? as u32);
        f.packets = Some(r.u32()? as u64);
        f.bytes = r.u32()? as u64;
        r.take(8)?;
        f.src_port = Some(r.u16()?);
        f.dst_port = Some(r.u16()?);
        r.take(2)?;
        f.protocol = Some(r.u8()?);
        r.take(9)?;
        normalize_ports(&mut f);
        records.push(f);
    }
    Ok(Decoded {
        records,
        missing_templates: 0,
        unsupported: 0,
        duplicate: false,
    })
}
