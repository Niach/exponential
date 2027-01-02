//! By hand, in a container: a real Dovecot and Postfix on `localhost` (993,
//! and 587, which starts in the clear) with the user `lea`, and a real
//! gnome-keyring on the session bus. `MAIL_ROOT` is the server's certificate
//! (DER), `MAIL_PASSWORD` the user's password.
//!
//! ```text
//! dbus-run-session -- sh -c 'echo -n x | gnome-keyring-daemon --unlock --components=secrets; real --ignored --nocapture'
//! ```

use std::sync::Arc;
use std::time::{Duration, Instant};

use ede_connectors::keyring::{Keyring, KeyringError, SecretService};
use ede_connectors::mail::{tls::Trust, Mail};
use serde_json::{json, Value};

fn until(mail: &Mail, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        let now = mail.snapshot();
        if wanted(&now) {
            println!("{what}: {:?}", started.elapsed());
            return now;
        }
        assert!(started.elapsed() < Duration::from_secs(40), "{what}: {now:#}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "needs a mail server and a keyring of its own"]
fn a_mail_goes_around() {
    let dir = tempfile::tempdir().unwrap();
    let password = std::env::var("MAIL_PASSWORD").unwrap();
    let root = std::fs::read(std::env::var("MAIL_ROOT").unwrap()).unwrap();
    let keyring = Arc::new(SecretService::session());
    let mail = Mail::new(dir.path().into(), keyring.clone(), Trust { extra: Some(root.into()) });
    mail.start(Box::new(|| {}));
    let call = |action: &str, args: Value| mail.call(action, &args).unwrap_or_else(|e| panic!("{action}: {e}"));
    let servers = json!({"imap": "localhost", "imapPort": 993, "smtp": "localhost", "smtpPort": 587, "user": "lea"});
    call("add", json!({"address": "lea@example.com", "password": "wrong", "servers": servers}));
    let now = until(&mail, "refused", |s| s["setup"]["state"] == "failed");
    assert_eq!(now["setup"]["trouble"], "refused");
    call("add", json!({"address": "lea@example.com", "password": password, "name": "Lea Körner", "servers": servers}));
    let now = until(&mail, "in", |s| s["setup"]["state"] != "checking" && !s["accounts"][0]["synced"].is_null());
    let account = now["accounts"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(keyring.get(&account), Ok(Some(password)));
    for m in now["mails"].as_array().unwrap() {
        let open = call("open", json!({"mail": m["id"]}));
        println!("{} | {} | {} files | {}", m["from"], m["subject"], m["attachments"], open["text"]);
    }
    let before = now["mails"].as_array().unwrap().len();
    call("send", json!({"account": account, "to": ["lea@example.com"], "subject": "Grüße", "text": "Schön:\n.\nEnde"}));
    until(&mail, "sent", |s| s["outbox"].as_array().unwrap().is_empty());
    let arrived = (0..20).find_map(|_| {
        std::thread::sleep(Duration::from_millis(500));
        call("check", json!({}));
        let now = mail.snapshot();
        (now["mails"].as_array().unwrap().len() > before).then(|| now["mails"][0].clone())
    });
    let arrived = arrived.expect("the mail comes back");
    assert_eq!((&arrived["subject"], &arrived["from"]["name"]), (&json!("Grüße"), &json!("Lea Körner")));
    assert_eq!(call("open", json!({"mail": arrived["id"]}))["text"][0]["text"], "Schön:\n.\nEnde");
    call("archive", json!({"mail": arrived["id"]}));
    until(&mail, "archived", |s| s["mails"].as_array().unwrap().len() == before);
    std::thread::sleep(Duration::from_secs(2));
    assert!(mail.snapshot()["notices"].as_array().unwrap().is_empty() && mail.snapshot()["accounts"][0]["trouble"].is_null(), "{:#}", mail.snapshot());
    call("remove", json!({"account": account}));
    assert_eq!(keyring.get(&account), Ok(None));
    assert_eq!(SecretService::at("unix:path=/nonexistent").get(&account), Err(KeyringError::Missing));
}
