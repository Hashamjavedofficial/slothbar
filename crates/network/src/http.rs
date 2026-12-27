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

/// Creates a client whose requests end after `limit` at the latest.
pub(crate) fn agent(limit: Duration, family: IpFamily) -> ureq::Agent {
    ureq::Agent::config_builder()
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
