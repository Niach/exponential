//! Which servers a mail address has: a built-in list, else `imap.` and
//! `smtp.` before its domain, else what the person types. Nobody is asked:
//! a lookup service would learn whose mail is read here.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Servers {
    /// Always encrypted from the first byte (port 993).
    pub imap: String,
    pub imap_port: u16,
    pub smtp: String,
    pub smtp_port: u16,
    /// What the account signs in as.
    pub user: String,
    /// What it signs in as for incoming mail, where that is another name.
    /// Refused for a new account, `user` is tried in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imap_user: Option<String>,
    /// The server puts sent mail into its Sent folder by itself.
    #[serde(default)]
    pub keeps_sent: bool,
}

impl Servers {
    pub fn imap_user(&self) -> &str {
        self.imap_user.as_deref().unwrap_or(&self.user)
    }

    /// Port 587 starts in the clear and must turn encryption on before
    /// anything else; every other port is encrypted from the first byte.
    pub fn smtp_starttls(&self) -> bool {
        self.smtp_port == 587
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Found {
    /// The person's own password does, as far as we know.
    Password { servers: Servers },
    /// The provider takes only a password made for this (`link`: where).
    #[serde(rename_all = "camelCase")]
    AppPassword { provider: &'static str, link: &'static str, servers: Servers },
    /// The provider takes no password at all.
    Unsupported { provider: &'static str },
    /// A guess from the domain.
    Guess { servers: Servers },
}

struct Provider {
    name: &'static str,
    domains: &'static [&'static str],
    imap: &'static str,
    smtp: (&'static str, u16),
    app_password: Option<&'static str>,
    keeps_sent: bool,
}

const PROVIDERS: &[Provider] = &[
    Provider { name: "Gmail", domains: &["gmail.com", "googlemail.com"], imap: "imap.gmail.com", smtp: ("smtp.gmail.com", 465), app_password: Some("https://myaccount.google.com/apppasswords"), keeps_sent: true },
    Provider { name: "iCloud", domains: &["icloud.com", "me.com", "mac.com"], imap: "imap.mail.me.com", smtp: ("smtp.mail.me.com", 587), app_password: Some("https://account.apple.com/account/manage"), keeps_sent: false },
    Provider { name: "Yahoo", domains: &["yahoo.com", "yahoo.de", "yahoo.co.uk", "yahoo.fr", "ymail.com"], imap: "imap.mail.yahoo.com", smtp: ("smtp.mail.yahoo.com", 465), app_password: Some("https://login.yahoo.com/account/security"), keeps_sent: false },
    Provider { name: "Fastmail", domains: &["fastmail.com", "fastmail.fm"], imap: "imap.fastmail.com", smtp: ("smtp.fastmail.com", 465), app_password: Some("https://app.fastmail.com/settings/security"), keeps_sent: false },
    Provider { name: "GMX", domains: &["gmx.de", "gmx.net", "gmx.at", "gmx.ch"], imap: "imap.gmx.net", smtp: ("mail.gmx.net", 587), app_password: None, keeps_sent: false },
    Provider { name: "GMX", domains: &["gmx.com"], imap: "imap.gmx.com", smtp: ("mail.gmx.com", 587), app_password: None, keeps_sent: false },
    Provider { name: "WEB.DE", domains: &["web.de"], imap: "imap.web.de", smtp: ("smtp.web.de", 587), app_password: None, keeps_sent: false },
    Provider { name: "T-Online", domains: &["t-online.de", "magenta.de"], imap: "secureimap.t-online.de", smtp: ("securesmtp.t-online.de", 465), app_password: None, keeps_sent: false },
    Provider { name: "Posteo", domains: &["posteo.de", "posteo.net", "posteo.at", "posteo.ch"], imap: "posteo.de", smtp: ("posteo.de", 465), app_password: None, keeps_sent: false },
    Provider { name: "mailbox.org", domains: &["mailbox.org"], imap: "imap.mailbox.org", smtp: ("smtp.mailbox.org", 465), app_password: None, keeps_sent: false },
];

/// Microsoft takes no password for IMAP or SMTP since 2024 (its own page
/// "POP, IMAP, and SMTP settings for Outlook.com": "OAuth2/Modern Auth");
/// Proton encrypts mail its own way.
const UNSUPPORTED: &[(&str, &[&str])] = &[
    ("Outlook", &["outlook.com", "outlook.de", "outlook.at", "outlook.fr", "hotmail.com", "hotmail.de", "hotmail.co.uk", "hotmail.fr", "live.com", "live.de", "live.co.uk", "msn.com"]),
    ("Proton Mail", &["proton.me", "protonmail.com", "protonmail.ch", "pm.me"]),
];

/// A host name as a server has it: letters, digits, dots and dashes.
pub fn host_ok(host: &str) -> bool {
    host.len() <= 253 && host.split('.').all(|part| !part.is_empty() && part.len() <= 63 && !part.starts_with('-') && !part.ends_with('-') && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// The address trimmed and its domain in lower case; `None` = not one.
pub fn address(typed: &str) -> Option<(String, String)> {
    let (user, domain) = typed.trim().rsplit_once('@')?;
    let domain = domain.to_ascii_lowercase();
    let user_ok = !user.is_empty() && user.len() <= 64 && user.chars().all(|c| !c.is_whitespace() && !c.is_control() && !matches!(c, '<' | '>' | '"' | ',' | ';' | '@'));
    (user_ok && host_ok(&domain) && domain.contains('.')).then(|| (format!("{user}@{domain}"), domain))
}

pub fn find(typed: &str) -> Option<Found> {
    let (address, domain) = address(typed)?;
    if let Some((provider, _)) = UNSUPPORTED.iter().find(|(_, domains)| domains.contains(&domain.as_str())) {
        return Some(Found::Unsupported { provider });
    }
    let Some(p) = PROVIDERS.iter().find(|p| p.domains.contains(&domain.as_str())) else {
        let servers = Servers { imap: format!("imap.{domain}"), imap_port: 993, smtp: format!("smtp.{domain}"), smtp_port: 465, user: address, imap_user: None, keeps_sent: false };
        return Some(Found::Guess { servers });
    };
    // Apple: "usually" the name before the @ for incoming mail, the whole
    // address for outgoing (support.apple.com/102525).
    let imap_user = (p.name == "iCloud").then(|| address.rsplit_once('@').map(|(name, _)| name.to_string())).flatten();
    let servers = Servers { imap: p.imap.into(), imap_port: 993, smtp: p.smtp.0.into(), smtp_port: p.smtp.1, user: address, imap_user, keeps_sent: p.keeps_sent };
    Some(match p.app_password {
        Some(link) => Found::AppPassword { provider: p.name, link, servers },
        None => Found::Password { servers },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_its_providers_servers_or_a_guess() {
        assert!(matches!(find(" Anna@GMAIL.com "), Some(Found::AppPassword { provider: "Gmail", servers, .. }) if servers.imap == "imap.gmail.com" && servers.user == "Anna@gmail.com" && servers.keeps_sent));
        assert!(matches!(find("anna@icloud.com"), Some(Found::AppPassword { servers, .. }) if servers.imap_user() == "anna" && servers.user == "anna@icloud.com"));
        assert!(matches!(find("anna@gmx.de"), Some(Found::Password { servers }) if servers.smtp_starttls()));
        assert_eq!(find("anna@hotmail.com"), Some(Found::Unsupported { provider: "Outlook" }));
        let Some(Found::Guess { servers }) = find("anna@example.org") else { panic!("a guess") };
        assert_eq!((servers.imap.as_str(), servers.imap_port, servers.smtp.as_str(), servers.smtp_port), ("imap.example.org", 993, "smtp.example.org", 465));
        for bad in ["anna", "@example.org", "anna@", "anna@localhost", "a b@example.org", "anna@exa mple.org", "anna@example..org", "anna@example.org/x", "a\r\nb@example.org", "<a@example.org"] {
            assert_eq!(find(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_list_is_well_formed() {
        for p in PROVIDERS {
            assert!(host_ok(p.imap) && host_ok(p.smtp.0) && matches!(p.smtp.1, 465 | 587), "{}", p.name);
            assert!(p.app_password.is_none_or(|l| l.starts_with("https://")));
        }
    }
}
