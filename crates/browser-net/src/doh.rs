//! DNS-over-HTTPS (RFC 8484) configuration and message encoding.
//!
//! Pure encoding and decoding; [`Resolver`](crate::Resolver) does the talking.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use browser_core::{BrowserConfig, DohMode};
use thiserror::Error;
use url::Url;

pub const CLOUDFLARE: &str = "https://cloudflare-dns.com/dns-query";
pub const QUAD9: &str = "https://dns.quad9.net/dns-query";

const TYPE_A: u16 = 1;
const TYPE_AAAA: u16 = 28;
const CLASS_IN: u16 = 1;
const HEADER_LENGTH: usize = 12;

#[derive(Debug, Error, Eq, PartialEq)]
pub enum DohError {
    #[error("the DNS-over-HTTPS endpoint is not a valid https URL")]
    InvalidEndpoint,
    #[error("`{0}` is not a valid host name")]
    InvalidName(String),
    #[error("the DNS response is malformed")]
    Malformed,
    #[error("the DNS server answered with error code {0}")]
    ServerError(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordType {
    A,
    Aaaa,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Answer {
    pub address: IpAddr,
    pub ttl: Duration,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DohConfig {
    pub mode: DohMode,
    endpoint: Url,
}

impl DohConfig {
    pub fn new(mode: DohMode, endpoint: &str) -> Result<Self, DohError> {
        let endpoint = Url::parse(endpoint).map_err(|_| DohError::InvalidEndpoint)?;
        if endpoint.scheme() != "https" || endpoint.host().is_none() {
            return Err(DohError::InvalidEndpoint);
        }
        Ok(Self { mode, endpoint })
    }

    pub fn from_config(config: &BrowserConfig) -> Result<Self, DohError> {
        Self::new(config.doh_mode, &config.doh_endpoint)
    }

    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    /// Addresses of the endpoint, if it is a well-known one. Knowing them avoids
    /// asking the network's own DNS server where to find the private one.
    pub fn known_addresses(&self) -> Vec<IpAddr> {
        let addresses: &[[u8; 4]] = match self.endpoint.host_str() {
            Some("cloudflare-dns.com" | "one.one.one.one") => &[[1, 1, 1, 1], [1, 0, 0, 1]],
            Some("dns.quad9.net") => &[[9, 9, 9, 9], [149, 112, 112, 112]],
            Some("dns.google") => &[[8, 8, 8, 8], [8, 8, 4, 4]],
            _ => &[],
        };
        addresses.iter().copied().map(IpAddr::from).collect()
    }

    /// URL for a cache-friendly RFC 8484 GET request.
    pub fn query_url(&self, name: &str, record: RecordType) -> Result<Url, DohError> {
        let message = encode_query(name, record)?;
        let mut url = self.endpoint.clone();
        url.query_pairs_mut().append_pair("dns", &base64url(&message));
        Ok(url)
    }
}

/// Encodes a recursive query. The ID is zero, as RFC 8484 §4.1 recommends.
pub fn encode_query(name: &str, record: RecordType) -> Result<Vec<u8>, DohError> {
    let invalid = || DohError::InvalidName(name.to_owned());
    let url::Host::Domain(ascii) = url::Host::parse(name).map_err(|_| invalid())? else {
        return Err(invalid());
    };
    let ascii = ascii.trim_end_matches('.');
    // 255 octets on the wire, including length bytes and the root label.
    if ascii.is_empty() || ascii.len() > 253 {
        return Err(invalid());
    }

    let mut message = vec![0, 0, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in ascii.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(invalid());
        }
        message.push(label.len() as u8);
        message.extend_from_slice(label.as_bytes());
    }
    message.push(0);
    let record = match record {
        RecordType::A => TYPE_A,
        RecordType::Aaaa => TYPE_AAAA,
    };
    message.extend_from_slice(&record.to_be_bytes());
    message.extend_from_slice(&CLASS_IN.to_be_bytes());
    Ok(message)
}

/// Extracts the address records of a response. An empty list means that the name
/// exists but has no address of the requested type.
pub fn decode_response(message: &[u8]) -> Result<Vec<Answer>, DohError> {
    if message.len() < HEADER_LENGTH || message[2] & 0x80 == 0 {
        return Err(DohError::Malformed);
    }
    match message[3] & 0x0f {
        0 => {}
        code => return Err(DohError::ServerError(code)),
    }
    let mut reader = Reader { message, position: 4 };
    let questions = reader.u16()?;
    let answers = reader.u16()?;
    reader.position = HEADER_LENGTH;
    for _ in 0..questions {
        reader.skip_name()?;
        reader.take(4)?;
    }

    let mut addresses = Vec::new();
    for _ in 0..answers {
        reader.skip_name()?;
        let record = reader.u16()?;
        let class = reader.u16()?;
        let ttl = Duration::from_secs(reader.u32()?.into());
        let length = reader.u16()?;
        let data = reader.take(length.into())?;
        let address = match (class, record) {
            (CLASS_IN, TYPE_A) => {
                let octets: [u8; 4] = data.try_into().map_err(|_| DohError::Malformed)?;
                IpAddr::from(Ipv4Addr::from(octets))
            }
            (CLASS_IN, TYPE_AAAA) => {
                let octets: [u8; 16] = data.try_into().map_err(|_| DohError::Malformed)?;
                IpAddr::from(Ipv6Addr::from(octets))
            }
            // CNAMEs and the like; the resolver already followed them.
            _ => continue,
        };
        addresses.push(Answer { address, ttl });
    }
    Ok(addresses)
}

/// Bounds-checked cursor: DNS responses are untrusted input.
struct Reader<'a> {
    message: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], DohError> {
        let end = self.position.checked_add(length).ok_or(DohError::Malformed)?;
        let bytes = self.message.get(self.position..end).ok_or(DohError::Malformed)?;
        self.position = end;
        Ok(bytes)
    }

    fn u16(&mut self) -> Result<u16, DohError> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, DohError> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Compression pointers end a name, so they never need to be followed here.
    fn skip_name(&mut self) -> Result<(), DohError> {
        loop {
            match self.take(1)?[0] {
                0 => return Ok(()),
                length if length & 0xc0 == 0xc0 => return self.take(1).map(|_| ()),
                length if length & 0xc0 == 0 => {
                    self.take(length.into())?;
                }
                _ => return Err(DohError::Malformed),
            }
        }
    }
}

/// Unpadded base64url (RFC 4648 §5).
fn base64url(bytes: &[u8]) -> String {
    encode(bytes, b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_")
}

/// Standard base64 with padding (RFC 4648 §4), as HTTP authentication uses it.
pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut encoded =
        encode(bytes, b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/");
    while !encoded.len().is_multiple_of(4) {
        encoded.push('=');
    }
    encoded
}

fn encode(bytes: &[u8], alphabet: &[u8; 64]) -> String {
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk.iter().fold(0u32, |group, byte| (group << 8) | u32::from(*byte))
            << (8 * (3 - chunk.len()));
        for index in 0..=chunk.len() {
            let sextet = (group >> (18 - 6 * index)) & 0x3f;
            encoded.push(char::from(alphabet[sextet as usize]));
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The response in RFC 8484 §4.2.2 is AAAA; this is the same shape with a
    /// CNAME in front and an A record behind it.
    fn response() -> Vec<u8> {
        let mut message = encode_query("www.example.com", RecordType::A).unwrap();
        message[2] = 0x81;
        message[3] = 0x80;
        message[7] = 3;
        message.extend([0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xc0, 16]);
        message.extend([0xc0, 16, 0, 1, 0, 1, 0, 0, 0, 128, 0, 4, 93, 184, 216, 34]);
        message.extend([0xc0, 16, 0, 28, 0, 1, 0, 0, 0, 1, 0, 16]);
        message.extend(Ipv6Addr::LOCALHOST.octets());
        message
    }

    #[test]
    fn matches_the_rfc_8484_example() {
        let config =
            DohConfig::new(DohMode::Strict, "https://dnsserver.example.net/dns-query").unwrap();
        assert_eq!(
            config.query_url("www.example.com", RecordType::A).unwrap().as_str(),
            "https://dnsserver.example.net/dns-query?dns=AAABAAABAAAAAAAAA3d3dwdleGFtcGxlA2NvbQAAAQAB"
        );
    }

    #[test]
    fn decodes_addresses_and_skips_aliases() {
        assert_eq!(
            decode_response(&response()).unwrap(),
            [
                Answer { address: "93.184.216.34".parse().unwrap(), ttl: Duration::from_secs(128) },
                Answer { address: "::1".parse().unwrap(), ttl: Duration::from_secs(1) },
            ]
        );
    }

    #[test]
    fn hostile_responses_never_panic() {
        let valid = response();
        for length in 0..valid.len() {
            assert!(decode_response(&valid[..length]).is_err(), "truncated to {length}");
        }
        for index in 0..valid.len() {
            for value in [0x00, 0x3f, 0x80, 0xc0, 0xff] {
                let mut corrupt = valid.clone();
                corrupt[index] = value;
                let _ = decode_response(&corrupt);
            }
        }
        let mut refused = valid;
        refused[3] = 0x83;
        assert_eq!(decode_response(&refused), Err(DohError::ServerError(3)));
    }

    #[test]
    fn rejects_bad_names_and_endpoints() {
        for name in ["", "a..b", "1.2.3.4", &"a".repeat(64), &vec!["abcdefg"; 40].join(".")] {
            assert!(encode_query(name, RecordType::A).is_err(), "{name:?}");
        }
        for endpoint in ["http://dns.example/", "nonsense", "https://"] {
            assert_eq!(DohConfig::new(DohMode::Off, endpoint), Err(DohError::InvalidEndpoint));
        }
        for endpoint in [CLOUDFLARE, QUAD9] {
            assert!(DohConfig::new(DohMode::Strict, endpoint).is_ok());
        }
    }

    #[test]
    fn base64url_matches_rfc_4648() {
        for (input, expected) in
            [("", ""), ("f", "Zg"), ("fo", "Zm8"), ("foo", "Zm9v"), ("foob", "Zm9vYg")]
        {
            assert_eq!(base64url(input.as_bytes()), expected);
            assert_eq!(base64(input.as_bytes()).trim_end_matches('='), expected);
        }
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }
}
