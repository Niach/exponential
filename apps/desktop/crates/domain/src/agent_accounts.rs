//! #AOS-1 (with #ARC-44): THE agent-account rows of a person's computers and
//! their rules, one copy for every surface that lists them: arcOS's Agent
//! list and tray, the daemon's local backend (rows built from the machine's
//! account store, `eagent::accounts`), and the phones (#ARC-44 adds the rows
//! from Exponential's `devices` shape and exposes these over UniFFI).
//!
//! The vocabulary is the server's (`device-json.ts` `health`) and the shared
//! fixture's (`packages/domain-contract/fixtures/devices-list.json`: the
//! login statuses "Needs re-login", "Signed out", "Limit reached" and their
//! order, `deviceListRow`), so a row from the local store and a row from the
//! `devices` shape come out the same. The tests replay that fixture's login
//! items.
//!
//! Duplicate rules (#ARC-79 part 1): a computer is the same if its local
//! device key is the same ([`same_computer`]); an agent account is the same
//! if the agent and the email are ([`same_account`]).

/// The usage percent at and above which a window reads as warning; at and
/// above [`DANGER_PERCENT`] as danger. The thresholds every renderer uses:
/// `crates/ui/src/usage_bar.rs` `severity`, Swift/Kotlin
/// `AgentUsagePresentation.severity`, the web `UsageWindows` (`accountRow`
/// in devices-list.json: ">= 75 warning, >= 95 danger").
pub const WARNING_PERCENT: u8 = 75;
pub const DANGER_PERCENT: u8 = 95;
/// A window at this percent is spent: the account's limit is reached
/// (`loginLimitHit`, web `device-logins.tsx`: the peak window ≥ 100 %).
pub const LIMIT_PERCENT: u8 = 100;
/// Usage older than this is not current enough to call a limit
/// (`AgentUsagePresentation.freshWindow`, web `usageAge`): 15 minutes.
pub const FRESH_MS: i64 = 15 * 60 * 1000;

/// What a computer is. Computers only today; ARCs and Dots join the same
/// list later (#ARC-79 step 6, then as ecore's `Backend`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComputerKind {
    Computer,
}

/// A login's health, the server's vocabulary (`device-json.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Health {
    Ok,
    NeedsRelogin,
    SignedOut,
    #[default]
    Unknown,
}

impl Health {
    /// The wire spelling (`ok`, `needs_relogin`, `signed_out`, `unknown`);
    /// anything else is `Unknown`.
    pub fn parse(raw: &str) -> Health {
        match raw.trim() {
            "ok" => Health::Ok,
            "needs_relogin" => Health::NeedsRelogin,
            "signed_out" => Health::SignedOut,
            _ => Health::Unknown,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Health::Ok => "ok",
            Health::NeedsRelogin => "needs_relogin",
            Health::SignedOut => "signed_out",
            Health::Unknown => "unknown",
        }
    }

    /// A login no run can use until someone signs in again.
    pub fn dead(self) -> bool {
        matches!(self, Health::NeedsRelogin | Health::SignedOut)
    }
}

/// One usage window: percent used and when it resets (unix ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub percent: u8,
    pub resets_at_ms: Option<i64>,
}

/// What the account's usage said when it was last read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// When it was read (unix ms).
    pub fetched_at_ms: i64,
    /// The reader failed to refresh it (its numbers are old).
    pub stale: bool,
    /// The five-hour window (`session` on the wire).
    pub five_hour: Option<Window>,
    /// The weekly window (`weekly`).
    pub weekly: Option<Window>,
    /// The highest percent of EVERY window it reported (per-model ones
    /// included): what the limit is judged on.
    pub peak_percent: u8,
}

impl Usage {
    /// Current enough to judge at `now_ms` (read in the last
    /// [`FRESH_MS`], not flagged stale).
    pub fn fresh(&self, now_ms: i64) -> bool {
        !self.stale && now_ms.saturating_sub(self.fetched_at_ms) <= FRESH_MS
    }

    /// The highest percent it knows: [`Self::peak_percent`] or either
    /// named window's, whichever a reader filled.
    pub fn highest(&self) -> u8 {
        [self.five_hour, self.weekly].iter().flatten().map(|window| window.percent).fold(self.peak_percent, u8::max)
    }
}

/// One agent account on one computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRow {
    /// `claude`, `codex`.
    pub agent: String,
    /// Its profile on that computer.
    pub profile_id: String,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub health: Health,
    /// `None` = no usage collected for it: no bar, never 0 %.
    pub usage: Option<Usage>,
    /// The CLI's own login on that computer, used in place (#AOS-1).
    pub linked: bool,
}

impl AccountRow {
    /// No usage collected: draw no bar.
    pub fn unmonitored(&self) -> bool {
        self.usage.is_none()
    }

    /// The name it wears (`loginLabel` / `accountName` ×4): the email, else
    /// the plan; `None` = neither, and each frontend says so in its words.
    pub fn label(&self) -> Option<String> {
        let filled = |value: &Option<String>| value.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
        filled(&self.email).or_else(|| filled(&self.plan))
    }

    /// A fresh window at or past [`LIMIT_PERCENT`] (`limitHit`).
    pub fn limit_hit(&self, now_ms: i64) -> bool {
        self.usage.as_ref().is_some_and(|usage| usage.fresh(now_ms) && usage.highest() >= LIMIT_PERCENT)
    }

    /// What is wrong with it, if anything ([`status`]).
    pub fn status(&self, now_ms: i64) -> Option<LoginStatus> {
        status(self.health, self.limit_hit(now_ms))
    }
}

/// One of the person's computers with its accounts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComputerRow {
    pub kind: ComputerKind,
    /// Its local device key (the public half, as the registries know it).
    pub key: String,
    /// Its id in Exponential, what commands to it name; `None` = this row
    /// doesn't come from there.
    pub device_id: Option<String>,
    pub label: String,
    pub online: bool,
    /// When Exponential last heard from it (unix ms).
    pub last_seen_ms: Option<i64>,
    pub accounts: Vec<AccountRow>,
}

/// Two computers are the same if their device keys are.
pub fn same_computer(a: &ComputerRow, b: &ComputerRow) -> bool {
    !a.key.trim().is_empty() && a.key.trim() == b.key.trim()
}

/// Two accounts are the same if the agent and the email are (the email
/// trimmed, case-insensitive). An account with no email matches nothing.
pub fn same_account(a: &AccountRow, b: &AccountRow) -> bool {
    a.agent == b.agent && same_email(a.email.as_deref(), b.email.as_deref())
}

/// Two addresses name the same login: trimmed, case-insensitive, non-empty.
pub fn same_email(a: Option<&str>, b: Option<&str>) -> bool {
    match (a.map(str::trim), b.map(str::trim)) {
        (Some(a), Some(b)) => !a.is_empty() && a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

/// How loud a usage percent reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Normal,
    Warning,
    Danger,
}

pub fn severity(percent: u8) -> Severity {
    if percent >= DANGER_PERCENT {
        Severity::Danger
    } else if percent >= WARNING_PERCENT {
        Severity::Warning
    } else {
        Severity::Normal
    }
}

/// What a login needs (devices-list.json `copy.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginStatus {
    NeedsRelogin,
    SignedOut,
    /// Its limit is reached; nothing to sign in to.
    Limit,
}

impl LoginStatus {
    /// The wire key (`needs_relogin`, `signed_out`, `limit`).
    pub fn key(self) -> &'static str {
        match self {
            LoginStatus::NeedsRelogin => "needs_relogin",
            LoginStatus::SignedOut => "signed_out",
            LoginStatus::Limit => "limit",
        }
    }

    /// `copy.status` (devices-list.json).
    pub fn text(self) -> &'static str {
        match self {
            LoginStatus::NeedsRelogin => "Needs re-login",
            LoginStatus::SignedOut => "Signed out",
            LoginStatus::Limit => "Limit reached",
        }
    }

    /// Whether signing in fixes it.
    pub fn signs_in(self) -> bool {
        !matches!(self, LoginStatus::Limit)
    }

    /// The order a computer lists them in: dead credentials, then signed
    /// out, then limits.
    fn rank(self) -> u8 {
        match self {
            LoginStatus::NeedsRelogin => 0,
            LoginStatus::SignedOut => 1,
            LoginStatus::Limit => 2,
        }
    }
}

/// A dead login is that; a limit counts only on a login that still works.
pub fn status(health: Health, limit_hit: bool) -> Option<LoginStatus> {
    match health {
        Health::NeedsRelogin => Some(LoginStatus::NeedsRelogin),
        Health::SignedOut => Some(LoginStatus::SignedOut),
        _ if limit_hit => Some(LoginStatus::Limit),
        _ => None,
    }
}

/// The accounts of a computer that need something, in the order a computer
/// lists them (`deviceListRow`'s login items): needs re-login, then signed
/// out, then limit reached, each in the accounts' own order.
pub fn attention(accounts: &[AccountRow], now_ms: i64) -> Vec<(&AccountRow, LoginStatus)> {
    let mut items: Vec<(&AccountRow, LoginStatus)> =
        accounts.iter().filter_map(|account| Some((account, account.status(now_ms)?))).collect();
    items.sort_by_key(|(_, status)| status.rank());
    items
}

/// devices-list.json `copy.needsRelogin` / `signedOut` / `limitReached`:
/// `{label} · {status}`, `label` = [`AccountRow::label`] or the frontend's
/// own word for a login with neither.
pub fn attention_text(label: &str, status: LoginStatus) -> String {
    format!("{label} \u{b7} {}", status.text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/devices-list.json")).unwrap()
    }

    fn row(login: &Value) -> AccountRow {
        let text = |key: &str| login[key].as_str().map(str::to_string);
        // The fixture's `label` is the email (or the plan); `limitHit` is
        // the reader's verdict, rebuilt here as a fresh spent window.
        let usage = login["limitHit"].as_bool().filter(|hit| *hit).map(|_| Usage {
            fetched_at_ms: 0,
            stale: false,
            five_hour: None,
            weekly: Some(Window { percent: 100, resets_at_ms: None }),
            peak_percent: 100,
        });
        AccountRow {
            agent: text("agent").unwrap(),
            profile_id: text("profileId").unwrap(),
            email: text("label"),
            plan: None,
            health: Health::parse(login["health"].as_str().unwrap()),
            usage,
            linked: false,
        }
    }

    /// devices-list.json `cases`: the login items of every case, in order,
    /// with their text and status.
    #[test]
    fn the_login_items_replay_the_devices_list_fixture() {
        let fixture = fixture();
        for case in fixture["cases"].as_array().unwrap() {
            let accounts: Vec<AccountRow> = case["input"]["logins"].as_array().unwrap().iter().map(row).collect();
            let got: Vec<(String, String, String)> = attention(&accounts, 0)
                .into_iter()
                .map(|(account, status)| (account.profile_id.clone(), attention_text(&account.label().unwrap(), status), status.key().to_string()))
                .collect();
            let want: Vec<(String, String, String)> = case["expect"]["attention"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["kind"] == "login")
                .map(|item| {
                    let text = |key: &str| item[key].as_str().unwrap().to_string();
                    (text("profileId"), text("text"), text("status"))
                })
                .collect();
            assert_eq!(got, want, "{}", case["name"]);
        }
    }

    #[test]
    fn the_status_words_are_the_fixtures() {
        let copy = &fixture()["copy"];
        for (status, template) in [(LoginStatus::NeedsRelogin, "needsRelogin"), (LoginStatus::SignedOut, "signedOut"), (LoginStatus::Limit, "limitReached")] {
            assert_eq!(copy["status"][status.key()], status.text());
            assert_eq!(copy[template].as_str().unwrap().replace("{label}", "x"), attention_text("x", status));
        }
    }

    #[test]
    fn a_limit_needs_fresh_numbers() {
        let mut account = AccountRow {
            agent: "claude".into(),
            profile_id: "a".into(),
            email: Some("me@x.at".into()),
            plan: None,
            health: Health::Ok,
            usage: Some(Usage { fetched_at_ms: 1_000, stale: false, five_hour: None, weekly: None, peak_percent: 100 }),
            linked: true,
        };
        assert_eq!(account.status(1_000 + FRESH_MS), Some(LoginStatus::Limit));
        assert_eq!(account.status(1_001 + FRESH_MS), None, "old numbers call no limit");
        // A full window counts whichever field a reader filled.
        let usage = account.usage.as_mut().unwrap();
        usage.peak_percent = 0;
        assert_eq!(account.status(1_000), None);
        account.usage.as_mut().unwrap().weekly = Some(Window { percent: 100, resets_at_ms: None });
        assert_eq!(account.status(1_000), Some(LoginStatus::Limit), "weekly at 100");
        account.usage.as_mut().unwrap().weekly = None;
        account.usage.as_mut().unwrap().five_hour = Some(Window { percent: 100, resets_at_ms: None });
        assert_eq!(account.status(1_000), Some(LoginStatus::Limit), "five hours at 100");
        account.usage.as_mut().unwrap().stale = true;
        assert_eq!(account.status(1_000), None);
        account.usage = None;
        assert!(account.unmonitored());
        account.health = Health::SignedOut;
        assert_eq!(account.status(0), Some(LoginStatus::SignedOut));
    }

    #[test]
    fn the_duplicate_rules() {
        let account = |agent: &str, email: Option<&str>| AccountRow {
            agent: agent.into(),
            profile_id: "x".into(),
            email: email.map(str::to_string),
            plan: None,
            health: Health::Unknown,
            usage: None,
            linked: false,
        };
        assert!(same_account(&account("claude", Some("Me@X.at ")), &account("claude", Some("me@x.at"))));
        assert!(!same_account(&account("claude", Some("me@x.at")), &account("codex", Some("me@x.at"))));
        assert!(!same_email(Some(""), Some("")) && !same_email(None, None));
        assert!(!same_account(&account("codex", None), &account("codex", None)), "no email matches nothing");
        let computer = |key: &str| ComputerRow { kind: ComputerKind::Computer, key: key.into(), device_id: None, label: String::new(), online: true, last_seen_ms: None, accounts: vec![] };
        assert!(same_computer(&computer("k1"), &computer("k1")));
        assert!(!same_computer(&computer(""), &computer("")));
        assert!(!same_computer(&computer("k1"), &computer("k2")));
    }

    #[test]
    fn severity_thresholds() {
        assert_eq!(severity(74), Severity::Normal);
        assert_eq!(severity(75), Severity::Warning);
        assert_eq!(severity(95), Severity::Danger);
    }
}
