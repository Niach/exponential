//! Writing a mail and handing it to the account's server. What matters is
//! how a failure is told: before the last byte is accepted nobody has the
//! mail; after that only the server knows, and it is never sent twice on a
//! guess.

use std::error::Error as _;
use std::io;
use std::time::{Duration, SystemTime};

use lettre::message::{header, Mailbox, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, DEFAULT_MECHANISMS};
use lettre::transport::smtp::client::{Certificate, SmtpConnection, TlsParameters};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::ClientId;
use lettre::transport::smtp::Error;
use lettre::{Address, Message};
use serde::{Deserialize, Serialize};

use super::read::{visible, Person};
use super::servers::{self, Servers};
use super::tls::{self, Trust};
use crate::{files, Trouble};

/// How long the server may think about a mail it has whole.
const ACCEPT: Duration = Duration::from_secs(120);

/// A mail as the person wrote it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    /// The mail it answers, and those before that one (their ids).
    #[serde(default)]
    pub in_reply_to: String,
    #[serde(default)]
    pub references: Vec<String>,
}

/// An address typed by the person: lettre's own rules on top of ours, ASCII
/// only (few servers take another).
fn recipient(typed: &str) -> Option<Address> {
    let (address, _) = servers::address(typed)?;
    address.is_ascii().then(|| address.parse().ok()).flatten()
}

/// The first address that isn't one.
pub fn wrong_address(draft: &Draft) -> Option<&str> {
    draft.to.iter().chain(&draft.cc).find(|a| recipient(a).is_none()).map(String::as_str)
}

fn envelope(draft: &Draft) -> Vec<Address> {
    let mut all: Vec<Address> = Vec::new();
    for address in draft.to.iter().chain(&draft.cc).filter_map(|a| recipient(a)) {
        if !all.contains(&address) {
            all.push(address);
        }
    }
    all
}

/// The mail's bytes. Its id is random before the account's own domain: no
/// name of this computer is in it.
pub fn compose(from: &Person, draft: &Draft, now: SystemTime) -> Option<Vec<u8>> {
    let sender = recipient(&from.address)?;
    let domain = sender.domain().to_string();
    let name = visible(&from.name).replace(['\n', '\t'], " ").trim().to_string();
    let mut mail = Message::builder()
        .from(Mailbox::new((!name.is_empty()).then_some(name), sender))
        .date(now)
        .message_id(Some(format!("<{}@{domain}>", files::random_id().ok()?)))
        .subject(visible(&draft.subject).replace(['\n', '\t'], " "));
    for address in &draft.to {
        mail = mail.to(Mailbox::new(None, recipient(address)?));
    }
    for address in &draft.cc {
        mail = mail.cc(Mailbox::new(None, recipient(address)?));
    }
    if !draft.in_reply_to.is_empty() {
        mail = mail.in_reply_to(format!("<{}>", draft.in_reply_to));
        let all: Vec<String> = draft.references.iter().chain([&draft.in_reply_to]).map(|id| format!("<{id}>")).collect();
        mail = mail.references(all.join(" "));
    }
    let body = SinglePart::builder().header(header::ContentType::TEXT_PLAIN).body(draft.text.clone());
    Some(mail.singlepart(body).ok()?.formatted())
}

/// What a server had against a mail.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    Recipient,
    TooLarge,
    /// The account has sent its share for now.
    Limit,
    /// Not now, says the server.
    Later,
    /// None of these.
    Mail,
}

/// Read from the answer's code, and its text for the one limit that has
/// none of its own. The text goes no further: it quotes addresses.
fn why(e: &Error, recipient: bool) -> Option<Why> {
    let limit = || e.to_string().contains("5.4.5") || e.source().is_some_and(|s| s.to_string().contains("5.4.5"));
    match e.status()?.to_string().as_str() {
        _ if e.is_permanent() && limit() => Some(Why::Limit),
        _ if e.is_transient() => Some(Why::Later),
        _ if recipient => Some(Why::Recipient),
        "552" => Some(Why::TooLarge),
        _ => Some(Why::Mail),
    }
}

/// Why a mail did not go.
#[derive(Clone, Debug, PartialEq)]
pub enum Unsent {
    /// Nobody has it: it may be tried again.
    Not(Trouble),
    /// The server refused it, over this recipient when there is one.
    Refused(Why, Option<String>),
    /// It was on its way when the answer stopped: the server may have it.
    Unsure,
}

fn trouble(e: &Error) -> Trouble {
    if e.is_transient() {
        return Trouble::Offline;
    }
    let mut source = e.source();
    while let Some(inner) = source {
        if let Some(io) = inner.downcast_ref::<io::Error>() {
            return tls::trouble_of(io);
        }
        if let Some(rustls::Error::InvalidCertificate(_)) = inner.downcast_ref::<rustls::Error>() {
            return Trouble::Certificate;
        }
        source = inner.source();
    }
    Trouble::Server
}

fn connect(trust: &Trust, servers: &Servers, password: &str) -> Result<SmtpConnection, Trouble> {
    let mut parameters = TlsParameters::builder(servers.smtp.clone());
    if let Some(extra) = &trust.extra {
        parameters = parameters.add_root_certificate(Certificate::from_der(extra.to_vec()).map_err(|_| Trouble::Server)?);
    }
    let parameters = parameters.build_rustls().map_err(|_| Trouble::Server)?;
    // A server learns no name of this computer.
    let hello = ClientId::Domain("localhost".into());
    let starttls = servers.smtp_starttls();
    let at = (servers.smtp.as_str(), servers.smtp_port);
    let mut smtp = SmtpConnection::connect(at, Some(tls::SILENCE), &hello, (!starttls).then_some(&parameters), None).map_err(|e| trouble(&e))?;
    if starttls {
        smtp.starttls(&parameters, &hello).map_err(|e| trouble(&e))?;
    }
    // Never a password in the clear, whatever the server offers.
    if !smtp.is_encrypted() {
        smtp.abort();
        return Err(Trouble::Server);
    }
    match smtp.auth(DEFAULT_MECHANISMS, &Credentials::new(servers.user.clone(), password.into())) {
        Ok(_) => Ok(smtp),
        Err(e) => {
            smtp.abort();
            Err(if e.is_permanent() { Trouble::Refused } else { trouble(&e) })
        }
    }
}

/// Signs in and leaves.
pub fn check(trust: &Trust, servers: &Servers, password: &str) -> Result<(), Trouble> {
    let mut smtp = connect(trust, servers, password)?;
    let _ = smtp.quit();
    Ok(())
}

/// Sends `mail` to everyone the draft names, or to nobody.
pub fn send(trust: &Trust, servers: &Servers, password: &str, from: &str, draft: &Draft, mail: &[u8]) -> Result<(), Unsent> {
    let sender = recipient(from).ok_or(Unsent::Refused(Why::Mail, None))?;
    let mut smtp = connect(trust, servers, password).map_err(Unsent::Not)?;
    let before = |e: Error, who: Option<&Address>| why(&e, who.is_some()).map_or_else(|| Unsent::Not(trouble(&e)), |w| Unsent::Refused(w, who.map(Address::to_string)));
    let handed = (|| {
        smtp.command(Mail::new(Some(sender), Vec::new())).map_err(|e| before(e, None))?;
        for address in envelope(draft) {
            smtp.command(Rcpt::new(address.clone(), Vec::new())).map_err(|e| before(e, Some(&address)))?;
        }
        let go = smtp.command(Data).map_err(|e| before(e, None))?;
        if !go.has_code(354) {
            return Err(Unsent::Not(Trouble::Server));
        }
        let _ = smtp.set_timeout(Some(ACCEPT));
        match smtp.message(mail) {
            Ok(done) if done.has_code(250) => Ok(()),
            // An answer, and it says no: the server did not take it.
            Err(e) => Err(why(&e, false).map_or(Unsent::Unsure, |w| Unsent::Refused(w, None))),
            Ok(_) => Err(Unsent::Unsure),
        }
    })();
    match &handed {
        Ok(()) => {
            let _ = smtp.quit();
        }
        Err(_) => smtp.abort(),
    }
    handed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_is_written_for_its_reader_alone() {
        let from = Person { name: "Anna\r\nBcc: x@example.org".into(), address: "anna@example.org".into() };
        let draft = Draft { to: vec!["b@example.org".into()], cc: vec!["c@example.org".into(), "b@example.org".into()], subject: "Grüße\r\nBcc: y@example.org".into(), text: "Hallo Jörg,\n.\nbis dann".into(), in_reply_to: "1@x".into(), references: vec!["0@x".into()] };
        let mail = String::from_utf8(compose(&from, &draft, SystemTime::UNIX_EPOCH).unwrap()).unwrap();
        assert!(mail.is_ascii() && !mail.contains("\nBcc:") && !mail.contains("\r\nBcc"), "{mail}");
        assert!(mail.contains("References: <0@x> <1@x>\r\n") && mail.contains("In-Reply-To: <1@x>\r\n"), "{mail}");
        assert!(mail.lines().any(|l| l.starts_with("Message-ID: <") && l.ends_with("@example.org>")), "{mail}");
        assert_eq!(envelope(&draft).len(), 2);
        let back = super::super::read::headers(mail.as_bytes());
        assert_eq!((back.subject.as_str(), back.from.address.as_str()), ("Grüße Bcc: y@example.org", "anna@example.org"));
    }

    #[test]
    fn a_wrong_address_is_named() {
        let of = |to: &str| wrong_address(&Draft { to: vec!["a@example.org".into(), to.into()], ..Draft::default() }).map(str::to_string);
        assert_eq!(of("b@example.org"), None);
        for bad in ["b", "b@x", "ä@example.org", "b@example.org\r\nRCPT TO:<c@example.org>", "a@b@example.org"] {
            assert_eq!(of(bad).as_deref(), Some(bad));
        }
    }
}
