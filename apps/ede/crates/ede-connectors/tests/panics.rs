//! What a panic on a mail thread says stays out of every log and report.

use std::sync::{Arc, Mutex};

use ede_connectors::{keyring::MemoryKeyring, mail::Mail};

#[test]
fn a_panic_quotes_no_mail() {
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let report = heard.clone();
    std::panic::set_hook(Box::new(move |info| report.lock().unwrap().push(info.to_string())));
    let dir = tempfile::tempdir().unwrap();
    Mail::new(dir.path().into(), Arc::new(MemoryKeyring::default()), Default::default()).start(Box::new(|| {}));
    for name in ["mail", "mail-setup", "another"] {
        let _ = std::thread::Builder::new().name(name.into()).spawn(|| panic!("Dear Lea")).unwrap().join();
    }
    let heard = heard.lock().unwrap();
    assert!(heard.len() == 1 && heard[0].contains("Dear Lea"), "only the other thread's: {heard:?}");
}
