//! TLS setup. LocalDrop uses TLS 1.3 with self-signed certificates and
//! *does not* use a CA trust store; instead every peer's certificate
//! fingerprint (SHA-256 of DER) is pinned in the local trust list after the
//! user completes a PIN based pairing. Both endpoints present certificates,
//! so each side always knows the fingerprint of the party it is talking to.

use crate::identity::Identity;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{ring as provider, CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{ClientConfig, DigitallySignedStruct, DistinguishedName, ServerConfig};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use std::sync::Arc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::TlsConnector;

fn provider() -> Arc<CryptoProvider> {
    Arc::new(provider::default_provider())
}

/// Installs the ring crypto provider as the process default (idempotent).
pub fn install_default_provider() {
    let _ = provider::default_provider().install_default();
}

/// Client-side verifier that accepts any certificate. Identity is established
/// by pinning the SHA-256 fingerprint of the certificate the peer presented.
#[derive(Debug)]
struct AcceptAnyServer(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for AcceptAnyServer {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.supported_schemes()
    }
}

/// Server-side verifier that accepts any client certificate (identity is
/// pinned by fingerprint after pairing).
#[derive(Debug)]
struct AcceptAnyClient(WebPkiSupportedAlgorithms);

impl ClientCertVerifier for AcceptAnyClient {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.supported_schemes()
    }
}

pub fn client_config(identity: &Identity) -> Result<ClientConfig, String> {
    ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAnyServer(
            provider().signature_verification_algorithms,
        )))
        .with_client_auth_cert(vec![identity.cert_der.clone()], identity.private_key())
        .map_err(|e| format!("client certificate: {}", e))
}

pub fn server_config(identity: &Identity) -> Result<ServerConfig, String> {
    ServerConfig::builder()
        .with_client_cert_verifier(Arc::new(AcceptAnyClient(
            provider().signature_verification_algorithms,
        )))
        .with_single_cert(vec![identity.cert_der.clone()], identity.private_key())
        .map_err(|e| format!("server certificate: {}", e))
}

pub fn connector(identity: &Identity) -> Result<TlsConnector, String> {
    Ok(TlsConnector::from(Arc::new(client_config(identity)?)))
}

pub fn acceptor(identity: &Identity) -> Result<TlsAcceptor, String> {
    Ok(TlsAcceptor::from(Arc::new(server_config(identity)?)))
}

/// Extracts the pinned fingerprint of the TLS peer's certificate.
pub fn peer_fingerprint<S>(stream: &tokio_rustls::TlsStream<S>) -> Option<String> {
    let (_, conn) = stream.get_ref();
    conn.peer_certificates()
        .and_then(|certs| certs.first())
        .map(|c| crate::util::sha256_hex(c.as_ref()))
}
