//! Device identity: a persistent self-signed Ed25519 certificate.
//! The SHA-256 of the certificate DER is the stable device id/fingerprint.

use crate::util::sha256_hex;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::path::Path;

pub struct Identity {
    pub cert_der: CertificateDer<'static>,
    pub key_der: PrivatePkcs8KeyDer<'static>,
    /// SHA-256 of the certificate DER, hex encoded.
    pub fingerprint: String,
}

impl Identity {
    /// Loads the identity from `<dir>/identity/` or creates a fresh one.
    pub fn load_or_create(dir: &Path) -> Result<Identity, String> {
        let id_dir = dir.join("identity");
        let cert_path = id_dir.join("cert.der");
        let key_path = id_dir.join("key.der");

        if cert_path.exists() && key_path.exists() {
            let cert = std::fs::read(&cert_path).map_err(|e| format!("read cert: {}", e))?;
            let key = std::fs::read(&key_path).map_err(|e| format!("read key: {}", e))?;
            let cert_der = CertificateDer::from(cert);
            let key_der = PrivatePkcs8KeyDer::from(key);
            let fingerprint = sha256_hex(cert_der.as_ref());
            log::info!("loaded identity, fingerprint {}", &fingerprint[..16]);
            Ok(Identity {
                cert_der,
                key_der,
                fingerprint,
            })
        } else {
            let (cert_der, key_der) = generate()?;
            std::fs::create_dir_all(&id_dir).map_err(|e| format!("create identity dir: {}", e))?;
            std::fs::write(&cert_path, cert_der.as_ref())
                .map_err(|e| format!("write cert: {}", e))?;
            std::fs::write(&key_path, key_der.secret_pkcs8_der())
                .map_err(|e| format!("write key: {}", e))?;
            let fingerprint = sha256_hex(cert_der.as_ref());
            log::info!("created new identity, fingerprint {}", &fingerprint[..16]);
            Ok(Identity {
                cert_der,
                key_der,
                fingerprint,
            })
        }
    }

    pub fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::from(self.key_der.clone_key())
    }
}

fn generate() -> Result<(CertificateDer<'static>, PrivatePkcs8KeyDer<'static>), String> {
    let certified = rcgen::generate_simple_self_signed(vec!["localdrop".to_string()])
        .map_err(|e| format!("certificate generation failed: {}", e))?;
    let cert_der: CertificateDer<'static> = certified.cert.der().clone();
    let key_der = PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der());
    Ok((cert_der, key_der))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_is_stable() {
        let dir = tempfile::tempdir().unwrap();
        let a = Identity::load_or_create(dir.path()).unwrap();
        let b = Identity::load_or_create(dir.path()).unwrap();
        assert_eq!(a.fingerprint, b.fingerprint);
        assert_eq!(a.cert_der.as_ref(), b.cert_der.as_ref());
        let c = Identity::load_or_create(tempfile::tempdir().unwrap().path()).unwrap();
        assert_ne!(a.fingerprint, c.fingerprint);
    }

    #[test]
    fn identity_builds_tls_configs() {
        let id = Identity::load_or_create(tempfile::tempdir().unwrap().path()).unwrap();
        let server = crate::secure::server_config(&id);
        let client = crate::secure::client_config(&id);
        assert!(server.is_ok());
        assert!(client.is_ok());
    }
}
