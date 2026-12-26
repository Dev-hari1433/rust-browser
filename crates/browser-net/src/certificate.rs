//! Shows the user the certificate of a site, including one that is not trusted.
//!
//! This makes a connection of its own, on which nothing is ever sent or read after
//! the handshake. That is what makes it safe to complete the handshake with a
//! server that failed verification: the lenient verifier is private to this
//! module, and no code path leads from it to a request.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tower_service::Service;
use x509_parser::extensions::GeneralName;
use x509_parser::prelude::{FromDer, X509Certificate, X509Name};

use crate::client::trusted_roots;
use crate::download::is_invisible;
use crate::resolver::{Lookup, Resolver, connector};

const TIMEOUT: Duration = Duration::from_secs(10);
/// Certificates of large hosting companies list hundreds of unrelated names.
const MAX_NAMES: usize = 100;
/// Longer than any DNS name.
const MAX_TEXT: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CertificateInfo {
    /// Common name, or else the organisation or the first DNS name.
    pub subject: String,
    /// Common name or organisation of whoever signed it.
    pub issuer: String,
    pub valid_from_millis: i64,
    pub valid_until_millis: i64,
    /// What the certificate is valid for; also IP addresses. Not always all of them.
    pub dns_names: Vec<String>,
    /// Fingerprint as colon-separated upper-case hexadecimal.
    pub sha256: String,
    pub trusted: bool,
    /// Why it is not trusted, as a sentence for the user.
    pub problem: Option<String>,
}

#[derive(Debug, Error)]
pub enum CertificateError {
    #[error("the address is not valid")]
    InvalidHost,
    #[error("the server took too long to answer")]
    Timeout,
    #[error("could not connect to the server: {0}")]
    Connection(String),
    #[error("the server sent no readable certificate")]
    Unreadable,
}

/// Asks the server for its certificate and checks it like for any connection.
/// An untrusted certificate is not an error; see [`CertificateInfo::problem`].
pub async fn inspect(
    host: &str,
    port: u16,
    resolver: &Resolver,
) -> Result<CertificateInfo, CertificateError> {
    let roots = trusted_roots([]).map_err(connection_error)?;
    inspect_with(host, port, resolver, roots).await
}

async fn inspect_with(
    host: &str,
    port: u16,
    resolver: &Resolver,
    roots: RootCertStore,
) -> Result<CertificateInfo, CertificateError> {
    // URLs write IPv6 addresses in brackets, TLS does not.
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let name = ServerName::try_from(host.to_owned()).map_err(|_| CertificateError::InvalidHost)?;
    let authority = match host.parse::<IpAddr>() {
        Ok(IpAddr::V6(address)) => format!("[{address}]"),
        _ => host.to_owned(),
    };
    let target: http::Uri = format!("https://{authority}:{port}/")
        .parse()
        .map_err(|_| CertificateError::InvalidHost)?;

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let strict = WebPkiServerVerifier::builder_with_provider(roots.into(), provider.clone())
        .build()
        .map_err(connection_error)?;
    let observer = Arc::new(Observer { strict, seen: Mutex::new(None) });
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(connection_error)?
        .dangerous()
        .with_custom_certificate_verifier(observer.clone())
        .with_no_client_auth();

    let handshake = async {
        let stream = connector(Lookup::Resolver(resolver.clone())).call(target).await;
        let stream = stream.map_err(connection_error)?.into_inner();
        tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, stream)
            .await
            // Closes the connection.
            .map(drop)
            .map_err(connection_error)
    };
    let result =
        tokio::time::timeout(TIMEOUT, handshake).await.unwrap_or(Err(CertificateError::Timeout));

    let seen = observer.seen.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(seen) = seen else {
        return Err(result.err().unwrap_or(CertificateError::Unreadable));
    };
    let mut info = describe(&seen.certificate).ok_or(CertificateError::Unreadable)?;
    info.problem = match (seen.error, result) {
        (Some(error), _) => Some(explain(&error, &seen.certificate)),
        // Anyone can send a copy of a certificate; only its owner can finish.
        (None, Err(_)) => Some("The secure connection could not be completed.".to_owned()),
        (None, Ok(())) => None,
    };
    info.trusted = info.problem.is_none();
    Ok(info)
}

/// Reads a certificate without judging it: `trusted` is false and `problem` empty.
pub fn describe(der: &[u8]) -> Option<CertificateInfo> {
    let (_, certificate) = X509Certificate::from_der(der).ok()?;
    let dns_names: Vec<String> = certificate
        .subject_alternative_name()
        .ok()
        .flatten()
        .map(|names| names.value.general_names.iter().filter_map(name).take(MAX_NAMES).collect())
        .unwrap_or_default();
    let subject = display_name(certificate.subject())
        .or_else(|| dns_names.first().cloned())
        .unwrap_or_default();
    let validity = certificate.validity();
    let fingerprint: Vec<String> =
        Sha256::digest(der).iter().map(|byte| format!("{byte:02X}")).collect();
    Some(CertificateInfo {
        subject,
        issuer: display_name(certificate.issuer()).unwrap_or_default(),
        valid_from_millis: validity.not_before.timestamp().saturating_mul(1000),
        valid_until_millis: validity.not_after.timestamp().saturating_mul(1000),
        dns_names,
        sha256: fingerprint.join(":"),
        trusted: false,
        problem: None,
    })
}

fn name(name: &GeneralName<'_>) -> Option<String> {
    match name {
        GeneralName::DNSName(name) => Some(clean(name)),
        GeneralName::IPAddress(bytes) => {
            let v4 = <[u8; 4]>::try_from(*bytes).map(|bytes| Ipv4Addr::from(bytes).to_string());
            v4.or_else(|_| <[u8; 16]>::try_from(*bytes).map(|b| Ipv6Addr::from(b).to_string())).ok()
        }
        _ => None,
    }
}

fn display_name(name: &X509Name<'_>) -> Option<String> {
    let common = name.iter_common_name().filter_map(|part| part.as_str().ok());
    let organisation = name.iter_organization().filter_map(|part| part.as_str().ok());
    common.chain(organisation).map(clean).find(|text| !text.is_empty())
}

/// Whoever made the certificate chose this text, and it is shown as a fact.
fn clean(text: &str) -> String {
    let visible: String = text.chars().filter(|c| !is_invisible(*c)).take(MAX_TEXT).collect();
    visible.trim().to_owned()
}

fn explain(error: &rustls::Error, certificate: &[u8]) -> String {
    use rustls::CertificateError as Problem;
    let rustls::Error::InvalidCertificate(problem) = error else {
        return "The certificate could not be checked.".to_owned();
    };
    let text = match problem {
        Problem::Expired | Problem::ExpiredContext { .. } => "The certificate has expired.",
        Problem::NotValidYet | Problem::NotValidYetContext { .. } => {
            "The certificate is not valid yet. Check the date and time of this device."
        }
        Problem::NotValidForName | Problem::NotValidForNameContext { .. } => {
            "The certificate belongs to a different site."
        }
        Problem::UnknownIssuer if is_self_signed(certificate) => {
            "The certificate was made by the server itself, so nobody vouches for it."
        }
        Problem::UnknownIssuer => "The certificate was issued by an unknown authority.",
        Problem::Revoked => "The certificate has been revoked.",
        Problem::BadSignature => "The signature on the certificate is wrong.",
        Problem::InvalidPurpose | Problem::InvalidPurposeContext { .. } => {
            "The certificate is not meant for websites."
        }
        Problem::BadEncoding => "The certificate is damaged.",
        _ => "The certificate is not valid.",
    };
    text.to_owned()
}

fn is_self_signed(der: &[u8]) -> bool {
    X509Certificate::from_der(der)
        .is_ok_and(|(_, certificate)| certificate.subject() == certificate.issuer())
}

fn connection_error(error: impl std::error::Error) -> CertificateError {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message = cause.to_string();
        source = cause.source();
    }
    CertificateError::Connection(message)
}

#[derive(Debug)]
struct Seen {
    certificate: CertificateDer<'static>,
    error: Option<rustls::Error>,
}

/// Verifies as usual, but notes a failure down instead of acting on it.
/// Must never be used for a connection that carries data.
#[derive(Debug)]
struct Observer {
    strict: Arc<WebPkiServerVerifier>,
    seen: Mutex<Option<Seen>>,
}

impl ServerCertVerifier for Observer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let outcome = self.strict.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        let seen = Seen { certificate: end_entity.clone().into_owned(), error: outcome.err() };
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(seen);
        Ok(ServerCertVerified::assertion())
    }

    // Signatures are still checked: they prove that the server owns the certificate.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.strict.verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.strict.verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.strict.supported_verify_schemes()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use browser_core::DohMode;
    use http::Response;
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};

    use super::*;
    use crate::doh::{DohConfig, QUAD9};
    use crate::testing::TlsServer;

    fn resolver() -> Resolver {
        let tls = crate::tls_config([]).unwrap();
        Resolver::new(DohConfig::new(DohMode::Off, QUAD9).unwrap(), tls)
    }

    /// A server for `name` whose certificate was signed by the returned authority.
    async fn server(name: &str, expired: bool) -> (TlsServer, CertificateDer<'static>) {
        let mut authority = CertificateParams::new([]).unwrap();
        authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        authority.distinguished_name.push(DnType::OrganizationName, "Test\u{202e} Authority");
        authority.distinguished_name.remove(DnType::CommonName);
        let authority_key = KeyPair::generate().unwrap();
        let root = authority.self_signed(&authority_key).unwrap().der().clone();

        let mut leaf = CertificateParams::new([name.to_owned()]).unwrap();
        leaf.distinguished_name.push(DnType::CommonName, name);
        leaf.not_before = rcgen::date_time_ymd(2020, 1, 1);
        leaf.not_after = rcgen::date_time_ymd(if expired { 2021 } else { 2099 }, 1, 1);
        let key = KeyPair::generate().unwrap();
        let issuer = Issuer::from_params(&authority, &authority_key);
        let certificate = leaf.signed_by(&key, &issuer).unwrap().der().clone();
        let handler = |_| async { Response::default() };
        (TlsServer::with_certificate(certificate, &key, handler).await, root)
    }

    async fn check(name: &str, expired: bool, trust: bool) -> CertificateInfo {
        let (server, root) = server(name, expired).await;
        let roots = trusted_roots(trust.then_some(root)).unwrap();
        inspect_with("localhost", server.port, &resolver(), roots).await.unwrap()
    }

    #[tokio::test]
    async fn a_trusted_certificate_is_described() {
        let info = check("localhost", false, true).await;
        assert!(info.trusted);
        assert_eq!(info.problem, None);
        assert_eq!(info.subject, "localhost");
        assert_eq!(info.issuer, "Test Authority", "without the direction override");
        assert_eq!(info.dns_names, ["localhost"]);
        assert_eq!(info.valid_from_millis, 1_577_836_800_000);
        assert_eq!(info.sha256.len(), 32 * 3 - 1);
    }

    #[tokio::test]
    async fn problems_are_explained() {
        for (name, expired, trust, expected) in [
            ("localhost", true, true, "expired"),
            ("other.test", false, true, "different site"),
            ("localhost", false, false, "unknown authority"),
        ] {
            let info = check(name, expired, trust).await;
            assert!(!info.trusted);
            assert!(info.problem.as_ref().unwrap().contains(expected), "{info:?}");
            assert_eq!(info.subject, name);
        }
    }

    #[tokio::test]
    async fn a_self_signed_certificate_is_shown_without_sending_a_request() {
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        let server = TlsServer::start(move |_| {
            counter.fetch_add(1, Ordering::Relaxed);
            async { Response::default() }
        })
        .await;
        let info = inspect("localhost", server.port, &resolver()).await.unwrap();
        assert!(!info.trusted);
        assert!(info.problem.unwrap().contains("the server itself"));
        assert_eq!(requests.load(Ordering::Relaxed), 0);
        let parsed = describe(&server.certificate).unwrap();
        assert_eq!(parsed.sha256, info.sha256);
        assert!(!parsed.trusted);
    }

    #[tokio::test]
    async fn servers_without_a_certificate_are_errors() {
        let port = crate::testing::echo_server().await;
        let result = inspect("127.0.0.1", port, &resolver()).await;
        assert!(matches!(result, Err(CertificateError::Connection(_))), "{result:?}");
        let result = inspect("not a host", 443, &resolver()).await;
        assert!(matches!(result, Err(CertificateError::InvalidHost)));
    }

    #[test]
    fn the_number_of_names_is_limited() {
        let names: Vec<_> = (0..500).map(|index| format!("site{index}.test")).collect();
        let certificate = rcgen::generate_simple_self_signed(names).unwrap().cert;
        assert_eq!(describe(certificate.der()).unwrap().dns_names.len(), MAX_NAMES);
        assert_eq!(describe(b"junk"), None);
    }
}
