//! Android app (`android/`): the proof that this server and the signed APK belong together, which Android requires
//! before it lets the app use the passkeys of this address.

use axum::Json;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use webauthn_rs::prelude::Url;

/// Never changes: Android would see another app.
const PACKAGE: &str = "io.github.linventif.bks";

/// SHA-256 fingerprint of the certificate that signs the APK. It is public:
/// `keytool -list -v -keystore bks.jks`.
const CERT_SHA256: [u8; 32] = [
    0x8F, 0xDE, 0x22, 0x37, 0x5F, 0x0A, 0x60, 0x4D, 0x07, 0x1A, 0x69, 0xD8, 0x06, 0x63, 0x63, 0x16, //
    0x6C, 0x73, 0xA5, 0xC8, 0xAA, 0x02, 0xF5, 0x50, 0xD2, 0xAF, 0xC9, 0xAC, 0x41, 0xD0, 0xEF, 0x56,
];

/// `GET /.well-known/assetlinks.json`: read by Android before it hands over a passkey, and by the app itself to
/// recognise a bks server when an address is typed.
pub async fn asset_links() -> Json<Value> {
    let fingerprint: Vec<String> = CERT_SHA256.iter().map(|b| format!("{b:02X}")).collect();
    Json(json!([{
        "relation": ["delegate_permission/common.get_login_creds"],
        "target": {
            "namespace": "android_app",
            "package_name": PACKAGE,
            "sha256_cert_fingerprints": [fingerprint.join(":")],
        },
    }]))
}

/// In the app, Android signs passkey challenges with this origin instead of the address of the site.
pub fn webauthn_origin() -> Url {
    Url::parse(&format!("android:apk-key-hash:{}", URL_SAFE_NO_PAD.encode(CERT_SHA256))).expect("constant origin")
}

/// Link that opens the app from a browser page. It names the package, so that no other app can answer.
pub fn open_link() -> String {
    format!("intent://open#Intent;scheme=bks;package={PACKAGE};end")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Auth, Client};
    use crate::db;
    use anyhow::Result;
    use openssl::bn::BigNumContext;
    use openssl::ec::{EcGroup, EcKey};
    use openssl::ecdsa::EcdsaSig;
    use openssl::nid::Nid;
    use openssl::pkey::Private;
    use sha2::{Digest, Sha256};

    const RP: &str = "bks.example.com";
    /// Same package, signed with another key: what a modified copy of the app would send.
    const OTHER_APK: &str = "android:apk-key-hash:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn b64(bytes: &[u8]) -> String {
        URL_SAFE_NO_PAD.encode(bytes)
    }

    /// A phone: one key pair, and the answers Android builds with it.
    struct Phone(EcKey<Private>);

    impl Phone {
        fn new() -> Self {
            Self(EcKey::generate(&EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap()).unwrap())
        }

        fn client_data(kind: &str, options: &Value, origin: &str) -> Vec<u8> {
            let challenge = &options["publicKey"]["challenge"];
            json!({ "type": kind, "challenge": challenge, "origin": origin, "crossOrigin": false }).to_string().into_bytes()
        }

        fn auth_data(flags: u8) -> Vec<u8> {
            let mut data = Sha256::digest(RP).to_vec();
            data.push(flags);
            data.extend([0; 4]);
            data
        }

        fn register(&self, options: &Value, origin: &str) -> Value {
            let (mut x, mut y) = (openssl::bn::BigNum::new().unwrap(), openssl::bn::BigNum::new().unwrap());
            let mut ctx = BigNumContext::new().unwrap();
            self.0.public_key().affine_coordinates(self.0.group(), &mut x, &mut y, &mut ctx).unwrap();
            // Present, verified, with a new credential; then its 16-byte identifier and its COSE public key.
            let mut auth = Self::auth_data(0x45);
            auth.extend([0; 16]);
            auth.extend([0, 16]);
            auth.extend([7; 16]);
            auth.extend([0xA5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]);
            auth.extend(x.to_vec_padded(32).unwrap());
            auth.extend([0x22, 0x58, 0x20]);
            auth.extend(y.to_vec_padded(32).unwrap());
            // CBOR: { "fmt": "none", "attStmt": {}, "authData": <bytes> }
            let mut object = b"\xA3\x63fmt\x64none\x67attStmt\xA0\x68authData\x58".to_vec();
            object.push(auth.len() as u8);
            object.extend(auth);
            json!({
                "id": b64(&[7; 16]), "rawId": b64(&[7; 16]), "type": "public-key",
                "response": {
                    "attestationObject": b64(&object),
                    "clientDataJSON": b64(&Self::client_data("webauthn.create", options, origin)),
                },
            })
        }

        fn sign_in(&self, options: &Value, origin: &str) -> Value {
            let client_data = Self::client_data("webauthn.get", options, origin);
            let auth = Self::auth_data(0x05);
            let signed = Sha256::digest([auth.as_slice(), Sha256::digest(&client_data).as_slice()].concat());
            let signature = EcdsaSig::sign(&signed, &self.0).unwrap().to_der().unwrap();
            json!({
                "id": b64(&[7; 16]), "rawId": b64(&[7; 16]), "type": "public-key",
                "response": { "authenticatorData": b64(&auth), "clientDataJSON": b64(&client_data), "signature": b64(&signature) },
            })
        }
    }

    fn register(auth: &Auth, conn: &rusqlite::Connection, phone: &Phone, origin: &str) -> Result<String> {
        let token = auth.new_enroll_token();
        let (id, options) = auth.start_registration(conn, &token)?;
        let answer = phone.register(&serde_json::to_value(options)?, origin);
        let client = Client { user_agent: None, ip: None };
        auth.finish_registration(conn, &id, &token, "phone", &serde_json::from_value(answer)?, &client)
    }

    fn sign_in(auth: &Auth, conn: &rusqlite::Connection, phone: &Phone, origin: &str) -> Result<String> {
        let (id, options) = auth.start_login(conn)?;
        let answer = phone.sign_in(&serde_json::to_value(options)?, origin);
        auth.finish_login(conn, &id, &serde_json::from_value(answer)?, &Client { user_agent: None, ip: None })
    }

    #[test]
    fn passkeys_work_in_the_signed_app_only() {
        let conn = db::open(std::path::Path::new(":memory:")).unwrap();
        let auth = Auth::new(&format!("https://{RP}")).unwrap();
        let phone = Phone::new();

        assert!(register(&auth, &conn, &phone, OTHER_APK).is_err());
        register(&auth, &conn, &phone, webauthn_origin().as_str()).unwrap();

        sign_in(&auth, &conn, &phone, webauthn_origin().as_str()).unwrap();
        // The same passkey still opens the site in a browser.
        sign_in(&auth, &conn, &phone, &format!("https://{RP}")).unwrap();
        assert!(sign_in(&auth, &conn, &phone, OTHER_APK).is_err());
        assert!(sign_in(&auth, &conn, &Phone::new(), webauthn_origin().as_str()).is_err());
    }
}
