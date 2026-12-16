//! EXP-1005 / EXP-1067 — the START PICK of the account rotation, pure:
//! which login a fresh launch runs on, off the usage the cache last read
//! ([`super::AccountStore::usage`]). #EXP-2806: out of
//! `coding::account_rotation` (which re-exports every item and keeps the
//! wall beat), so every host picks exactly as Exponential's sessions do.
//!
//! EXP-1107: a launch that NAMES its account keeps it unless that login is
//! WALLED; only an unpinned launch goes to the most headroom. EXP-1669: a
//! walled (or broken) launch login moves whatever the pin or the rotation
//! toggle say, to a login not provably broken when no healthy one has room.
//! Claude only: codex keeps one login per session ([`rotates`]).

use std::collections::BTreeMap;

use crate::agent::CodingAgent;

/// EXP-849 — one login's HEALTH, the four-value vocabulary every client
/// badges (`health` on both the account and each `profiles[]` row; the server
/// clamp keeps nothing else).
///
/// It is NOT the same question as `signed_in`: `auth status` is identity only
/// (the CLI reports an email for a login whose refresh token the provider has
/// since revoked), so health is derived from the USAGE PROBE — the one call
/// that actually spends the credential:
///
/// * [`Health::Ok`] — the last probe answered.
/// * [`Health::NeedsRelogin`] — the last probe came back 401/403: the CLI
///   still names an account, but it can no longer act as it. The fix is a
///   login, not a wait.
/// * [`Health::SignedOut`] — the CLI names nobody.
/// * [`Health::Unknown`] — signed in, never probed (or only ever failed for
///   transport reasons), and what an unreadable token degrades to. A row with
///   no `health` at all derives one from `signedIn` instead
///   ([`Health::from_signed_in`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Ok,
    NeedsRelogin,
    SignedOut,
    Unknown,
}

impl Health {
    /// The wire token — snake_case, byte-identical on all four clients.
    pub fn as_str(self) -> &'static str {
        match self {
            Health::Ok => "ok",
            Health::NeedsRelogin => "needs_relogin",
            Health::SignedOut => "signed_out",
            Health::Unknown => "unknown",
        }
    }

    /// A wire token back into the enum; anything else (a newer build's value,
    /// junk) is [`Health::Unknown`].
    pub fn parse(raw: &str) -> Health {
        match raw.trim() {
            "ok" => Health::Ok,
            "needs_relogin" => Health::NeedsRelogin,
            "signed_out" => Health::SignedOut,
            _ => Health::Unknown,
        }
    }

    /// The fallback every reader takes when `health` is absent (an older
    /// device, a row written before EXP-849): the only thing such a payload
    /// says is whether the CLI was signed in, and a signed-in CLI reads as
    /// healthy — ×4 (`AgentHealthRules.derived`, web `agentHealth`). Claiming
    /// `Unknown` here would badge every pre-EXP-849 machine as unverified.
    pub fn from_signed_in(signed_in: bool) -> Health {
        if signed_in {
            Health::Ok
        } else {
            Health::SignedOut
        }
    }

    /// Worst-first rank — a device row badges the WORST health among its
    /// accounts, and "needs re-login" must outrank "signed out" (one is a
    /// broken machine, the other a machine nobody set up).
    pub fn severity(self) -> u8 {
        match self {
            Health::NeedsRelogin => 3,
            Health::SignedOut => 2,
            Health::Unknown => 1,
            Health::Ok => 0,
        }
    }

    /// The worse of two healths.
    pub fn worse(self, other: Health) -> Health {
        if other.severity() > self.severity() {
            other
        } else {
            self
        }
    }

    /// The badge an account row or chip carries, or `None` when there is
    /// nothing to say: `ok` needs no badge, and `unknown` ("signed in, never
    /// probed") is not a problem. The two negatives are DISTINCT on purpose
    /// and byte-identical ×4 (`AgentHealthRules.badgeLabel`, web
    /// `healthBadgeLabel`, iOS `badgeLabel`): "Signed out" is a login nobody
    /// made, "Needs re-login" one that expired under you.
    pub fn badge_label(self) -> Option<&'static str> {
        match self {
            Health::NeedsRelogin => Some("Needs re-login"),
            Health::SignedOut => Some("Signed out"),
            Health::Ok | Health::Unknown => None,
        }
    }
}

/// EXP-1013 — what a login with no known address and no plan is called.
/// Byte-identical on all four clients.
pub const NO_EMAIL_LABEL: &str = "No email";

/// EXP-1013 — the ONE name a login wears on every surface (pickers, rows,
/// sheets; `accountName` ×4): its EMAIL, signed in or not. An agent that
/// reports no address (codex's API-key login) is named by its plan; a login
/// nobody has ever signed in to is [`NO_EMAIL_LABEL`]. Never the profile's
/// internal id: nobody knows whose that is.
pub fn account_name(email: Option<&str>, plan: Option<&str>) -> String {
    let filled = |value: Option<&str>| {
        value.map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
    };
    filled(email)
        .or_else(|| filled(plan))
        .unwrap_or_else(|| NO_EMAIL_LABEL.to_string())
}

/// One usage window: `percent` used (0–100) and when it resets (unix ms).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub percent: u8,
    pub resets_at: Option<i64>,
}

impl Window {
    /// The percent that still COUNTS at `now_ms`: a window whose reset has
    /// passed since it was read is open again, whatever number it quoted.
    pub fn effective_percent(&self, now_ms: i64) -> u8 {
        if self.resets_at.is_some_and(|reset| reset <= now_ms) {
            0
        } else {
            self.percent
        }
    }

    /// Spent = at 100 % with a reset still in the future (or none known).
    pub fn spent(&self, now_ms: i64) -> bool {
        self.effective_percent(now_ms) >= 100
    }
}

/// The windows the pickers weigh: the 5-hour session, the weekly, and the
/// model-scoped weeklies keyed by model alias (lowercased display name, the
/// `model:<alias>` key without its prefix).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageWindows {
    pub session: Option<Window>,
    pub weekly: Option<Window>,
    pub model: BTreeMap<String, Window>,
}

impl UsageWindows {
    /// The model window a run on `model` would spend, when one is reported:
    /// exact alias first, then a window whose alias contains the model
    /// (`fable` ↔ `fable 5.1`), else none.
    pub fn model_window(&self, model: Option<&str>) -> Option<&Window> {
        let model = model.map(str::trim).filter(|m| !m.is_empty())?.to_ascii_lowercase();
        self.model.get(&model).or_else(|| {
            self.model
                .iter()
                .find(|(alias, _)| alias.contains(&model) || model.contains(alias.as_str()))
                .map(|(_, window)| window)
        })
    }

    /// The window `key` names in the wall vocabulary (contract
    /// `codingSessionBlocked.windows`): `session`, `weekly`, or `model` — the
    /// latter being the WORST model window, since the wall names no alias.
    pub fn by_key(&self, key: &str, now_ms: i64) -> Option<Window> {
        match key {
            "session" => self.session.clone(),
            "weekly" => self.weekly.clone(),
            "model" => self
                .model
                .values()
                .max_by_key(|window| window.effective_percent(now_ms))
                .cloned(),
            _ => None,
        }
    }
}

/// One account profile of one agent on this device, with its usage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileUsage {
    /// A device-local profile id.
    pub profile_id: String,
    pub agent: CodingAgent,
    pub signed_in: bool,
    pub health: Health,
    pub windows: UsageWindows,
    /// What every surface calls the login (`accountName`: its email, else
    /// its plan). Never a decision input.
    pub name: String,
}

impl ProfileUsage {
    pub fn eligible(&self, agent: CodingAgent) -> bool {
        self.agent == agent && self.signed_in && self.health == Health::Ok
    }

    /// EXP-1532: PROVABLY unusable — signed out, or its grant is dead. Not
    /// the same as `!eligible`: a login never probed (`unknown`) is not
    /// known broken, and a launch that names it keeps it.
    pub fn broken(&self) -> bool {
        !self.signed_in || matches!(self.health, Health::SignedOut | Health::NeedsRelogin)
    }

    /// What a person calls the login.
    pub fn local_name(&self) -> &str {
        &self.name
    }

    /// The ordering key — lowest 5h percent, then weekly, then the model
    /// window the run needs. Windows a profile does not report count as
    /// empty.
    pub fn headroom_key(&self, model: Option<&str>, now_ms: i64) -> (u8, u8, u8) {
        let pct = |window: Option<&Window>| {
            window.map(|w| w.effective_percent(now_ms)).unwrap_or(0)
        };
        (
            pct(self.windows.session.as_ref()),
            pct(self.windows.weekly.as_ref()),
            pct(self.windows.model_window(model)),
        )
    }

    /// Any window a run on `model` would spend sits at 100 % with its
    /// reset still ahead.
    pub fn spent_for(&self, model: Option<&str>, now_ms: i64) -> bool {
        self.windows.session.as_ref().is_some_and(|w| w.spent(now_ms))
            || self.windows.weekly.as_ref().is_some_and(|w| w.spent(now_ms))
            || self.windows.model_window(model).is_some_and(|w| w.spent(now_ms))
    }
}

/// Whether `windows` on `agent` leave the pick to the picker at all: only
/// claude rotates (codex keeps one login per session — interface E).
pub fn rotates(agent: CodingAgent) -> bool {
    agent == CodingAgent::Claude
}

/// The account a fresh start should run on: the signed-in, healthy profile
/// of `agent` with the MOST HEADROOM — lowest session (5h) percent, then
/// weekly, then the `model` window — skipping any profile whose window sits
/// at 100 % with a reset still in the future. `None` = keep the launch's own
/// account (no eligible profile at all).
///
/// Ties keep the listing order, so a caller that lists the launch's own
/// account first keeps it unless another login has STRICTLY more headroom.
pub fn pick_start_account(
    profiles: &[ProfileUsage],
    agent: CodingAgent,
    model: Option<&str>,
    now_ms: i64,
) -> Option<String> {
    if !rotates(agent) {
        return None;
    }
    profiles
        .iter()
        .filter(|profile| profile.eligible(agent) && !profile.spent_for(model, now_ms))
        .min_by_key(|profile| profile.headroom_key(model, now_ms))
        .map(|profile| profile.profile_id.clone())
}

/// EXP-1669: [`pick_start_account`]'s fallback for a launch whose own login
/// is broken or spent: any signed-in login of `agent` not PROVABLY broken
/// (health `ok` or `unknown`) and not spent, most headroom first.
pub fn pick_open_account(
    profiles: &[ProfileUsage],
    agent: CodingAgent,
    model: Option<&str>,
    now_ms: i64,
) -> Option<String> {
    profiles
        .iter()
        .filter(|profile| {
            profile.agent == agent && !profile.broken() && !profile.spent_for(model, now_ms)
        })
        .min_by_key(|profile| profile.headroom_key(model, now_ms))
        .map(|profile| profile.profile_id.clone())
}

/// What the start pick changed, for the log line and the run note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPick {
    /// The profile the launch named.
    pub from: String,
    /// The profile it runs on instead.
    pub to: String,
    pub to_name: String,
    /// One sentence: which account, why (the log line and the run note).
    pub message: String,
}

impl StartPick {
    /// The line the RUN carries (prefixed to its seed prompt, so the hop is
    /// visible in the transcript and the agent knows nothing else changed).
    pub fn run_note(&self) -> String {
        format!("Note: Exponential moved this session to another account before it started — {}.", self.message)
    }
}

/// The pick for a launch on `agent`/`model` whose options name `account`
/// (`None` = unpinned), off the usage cache. `None` = the launch's
/// own account stands: rotation is off, the agent never rotates, no
/// eligible profile has more headroom, or the launch's account IS the pick.
///
/// EXP-1107 (owner decision): a PINNED launch — `account` names a profile:
/// the composer's pick, the last used login or a trigger's account
/// — keeps it unless that login is WALLED (spent on a
/// window the run would draw on); "less headroom" never overrides a person's
/// choice. Only an unpinned launch (`None`, or [`start_pick_from`] told so)
/// goes to the most headroom.
///
/// The launch's own account is listed FIRST, so a tie keeps it.
pub fn start_pick(
    profiles: &[ProfileUsage],
    auto_rotate: bool,
    agent: CodingAgent,
    model: Option<&str>,
    account: Option<&str>,
    now_ms: i64,
) -> Option<StartPick> {
    let pinned = !super::profiles::is_unpinned(account);
    start_pick_from(profiles, auto_rotate, agent, model, account, pinned, now_ms)
}

/// [`start_pick`] with the pin said outright: `pinned = false` starts from
/// `account` but still goes to the most headroom.
pub fn start_pick_from(
    profiles: &[ProfileUsage],
    auto_rotate: bool,
    agent: CodingAgent,
    model: Option<&str>,
    account: Option<&str>,
    pinned: bool,
    now_ms: i64,
) -> Option<StartPick> {
    if !rotates(agent) {
        return None;
    }
    let from = super::profiles::profile_id(account);
    // EXP-1532: a launch bound for a BROKEN login moves off it whatever the
    // pin or the rotation toggle say — keeping it only fails the start.
    // EXP-1669: so does one bound for a SPENT login (a window the run draws
    // on at 100 % until its reset): started there it walls before its first
    // word, and the rotation that would rescue it may be switched off.
    let own_stuck = profiles.iter().any(|profile| {
        profile.profile_id == from && (profile.broken() || profile.spent_for(model, now_ms))
    });
    if !auto_rotate && !own_stuck {
        return None;
    }
    let mut ordered: Vec<&ProfileUsage> = profiles.iter().collect();
    ordered.sort_by_key(|profile| profile.profile_id != from);
    let ordered: Vec<ProfileUsage> = ordered.into_iter().cloned().collect();
    // EXP-1669: off a stuck login, a sibling whose health was merely never
    // judged (`unknown`, not provably broken) with room left beats staying.
    let to = pick_start_account(&ordered, agent, model, now_ms)
        .or_else(|| own_stuck.then(|| pick_open_account(&ordered, agent, model, now_ms)).flatten())?;
    if to == from {
        return None;
    }
    let target = ordered.iter().find(|profile| profile.profile_id == to)?;
    // A launch account the usage cache does not list (a login past
    // MAX_USAGE_PROFILES, an API-key login that is never monitored) is not
    // known to be walled: the launch keeps it rather than blaming a sign-in.
    let own = ordered.iter().find(|profile| profile.profile_id == from)?;
    if pinned && !own_stuck {
        return None;
    }
    let reason = if own.broken() {
        format!("{} is signed out", own.name)
    } else if own.spent_for(model, now_ms) {
        let (key, window) = spent_window(own, model, now_ms);
        format!(
            "{} hit its {} limit{}",
            own.name,
            window_label(key),
            until_suffix(window.and_then(|w| w.resets_at))
        )
    } else {
        format!("{} has less headroom", own.name)
    };
    let message = format!("Starting on {} — {reason}", target.name);
    Some(StartPick {
        from,
        to: to.clone(),
        to_name: target.name.clone(),
        message,
    })
}

/// Apply [`start_pick`] to a launch: rewrite `account` in place and hand
/// back what changed. The ONE call `coding::prepare` makes for every fresh
/// issue, batch and action launch on the device. An account the launch
/// named explicitly (a composer, device-default or trigger pick) is kept unless it is walled (EXP-1107, see [`start_pick`]);
/// `named = false` leaves it unpinned.
pub fn apply_start_pick(
    account: &mut Option<String>,
    named: bool,
    profiles: &[ProfileUsage],
    auto_rotate: bool,
    agent: CodingAgent,
    model: Option<&str>,
    now_ms: i64,
) -> Option<StartPick> {
    let pinned = named && !super::profiles::is_unpinned(account.as_deref());
    let pick =
        start_pick_from(profiles, auto_rotate, agent, model, account.as_deref(), pinned, now_ms)?;
    *account = Some(pick.to.clone());
    Some(pick)
}

pub fn spent_window<'a>(
    profile: &'a ProfileUsage,
    model: Option<&str>,
    now_ms: i64,
) -> (&'static str, Option<&'a Window>) {
    if profile.windows.session.as_ref().is_some_and(|w| w.spent(now_ms)) {
        ("session", profile.windows.session.as_ref())
    } else if profile.windows.weekly.as_ref().is_some_and(|w| w.spent(now_ms)) {
        ("weekly", profile.windows.weekly.as_ref())
    } else {
        ("model", profile.windows.model_window(model))
    }
}

/// The wall vocabulary as a person reads it.
pub fn window_label(key: &str) -> &'static str {
    match key {
        "session" => "5h",
        "weekly" => "weekly",
        "model" => "model",
        _ => "usage",
    }
}

/// ` (resets 23:10)` in local time, or nothing when the reset is unknown.
pub fn until_suffix(resets_at_ms: Option<i64>) -> String {
    resets_at_ms
        .and_then(local_hhmm)
        .map(|at| format!(" (resets {at})"))
        .unwrap_or_default()
}

fn local_hhmm(unix_ms: i64) -> Option<String> {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(unix_ms)
        .single()
        .map(|at| at.format("%H:%M").to_string())
}
