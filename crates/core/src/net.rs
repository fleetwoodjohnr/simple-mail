//! Connections to mail servers, and ordinary web requests.

use std::fmt::Debug;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, Error as TlsError, SignatureScheme};

use crate::model::{Security, Server};
use crate::{Error, Result};

pub trait Io: AsyncRead + AsyncWrite + Unpin + Send + Sync + Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Sync + Debug> Io for T {}

pub type Stream = Box<dyn Io>;

pub fn is_local(host: &str) -> bool {
    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The certificate of a server on this computer (Proton Mail Bridge signs its own): whatever it
/// showed the first time is what it must keep showing.
#[derive(Debug)]
struct Pinned {
    expected: Option<Vec<u8>>,
    seen: Arc<Mutex<Option<Vec<u8>>>>,
    provider: CryptoProvider,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer,
        _: &[CertificateDer],
        _: &ServerName,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, TlsError> {
        if self.expected.as_ref().is_some_and(|e| e.as_slice() != cert.as_ref()) {
            return Err(TlsError::General("the local server's certificate has changed".into()));
        }
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(cert.as_ref().to_vec());
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// A connection ready to speak IMAP. `pin` holds the certificate of a local server, filled in
/// on first use.
pub async fn connect(server: &Server, pin: &mut Option<Vec<u8>>) -> Result<Stream> {
    open(server, pin, false).await
}

/// The same for a sending server, whose STARTTLS is asked for differently.
pub async fn connect_smtp(server: &Server, pin: &mut Option<Vec<u8>>) -> Result<Stream> {
    open(server, pin, true).await
}

async fn open(server: &Server, pin: &mut Option<Vec<u8>>, smtp: bool) -> Result<Stream> {
    let local = is_local(&server.host);
    if server.security == Security::Plain && !local {
        return Err(Error::new("An unencrypted connection is only allowed to a server on this computer"));
    }
    let address = (server.host.as_str(), server.port);
    let mut tcp = tokio::time::timeout(Duration::from_secs(30), TcpStream::connect(address))
        .await
        .map_err(|_| Error::new(format!("{} did not answer", server.host)))?
        .map_err(|e| Error::new(format!("Couldn't reach {}: {e}", server.host)))?;
    tcp.set_nodelay(true)?;
    if server.security == Security::Plain {
        return Ok(Box::new(tcp));
    }
    if server.security == Security::Starttls {
        starttls(&mut tcp, smtp).await?;
    }
    let provider = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider();
    let seen = Arc::new(Mutex::new(None));
    let builder =
        ClientConfig::builder_with_provider(Arc::new(provider.clone())).with_safe_default_protocol_versions().map_err(tls_error)?;
    let config = if local {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned { expected: pin.clone(), seen: seen.clone(), provider }))
            .with_no_client_auth()
    } else {
        let verifier = rustls_platform_verifier::Verifier::new(Arc::new(provider)).map_err(tls_error)?;
        builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth()
    };
    let name = ServerName::try_from(server.host.clone()).map_err(|_| Error::new("That server name is not valid"))?;
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| Error::new(format!("The secure connection to {} failed: {e}", server.host)))?;
    if local {
        *pin = seen.lock().unwrap_or_else(|e| e.into_inner()).clone().or(pin.take());
    }
    Ok(Box::new(stream))
}

fn tls_error(e: TlsError) -> Error {
    Error::new(format!("Secure connection setup failed: {e}"))
}

async fn line(tcp: &mut TcpStream) -> Result<String> {
    // One byte at a time: nothing the server sends before the handshake may be kept for after it.
    let mut out = Vec::new();
    while !out.ends_with(b"\n") {
        if out.len() > 8192 {
            return Err(Error::new("The server sent an unreadable greeting"));
        }
        out.push(tcp.read_u8().await?);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn starttls(tcp: &mut TcpStream, smtp: bool) -> Result<()> {
    let exchange = async {
        if smtp {
            // A reply ends with the first line that has a space after its code.
            async fn reply(tcp: &mut TcpStream, code: &str) -> Result<()> {
                loop {
                    let text = line(tcp).await?;
                    if !text.starts_with(code) {
                        return Err(Error::new("The server refused to encrypt the connection"));
                    }
                    if text.as_bytes().get(3) != Some(&b'-') {
                        return Ok(());
                    }
                }
            }
            reply(tcp, "220").await?;
            tcp.write_all(b"EHLO localhost\r\n").await?;
            reply(tcp, "250").await?;
            tcp.write_all(b"STARTTLS\r\n").await?;
            return reply(tcp, "220").await;
        }
        line(tcp).await?;
        tcp.write_all(b"s0 STARTTLS\r\n").await?;
        loop {
            let reply = line(tcp).await?;
            if let Some(status) = reply.strip_prefix("s0 ") {
                return if status.to_ascii_uppercase().starts_with("OK") {
                    Ok(())
                } else {
                    Err(Error::new("The server refused to encrypt the connection"))
                };
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), exchange).await.map_err(|_| Error::new("The server did not answer"))?
}

/// The one web client: HTTPS only (plain HTTP to this computer), no cookies, bounded.
pub fn http(url: &str) -> ureq::Agent {
    let local = url.strip_prefix("http://").and_then(|r| r.split(['/', ':']).next()).is_some_and(is_local);
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .https_only(!local)
        .user_agent("simple-mail")
        .allow_non_standard_methods(true)
        .http_status_as_error(false)
        .build()
        .into()
}

fn public_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_broadcast() || v.is_unspecified() || v.is_multicast() || v.octets()[0] == 0
                // Carrier-grade NAT, benchmarking and reserved ranges.
                || (v.octets()[0] == 100 && (64..128).contains(&v.octets()[1])) || (v.octets()[0] == 198 && (18..20).contains(&v.octets()[1])) || v.octets()[0] >= 240)
        }
        IpAddr::V6(v) => !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || v.is_unique_local() || v.is_unicast_link_local()),
    }
}

/// A request to an address taken from a message: the public internet only, so that mail cannot
/// be used to reach the router or other machines at home. `form` makes it a POST.
pub fn fetch_public(address: &str, form: Option<&str>, limit: u64) -> Result<(String, Vec<u8>)> {
    let mut url = url::Url::parse(address).map_err(|_| Error::new("Bad web address"))?;
    for _ in 0..4 {
        if !matches!(url.scheme(), "https" | "http") {
            return Err(Error::new("Only web addresses can be fetched"));
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .build()
            .into();
        // ponytail: the name is resolved again by the request (DNS rebinding); a pinned resolver
        // closes that if it ever matters for GET-ing pictures.
        let host = url.host_str().ok_or_else(|| Error::new("Bad web address"))?.trim_matches(['[', ']']).to_string();
        let port = url.port_or_known_default().unwrap_or(443);
        let addresses: Vec<_> = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), port))?.collect();
        if addresses.is_empty() || !addresses.iter().all(|a| public_ip(a.ip())) {
            return Err(Error::new("That address is not on the public internet"));
        }
        let failed = |e: ureq::Error| Error::new(format!("Couldn't fetch it: {e}"));
        let mut response = match form {
            Some(body) => {
                agent.post(url.as_str()).header("Content-Type", "application/x-www-form-urlencoded").send(body).map_err(failed)?
            }
            None => agent.get(url.as_str()).header("User-Agent", "Mozilla/5.0").call().map_err(failed)?,
        };
        let status = response.status().as_u16();
        let header = |n: &str| response.headers().get(n).and_then(|v| v.to_str().ok()).map(str::to_string);
        if (300..400).contains(&status) && form.is_none() {
            url = header("location").and_then(|l| url.join(&l).ok()).ok_or_else(|| Error::new("Bad redirect"))?;
            continue;
        }
        if status >= 400 {
            return Err(Error::new(format!("The server answered {status}")));
        }
        let kind = header("content-type").unwrap_or_default();
        let bytes = response.body_mut().with_config().limit(limit).read_to_vec().map_err(failed)?;
        return Ok((kind, bytes));
    }
    Err(Error::new("Too many redirects"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_cannot_point_the_app_at_the_local_network() {
        for bad in
            ["127.0.0.1", "10.0.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "::ffff:127.0.0.1"]
        {
            assert!(!public_ip(bad.parse().expect("ip")), "{bad}");
        }
        assert!(public_ip("93.184.216.34".parse().expect("ip")));
        assert!(fetch_public("file:///etc/passwd", None, 10).is_err());
        assert!(fetch_public("http://127.0.0.1:9/x", None, 10).is_err());
    }
}
