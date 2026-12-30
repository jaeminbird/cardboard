//! Whether an image was signed by whoever has a key: the two ways in which `cosign sign --key` writes that down, each
//! held against the key and against the checksum of the image.

use crate::sandbox::secret::from_base64;
use serde_json::Value;
use std::path::Path;

/// The kind of what is signed in the older way, and of the bundle that holds all of it in the newer one.
pub const SIMPLE: &str = "application/vnd.dev.cosign.simplesigning.v1+json";
pub const BUNDLE: &str = "application/vnd.dev.sigstore.bundle.v0.3+json";

/// What a statement says that is the signature of an image, and no other word about it.
pub const SIGNS: &str = "https://sigstore.dev/cosign/sign/v1";

/// What stands before the point in a public key for ECDSA on P-256, as X.509 writes one.
const P256: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d,
    0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// The public half of a key that images are signed with.
#[derive(Debug)]
pub struct Key {
    /// The file it was read from, as it was given.
    pub file: String,
    /// Its checksum, by which it is known again whatever its file is called.
    pub sum: String,
    point: Vec<u8>,
}

impl Key {
    /// A key as `cosign generate-key-pair` writes it to `cosign.pub`.
    pub fn read(file: &str) -> Result<Key, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("--signed-by {file}: {e}"))?;
        Key::of(file, &text)
    }

    fn of(file: &str, text: &str) -> Result<Key, String> {
        let wrong = || {
            format!(
                "--signed-by {file}: it is no public key for ECDSA on P-256 in PEM, such as the `cosign.pub` that \
                 `cosign generate-key-pair` writes"
            )
        };
        let inner = text.trim().strip_prefix("-----BEGIN PUBLIC KEY-----").ok_or_else(wrong)?;
        let inner = inner.strip_suffix("-----END PUBLIC KEY-----").ok_or_else(wrong)?;
        let whole = from_base64(&inner.split_whitespace().collect::<String>()).ok_or_else(wrong)?;
        let point = whole.strip_prefix(&P256).filter(|point| point.len() == 65 && point[0] == 4).ok_or_else(wrong)?;
        Ok(Key { file: file.to_string(), sum: crate::fetch::sum_of(&whole), point: point.to_vec() })
    }

    fn signed(&self, text: &[u8], signature: &str) -> bool {
        let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_ASN1, &self.point);
        from_base64(signature).is_some_and(|signature| key.verify(text, &signature).is_ok())
    }

    /// The older way: a text that names the image, and its signature beside it.
    pub fn signed_simply(&self, text: &[u8], signature: &str, image: &[String]) -> bool {
        if !self.signed(text, signature) {
            return false;
        }
        let said: Value = serde_json::from_slice(text).unwrap_or_default();
        said["critical"]["type"] == "cosign container image signature"
            && said["critical"]["image"]["docker-manifest-digest"].as_str().is_some_and(|sum| image.iter().any(|i| i == sum))
    }

    /// The newer way: a bundle that holds a statement about the image. What else is stated of an image, such as what it is
    /// made of, is kept in the same place under the same key, and is no word for the image itself.
    pub fn signed_in_a_bundle(&self, bundle: &[u8], image: &[String]) -> bool {
        let bundle: Value = serde_json::from_slice(bundle).unwrap_or_default();
        let envelope = &bundle["dsseEnvelope"];
        let kind = envelope["payloadType"].as_str().unwrap_or_default();
        let Some(text) = envelope["payload"].as_str().and_then(from_base64) else { return false };
        let mut covered = format!("DSSEv1 {} {kind} {} ", kind.len(), text.len()).into_bytes();
        covered.extend(&text);
        let mut signatures = envelope["signatures"].as_array().into_iter().flatten().filter_map(|s| s["sig"].as_str());
        if kind != "application/vnd.in-toto+json" || !signatures.any(|signature| self.signed(&covered, signature)) {
            return false;
        }
        let said: Value = serde_json::from_slice(&text).unwrap_or_default();
        said["_type"] == "https://in-toto.io/Statement/v1"
            && said["predicateType"] == SIGNS
            && said["subject"].as_array().into_iter().flatten().any(|subject| {
                let sum = subject["digest"]["sha256"].as_str().unwrap_or_default();
                image.iter().any(|image| image.strip_prefix("sha256:") == Some(sum))
            })
    }
}

/// Whether a bundle is meant to be the signature of an image, whoever made it.
pub fn is_a_signature(bundle: &[u8]) -> bool {
    let bundle: Value = serde_json::from_slice(bundle).unwrap_or_default();
    let text = bundle["dsseEnvelope"]["payload"].as_str().and_then(from_base64).unwrap_or_default();
    serde_json::from_slice::<Value>(&text).is_ok_and(|said| said["predicateType"] == SIGNS)
}

/// Whether a signature was made by somebody who signed in, and not with a key.
pub fn by_a_sign_in(bundle: &[u8]) -> bool {
    let bundle: Value = serde_json::from_slice(bundle).unwrap_or_default();
    let how = &bundle["verificationMaterial"];
    how["certificate"].is_object() || how["x509CertificateChain"].is_object()
}

/// Whether an image that is here was held against this key when it was fetched.
pub fn held_against(image: &crate::image::Image, key: &Key) -> Result<(), String> {
    match image.signed_by.as_ref() == Some(&key.sum) {
        true => Ok(()),
        false => Err(format!(
            "the image {0} is here already and was not held against {1} when it was fetched: `cardboard image drop {0}` \
             removes it, and then it is fetched again and held against the key",
            image.name,
            Path::new(&key.file).display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All of this was written by cosign 3.1.7, with keys that were thrown away.
    const OLDER: (&str, &str, &str, &str) = (
        "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEKlYLTjZn2et3/oUvTdkfsJVLcRKVS18fd1O7mtNf4FiG9qvsLvu+qCYh7/1gs8kcQQkE0RhlcPK3KhFAkZ6vsg==",
        "MEUCIG7OfP6qQtKoT3j5xqpEkR3aZRsK1NgShWeLGLgngOQWAiEAlP2VBYcKwIsaspRRnc9tzh9oHz6JFQa3rKsvHNLidaw=",
        r#"{"critical":{"identity":{"docker-reference":"localhost:45909/a/b"},"image":{"docker-manifest-digest":"sha256:1f25a9891708b5679c3fea805894a483109954c53d7aa98ade6578dd9f270d33"},"type":"cosign container image signature"},"optional":null}"#,
        "sha256:1f25a9891708b5679c3fea805894a483109954c53d7aa98ade6578dd9f270d33",
    );
    const NEWER: (&str, &str, &str, &str) = (
        "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEooqTG/SCFKUJZ+tmMRTebcNXDaQnkVxJNgpDbl0GaBOxQcgFTZyuauOpwgkFdAf5QF5S6EmCeIDX5TDZxEryRg==",
        r#"{"mediaType":"application/vnd.dev.sigstore.bundle.v0.3+json","verificationMaterial":{"publicKey":{"hint":"e/sfrP+6ltAu7QXBXIgzu9t8sSLRRoGATyMEsyGrdOs="}},"dsseEnvelope":{"payload":"eyJfdHlwZSI6Imh0dHBzOi8vaW4tdG90by5pby9TdGF0ZW1lbnQvdjEiLCJzdWJqZWN0IjpbeyJkaWdlc3QiOnsic2hhMjU2IjoiNDQ4MTYzZmU5MmYzZGNkODk0OTllOTZjMTJhZmZmYmNjNzhmMDQ1YmMwMjA2YzFhN2U5YzQ2NGRhMDA0ODFmYSJ9LCJhbm5vdGF0aW9ucyI6e319XSwicHJlZGljYXRlVHlwZSI6Imh0dHBzOi8vc2lnc3RvcmUuZGV2L2Nvc2lnbi9zaWduL3YxIiwicHJlZGljYXRlIjp7fX0=","payloadType":"application/vnd.in-toto+json","signatures":[{"sig":"MEUCIF464mM/y0MZGh6+m9pGXh36RmqARUkZi59sU85Q7idVAiEAlEcn907iiboG8OMB5qfcHB/2CWN32MWnh+89UvycKRQ="}]}}"#,
        r#"{"mediaType":"application/vnd.dev.sigstore.bundle.v0.3+json","verificationMaterial":{"publicKey":{"hint":"e/sfrP+6ltAu7QXBXIgzu9t8sSLRRoGATyMEsyGrdOs="}},"dsseEnvelope":{"payload":"eyJfdHlwZSI6Imh0dHBzOi8vaW4tdG90by5pby9TdGF0ZW1lbnQvdjAuMSIsInN1YmplY3QiOlt7Im5hbWUiOiJsb2NhbGhvc3Q6NDY1MzEvYS9iIiwiZGlnZXN0Ijp7InNoYTI1NiI6IjQ0ODE2M2ZlOTJmM2RjZDg5NDk5ZTk2YzEyYWZmZmJjYzc4ZjA0NWJjMDIwNmMxYTdlOWM0NjRkYTAwNDgxZmEifX1dLCJwcmVkaWNhdGVUeXBlIjoiaHR0cHM6Ly9jb3NpZ24uc2lnc3RvcmUuZGV2L2F0dGVzdGF0aW9uL3YxIiwicHJlZGljYXRlIjp7IkRhdGEiOiJ7XCJhXCI6MX1cbiIsIlRpbWVzdGFtcCI6IjIwMjYtMTItMzBUMDk6Mzc6MjRaIn19","payloadType":"application/vnd.in-toto+json","signatures":[{"sig":"MEUCIH0marFsO0OAbuYaPimZ+7miJE1+IfT9awpr+Dnako1hAiEAqpVelnkQU7hyBtC4g4ZINSnvIMQWTFwi1GQcmsqDTJE="}]}}"#,
        "sha256:448163fe92f3dcd89499e96c12afffbcc78f045bc0206c1a7e9c464da00481fa",
    );

    fn key(point: &str) -> Key {
        Key::of("cosign.pub", &format!("-----BEGIN PUBLIC KEY-----\n{point}\n-----END PUBLIC KEY-----\n")).unwrap()
    }

    #[test]
    fn a_signature_of_either_kind_holds_for_its_key_its_image_and_its_text_alone() {
        let (older, newer) = (key(OLDER.0), key(NEWER.0));
        let (image, other) = (vec!["sha256:0".to_string(), OLDER.3.to_string()], vec![NEWER.3.to_string()]);
        assert!(older.signed_simply(OLDER.2.as_bytes(), OLDER.1, &image));
        assert!(!newer.signed_simply(OLDER.2.as_bytes(), OLDER.1, &image), "another key");
        assert!(!older.signed_simply(OLDER.2.as_bytes(), OLDER.1, &other), "another image");
        assert!(!older.signed_simply(OLDER.2.replace("a/b", "a/c").as_bytes(), OLDER.1, &image), "another text");
        assert!(newer.signed_in_a_bundle(NEWER.1.as_bytes(), &other));
        assert!(!older.signed_in_a_bundle(NEWER.1.as_bytes(), &other), "another key");
        assert!(!newer.signed_in_a_bundle(NEWER.1.as_bytes(), &image), "another image");
        for broken in ["", "{}", "[]", "null", "not json"] {
            assert!(
                !newer.signed_in_a_bundle(broken.as_bytes(), &other) && !older.signed_simply(broken.as_bytes(), "", &image)
            );
        }
        let mut bundle: Value = serde_json::from_str(NEWER.1).unwrap();
        bundle["dsseEnvelope"]["payloadType"] = "text/plain".into();
        assert!(!newer.signed_in_a_bundle(bundle.to_string().as_bytes(), &other), "another kind");
    }

    #[test]
    fn what_else_is_stated_of_an_image_under_the_same_key_is_not_its_signature() {
        let key = key(NEWER.0);
        let bundle: Value = serde_json::from_str(NEWER.2).unwrap();
        let envelope = &bundle["dsseEnvelope"];
        let text = from_base64(envelope["payload"].as_str().unwrap()).unwrap();
        let mut covered = format!("DSSEv1 28 application/vnd.in-toto+json {} ", text.len()).into_bytes();
        covered.extend(&text);
        assert!(key.signed(&covered, envelope["signatures"][0]["sig"].as_str().unwrap()), "the key did sign it");
        assert!(String::from_utf8_lossy(&text).contains(&NEWER.3[7..]), "and it names the image");
        assert!(!key.signed_in_a_bundle(NEWER.2.as_bytes(), &[NEWER.3.to_string()]));
        assert!(is_a_signature(NEWER.1.as_bytes()) && !is_a_signature(NEWER.2.as_bytes()));
        assert!(!by_a_sign_in(NEWER.1.as_bytes()));
        assert!(by_a_sign_in(br#"{"verificationMaterial": {"certificate": {"rawBytes": "AA=="}}}"#));
    }

    #[test]
    fn a_file_that_is_no_such_key_is_told_so() {
        let curve = "MHYwEAYHKoZIzj0CAQYFK4EEACIDYgAE";
        for text in [
            "",
            "nothing",
            "-----BEGIN PUBLIC KEY-----",
            &format!("-----BEGIN PUBLIC KEY-----\n{curve}\n-----END PUBLIC KEY-----"),
        ] {
            assert!(Key::of("k", text).unwrap_err().contains("--signed-by k: it is no public key"), "{text}");
        }
        assert_eq!(key(NEWER.0).sum.len(), 71);
    }
}
