//! HTTPS requests, checked against the certificates that the operating system trusts.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::ClientConfig;
use rustls::crypto::CryptoProvider;
use rustls_platform_verifier::BuilderVerifierExt;
use ureq::config::IpFamily;
use ureq::tls::{RootCerts, TlsConfig};

/// Names the application and its version, and nothing about the user or the computer.
pub(crate) const USER_AGENT: &str = concat!("SlothBar/", env!("CARGO_PKG_VERSION"));

/// How long a connection may take, and how long it may then stay silent.
const PATIENCE: Duration = Duration::from_secs(7);

#[expect(
    deprecated,
    reason = "the alternative adds a large C library to protect secrets that these requests do not have"
)]
fn provider() -> Arc<CryptoProvider> {
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    Arc::clone(PROVIDER.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())))
}

/// Creates a client whose requests end after `limit` at the latest. It refuses connections without
/// encryption, also when a server redirects to one.
pub(crate) fn agent(limit: Duration, family: IpFamily) -> ureq::Agent {
    build(limit, family, true)
}

/// Creates a client for a server that the user entered. A server in the home may lack encryption,
/// but an address that starts with `https://` never leads to a connection without it.
pub(crate) fn agent_for(address: &str, limit: Duration) -> ureq::Agent {
    build(limit, IpFamily::Any, !address.starts_with("http://"))
}

fn build(limit: Duration, family: IpFamily, https_only: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(https_only)
        .user_agent(USER_AGENT)
        .ip_family(family)
        .timeout_global(Some(limit))
        .timeout_connect(Some(PATIENCE))
        .timeout_per_read(Some(PATIENCE))
        .timeout_per_write(Some(PATIENCE))
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .unversioned_rustls_crypto_provider(provider())
                .build(),
        )
        .build()
        .new_agent()
}

/// The same trust settings for a connection that is not a plain request.
pub(crate) fn tls() -> Result<Arc<ClientConfig>, rustls::Error> {
    Ok(Arc::new(
        ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()?
            .with_platform_verifier()?
            .with_no_client_auth(),
    ))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    #[test]
    fn only_servers_entered_without_encryption_are_used_without_it() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listens");
        let url = format!("http://{}/", listener.local_addr().expect("has an address"));
        let limit = Duration::from_secs(5);
        for strict in [
            agent(limit, IpFamily::Any),
            agent_for("https://speed.example.com/", limit),
        ] {
            assert!(matches!(
                strict.get(&url).call(),
                Err(ureq::Error::RequireHttpsOnly(_))
            ));
        }
        let server = thread::spawn(move || {
            // The refused requests must not have connected, so this is the first one.
            let (mut stream, _) = listener.accept().expect("accepts");
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        });
        let answer = agent_for(&url, limit).get(&url).call().expect("answers");
        assert_eq!(answer.status(), 204);
        server.join().expect("ends");
    }
}
