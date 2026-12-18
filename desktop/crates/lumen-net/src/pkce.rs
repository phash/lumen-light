//! PKCE S256 (RFC 7636) und Zufallswerte fuer `state` und Multipart-Grenzen.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

use crate::auth::Secret;

/// `code_challenge` = BASE64URL(SHA-256(ASCII(code_verifier))), ohne Auffuellung (RFC 7636 4.2).
pub fn challenge_s256(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// `bytes` Zufallsbytes aus dem Betriebssystem als BASE64URL ohne Auffuellung.
///
/// Panik nur, wenn das Betriebssystem keinen Zufall liefert (dann ist kein sicherer Login moeglich).
pub(crate) fn random_urlsafe(bytes: usize) -> String {
    let mut puffer = vec![0u8; bytes];
    getrandom::fill(&mut puffer).expect("Zufall vom Betriebssystem");
    URL_SAFE_NO_PAD.encode(&puffer)
}

/// Verifier (32 Zufallsbytes = 43 Zeichen, RFC 7636 4.1) mit passender Challenge.
pub(crate) struct Pkce {
    pub(crate) verifier: Secret,
    pub(crate) challenge: String,
}

impl Pkce {
    pub(crate) fn new() -> Self {
        let verifier = random_urlsafe(32);
        let challenge = challenge_s256(&verifier);
        Self {
            verifier: Secret::new(verifier),
            challenge,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifier_laenge_und_zeichen() {
        let p = Pkce::new();
        let v = p.verifier.expose();
        assert_eq!(v.len(), 43);
        assert!(
            v.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(p.challenge, challenge_s256(v));
        assert_ne!(Pkce::new().verifier.expose(), v, "jedes Mal neu");
    }
}
