//! #EXP-2651: the KVM tests read a console line only once it is whole. The
//! guest prints `EXP-TEST mmds {…}` in one write, but the serial console
//! reaches the log file in pieces; reading mid-line parsed a cut document
//! ("EOF while parsing a string", column 100). Runs without KVM.

#[path = "kvm/console.rs"]
mod console;

use console::complete_line;

#[test]
fn a_console_line_counts_only_once_its_newline_is_written() {
    let doc = r#"{"cloud_device_id": "kvm1", "install_token": "expi_kvmtest", "nameserver": "10.199.0.1", "tier": "s", "v": 1}"#;
    let whole = format!("boot\nEXP-TEST overlay new label exp-overlay\nEXP-TEST mmds {doc}\nEXP-TEST ready\n");
    let cut = &whole[..whole.find("EXP-TEST mmds").unwrap() + 100];
    // The serial console has written only part of the line: not yet.
    assert_eq!(complete_line(cut, 0, "EXP-TEST mmds"), None);
    // Once the newline is in, the whole line (and the byte past it).
    let (line, at) = complete_line(&whole, 0, "EXP-TEST mmds").expect("the whole line");
    assert_eq!(line, format!("EXP-TEST mmds {doc}"));
    assert_eq!(&whole[at..], "\nEXP-TEST ready\n");
    // `from` skips what an earlier wait already took.
    assert_eq!(complete_line(&whole, at, "EXP-TEST mmds"), None);
    assert_eq!(complete_line(&whole, at, "EXP-TEST ready").map(|(line, _)| line), Some("EXP-TEST ready".to_string()));
}
