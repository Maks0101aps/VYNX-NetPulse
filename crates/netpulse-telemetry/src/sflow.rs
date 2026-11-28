//! sFlow v5 flow samples: raw Ethernet/IPv4/IPv6 headers and sampled IP records.
//! Packet payloads and original header bytes are never persisted.
use crate::decoder::{base_record, normalize_ports, Decoded, Reader};
use netpulse_common::FlowRecord;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
type Result<T> = std::result::Result<T, &'static str>;
pub fn decode(bytes: &[u8], peer: SocketAddr, exporter: &str, timestamp: i64) -> Result<Decoded> {
    let mut r = Reader::new(bytes);
    if r.u32()? != 5 {
        return Err("Unsupported sFlow version");
    }
    match r.u32()? {
        1 => {
            r.take(4)?;
        }
        2 => {
            r.take(16)?;
        }
        _ => return Err("Invalid sFlow agent address"),
    }
    let domain = r.u32()?;
    r.u32()?;
    r.u32()?;
    let count = r.u32()? as usize;
    if count > 2048 {
        return Err("Too many sFlow samples");
    }
    let mut out = Decoded {
        records: vec![],
        missing_templates: 0,
        unsupported: 0,
        duplicate: false,
    };
    for _ in 0..count {
        let tag = r.u32()?;
        let len = r.u32()? as usize;
        let sample = r.padded(len)?;
        if tag != 1 && tag != 3 {
            out.unsupported += 1;
            continue;
        }
        let mut s = Reader::new(sample);
        s.u32()?;
        if tag == 3 {
            s.u32()?;
            s.u32()?;
        } else {
            s.u32()?;
        }
        let rate = s.u32()?;
        s.u32()?;
        s.u32()?;
        if rate == 0 {
            return Err("Invalid sFlow sampling rate");
        }
        let (input, output) = if tag == 3 {
            let inf = s.u32()?;
            let inv = s.u32()?;
            let outf = s.u32()?;
            let outv = s.u32()?;
            ((inf == 0).then_some(inv), (outf == 0).then_some(outv))
        } else {
            let i = s.u32()?;
            let o = s.u32()?;
            (
                (i >> 30 == 0).then_some(i & 0x3fffffff),
                (o >> 30 == 0).then_some(o & 0x3fffffff),
            )
        };
        let records = s.u32()? as usize;
        if records > 256 {
            return Err("Too many sFlow records");
        }
        // A sample can describe one packet in several record formats. Count it once.
        let mut selected = None;
        for _ in 0..records {
            let format = s.u32()?;
            let length = s.u32()? as usize;
            let data = s.padded(length)?;
            let mut f = base_record(peer, exporter, timestamp, domain, "sflow5");
            f.measurement = "sample".into();
            f.sampling_rate = Some(rate);
            f.packets = Some(1);
            f.input_if = input;
            f.output_if = output;
            let decoded = match format {
                1 => raw_header(data, &mut f)?,
                1001 => sampled_ipv4(data, &mut f)?,
                1002 => sampled_ipv6(data, &mut f)?,
                _ => false,
            };
            if decoded && selected.is_none() {
                normalize_ports(&mut f);
                selected = Some(f);
            }
        }
        if s.remaining() != 0 {
            return Err("Invalid sFlow sample length");
        }
        if let Some(f) = selected {
            out.records.push(f);
        } else {
            out.unsupported += 1;
        }
    }
    if r.remaining() != 0 {
        return Err("Trailing sFlow bytes");
    }
    Ok(out)
}
fn raw_header(data: &[u8], f: &mut FlowRecord) -> Result<bool> {
    let mut r = Reader::new(data);
    let protocol = r.u32()?;
    f.bytes = r.u32()? as u64;
    let stripped = r.u32()? as u64;
    let length = r.u32()? as usize;
    let header = r.padded(length)?;
    if f.bytes == 0
        || f.bytes > 1_048_576
        || length > 65535
        || stripped > f.bytes
        || length as u64 > f.bytes - stripped
        || r.remaining() != 0
    {
        return Err("Invalid sampled frame length");
    }
    let (kind, offset) = match protocol {
        1 => {
            if header.len() < 14 {
                return Ok(false);
            }
            let mut kind = u16::from_be_bytes([header[12], header[13]]);
            let mut offset = 14;
            for _ in 0..2 {
                if kind != 0x8100 && kind != 0x88a8 {
                    break;
                }
                if header.len() < offset + 4 {
                    return Ok(false);
                }
                kind = u16::from_be_bytes([header[offset + 2], header[offset + 3]]);
                offset += 4;
            }
            (kind, offset)
        }
        11 => (0x0800, 0),
        12 => (0x86dd, 0),
        _ => return Ok(false),
    };
    match kind {
        0x0800 => ipv4(&header[offset..], f),
        0x86dd => ipv6(&header[offset..], f),
        _ => Ok(false),
    }
}
fn ipv4(h: &[u8], f: &mut FlowRecord) -> Result<bool> {
    if h.len() < 20 || h[0] >> 4 != 4 {
        return Ok(false);
    }
    let ihl = (h[0] & 15) as usize * 4;
    if ihl < 20 || h.len() < ihl || (u16::from_be_bytes([h[2], h[3]]) as usize) < ihl {
        return Ok(false);
    }
    f.src = Ipv4Addr::from(<[u8; 4]>::try_from(&h[12..16]).unwrap()).to_string();
    f.dst = Ipv4Addr::from(<[u8; 4]>::try_from(&h[16..20]).unwrap()).to_string();
    f.protocol = Some(h[9]);
    if u16::from_be_bytes([h[6], h[7]]) & 0x1fff == 0 {
        ports(&h[ihl..], f);
    }
    Ok(true)
}
fn ipv6(h: &[u8], f: &mut FlowRecord) -> Result<bool> {
    if h.len() < 40 || h[0] >> 4 != 6 {
        return Ok(false);
    }
    f.src = Ipv6Addr::from(<[u8; 16]>::try_from(&h[8..24]).unwrap()).to_string();
    f.dst = Ipv6Addr::from(<[u8; 16]>::try_from(&h[24..40]).unwrap()).to_string();
    let mut next = h[6];
    let mut at = 40;
    for _ in 0..8 {
        let len = match next {
            0 | 43 | 60 => {
                if h.len() < at + 2 {
                    f.protocol = Some(next);
                    return Ok(true);
                }
                (h[at + 1] as usize + 1) * 8
            }
            44 => {
                if h.len() < at + 8 {
                    f.protocol = Some(next);
                    return Ok(true);
                }
                if u16::from_be_bytes([h[at + 2], h[at + 3]]) & 0xfff8 != 0 {
                    f.protocol = Some(h[at]);
                    return Ok(true);
                }
                8
            }
            51 => {
                if h.len() < at + 2 {
                    f.protocol = Some(next);
                    return Ok(true);
                }
                (h[at + 1] as usize + 2) * 4
            }
            _ => {
                f.protocol = Some(next);
                ports(&h[at..], f);
                return Ok(true);
            }
        };
        if h.len() < at + len {
            f.protocol = Some(next);
            return Ok(true);
        }
        next = h[at];
        at += len;
    }
    f.protocol = Some(next);
    Ok(true)
}
fn ports(h: &[u8], f: &mut FlowRecord) {
    if h.len() >= 4 && matches!(f.protocol, Some(6 | 17 | 132)) {
        f.src_port = Some(u16::from_be_bytes([h[0], h[1]]));
        f.dst_port = Some(u16::from_be_bytes([h[2], h[3]]));
    }
}
fn sampled_ipv4(data: &[u8], f: &mut FlowRecord) -> Result<bool> {
    let mut r = Reader::new(data);
    f.bytes = r.u32()? as u64;
    f.protocol = u8::try_from(r.u32()?).ok();
    f.src = Ipv4Addr::from(<[u8; 4]>::try_from(r.take(4)?).unwrap()).to_string();
    f.dst = Ipv4Addr::from(<[u8; 4]>::try_from(r.take(4)?).unwrap()).to_string();
    f.src_port = u16::try_from(r.u32()?).ok();
    f.dst_port = u16::try_from(r.u32()?).ok();
    r.take(8)?;
    if f.bytes == 0 || f.bytes > 1_048_576 {
        return Err("Invalid sampled packet length");
    }
    Ok(true)
}
fn sampled_ipv6(data: &[u8], f: &mut FlowRecord) -> Result<bool> {
    let mut r = Reader::new(data);
    f.bytes = r.u32()? as u64;
    f.protocol = u8::try_from(r.u32()?).ok();
    f.src = Ipv6Addr::from(<[u8; 16]>::try_from(r.take(16)?).unwrap()).to_string();
    f.dst = Ipv6Addr::from(<[u8; 16]>::try_from(r.take(16)?).unwrap()).to_string();
    f.src_port = u16::try_from(r.u32()?).ok();
    f.dst_port = u16::try_from(r.u32()?).ok();
    r.take(8)?;
    if f.bytes == 0 || f.bytes > 1_048_576 {
        return Err("Invalid sampled packet length");
    }
    Ok(true)
}
