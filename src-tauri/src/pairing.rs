//! Secure device pairing.
//!
//! The pairing PIN is *not* a random number transmitted over the wire.
//! Both endpoints perform an ephemeral X25519 key exchange and derive the
//! 6-digit PIN plus a short confirmation code from the shared secret:
//!
//! ```text
//!   h    = SHA-256(x25519_shared_secret)
//!   pin  = 6 decimal digits from h[0..4]
//!   code = 8 hex chars from h[4..8]
//! ```
//!
//! The initiating device (A) displays the PIN; the user types it on the
//! responding device (B). Because the PIN is derived from an end-to-end
//! Diffie-Hellman exchange, a man-in-the-middle relaying between the two
//! TLS sessions would produce different shared secrets on each hop, so the
//! typed PIN would not match on B. The short code is shown on both devices
//! and can optionally be compared visually for extra assurance.

use ring::rand::{SecureRandom, SystemRandom};

pub struct PairingKeys {
    secret: x25519_dalek::StaticSecret,
    public: x25519_dalek::PublicKey,
}

pub struct PairingSecrets {
    pub pin: String,
    pub code: String,
}

impl PairingKeys {
    pub fn generate() -> PairingKeys {
        let mut seed = [0u8; 32];
        SystemRandom::new()
            .fill(&mut seed)
            .expect("system rng failed");
        let secret = x25519_dalek::StaticSecret::from(seed);
        let public = x25519_dalek::PublicKey::from(&secret);
        PairingKeys { secret, public }
    }

    pub fn public_base64(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(self.public.as_bytes())
    }

    /// Derives the PIN and confirmation code from the shared secret with `peer_public` (base64).
    pub fn derive(&self, peer_public_b64: &str) -> Result<PairingSecrets, String> {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(peer_public_b64)
            .map_err(|_| "invalid pairing key".to_string())?;
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| "invalid pairing key length".to_string())?;
        let peer = x25519_dalek::PublicKey::from(arr);
        let shared = self.secret.diffie_hellman(&peer);
        let h = ring::digest::digest(&ring::digest::SHA256, shared.as_bytes());
        let d = h.as_ref();
        let num = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000;
        let pin = format!("{:06}", num);
        let code = crate::util::hex(&d[4..8]).to_uppercase();
        Ok(PairingSecrets { pin, code })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_derive_same_pin() {
        let a = PairingKeys::generate();
        let b = PairingKeys::generate();
        let sa = a.derive(&b.public_base64()).unwrap();
        let sb = b.derive(&a.public_base64()).unwrap();
        assert_eq!(sa.pin, sb.pin);
        assert_eq!(sa.code, sb.code);
        assert_eq!(sa.pin.len(), 6);
        assert!(sa.pin.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(sa.code.len(), 8);
    }

    #[test]
    fn different_keys_differ() {
        let a = PairingKeys::generate();
        let b = PairingKeys::generate();
        let c = PairingKeys::generate();
        let s1 = a.derive(&b.public_base64()).unwrap();
        let s2 = a.derive(&c.public_base64()).unwrap();
        assert_ne!(s1.pin, s2.pin);
    }
}
