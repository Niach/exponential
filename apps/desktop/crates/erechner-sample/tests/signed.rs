//! #VAPP-318: the committed signed envelopes (samples/apps/v7/rechnungen,
//! shopify-rechnungen) verify under the samples' pinned signer, and their
//! bodies are exactly what the `.express` sources compile to (re-sign with
//! `erechner-pack` after a source change).

use erechner_sample::{packages, pinned_signer, test_ports, v7_dir, verify};
use eui_core::host::package7::{check_package_envelope, Verification, ENGINE_VERSION};
use serde_json::Value;

#[test]
fn the_signed_samples_verify_and_match_their_sources() {
    let dir = tempfile::tempdir().unwrap();
    let ports = test_ports("127.0.0.1:9".parse().unwrap(), "127.0.0.1:9".parse().unwrap(), dir.path());
    let mut kinds = ports.registry.kinds();
    kinds.extend(["seq".to_string(), "app".to_string(), "ui".to_string()]);
    for fresh in packages(&ports.registry).unwrap() {
        let id = fresh["id"].as_str().unwrap();
        let text = std::fs::read_to_string(v7_dir().join(id).join("package.json")).unwrap_or_else(|_| panic!("{id}: not signed yet (erechner-pack)"));
        let signed: Value = serde_json::from_str(&text).unwrap();
        check_package_envelope(&signed, Some(&kinds), ENGINE_VERSION).unwrap_or_else(|r| panic!("{id}: {r:?}"));
        match verify(&signed) {
            Verification::Valid { key, hash } => {
                assert_eq!(key, pinned_signer(), "{id}: signer");
                assert_eq!(hash, signed["hash"].as_str().unwrap());
            }
            other => panic!("{id}: {other:?}"),
        }
        let mut a = signed.clone();
        let o = a.as_object_mut().unwrap();
        o.remove("hash");
        o.remove("signature");
        assert!(a == fresh, "{id}: the signed package is stale: re-sign with erechner-pack");
    }
}
