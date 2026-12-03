//! Compile and sign the erechner sample packages into
//! samples/apps/v7/<id>/package.json (the signed format 7 envelopes the
//! desktop's "Install from file" takes), with the samples' pinned signer:
//!
//!   EXP_APP_TEMPLATES_SEED=<32 bytes, base64url> cargo run -p erechner-sample --bin erechner-pack
//!
//! `tests/signed.rs` checks the committed files: they verify under the
//! pinned key and their bodies are what the sources compile to.

use std::path::PathBuf;

use eui_core::host::package7::base64url_decode;

fn main() {
    let seed = std::env::var("EXP_APP_TEMPLATES_SEED").ok().and_then(|s| base64url_decode(s.trim())).filter(|s| s.len() == 32).expect("EXP_APP_TEMPLATES_SEED: 32 bytes, unpadded base64url");
    let seed: [u8; 32] = seed.try_into().unwrap();
    let dir = tempfile_dir();
    let ports = erechner_sample::test_ports("127.0.0.1:9".parse().unwrap(), "127.0.0.1:9".parse().unwrap(), &dir);
    let pinned = erechner_sample::pinned_signer();
    for env in erechner_sample::packages(&ports.registry).unwrap_or_else(|e| panic!("compile: {e:?}")) {
        let signed = erechner_sample::sign(&env, &seed);
        assert_eq!(signed["signature"]["key"], pinned.as_str(), "the seed is not the samples' pinned signer");
        let id = signed["id"].as_str().unwrap();
        let out = erechner_sample::v7_dir().join(id);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("package.json"), format!("{}\n", serde_json::to_string_pretty(&signed).unwrap())).unwrap();
        println!("signed samples/apps/v7/{id}/package.json {}", signed["hash"].as_str().unwrap());
    }
    let _ = std::fs::remove_dir_all(dir);
}

fn tempfile_dir() -> PathBuf {
    std::env::temp_dir().join(format!("erechner-pack-{}", std::process::id()))
}
