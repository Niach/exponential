//! EXP-1005 / EXP-1067 — the ACCOUNT ROTATION decision, pure and headless.
//!
//! Every run on this device (person-started, trigger, agent-started)
//! spends ONE signed-in account profile of its agent. Two moments
//! decide which:
//!
//! * **At start** ([`pick_start_account`], applied by
//!   [`apply_start_pick`] inside `coding::prepare`, so every launch path on
//!   the device — desktop, daemon, relay, engine — goes through it once): the
//!   signed-in, healthy profile with the MOST headroom, read off the usage
//!   cache ([`crate::agent_usage::profile_usage_snapshot`], no probe: the
//!   cache is fresh enough to avoid an obviously walled login). EXP-1107: a
//!   launch that NAMES its account (the composer's pick, the last used login,
//!   a trigger's account) keeps it unless that
//!   login is WALLED; only an unpinned launch goes to the most headroom.
//!   EXP-1669: a walled (or broken) launch login moves whatever the pin or
//!   the rotation toggle say, to a login not provably broken when no
//!   healthy one has room.
//! * **At a wall** ([`pick_rotation_target`], driven by a host's
//!   [`RotationTracker`] beat): a run whose `blocked.kind = rate_limit` is
//!   moved to another profile with headroom on the window it hit — after a
//!   FORCED usage read of every profile
//!   ([`crate::agent_usage::collect_now`]), never off cached numbers — as a
//!   RESUME of the same row naming the target (the same switch a person
//!   makes; EXP-1292: no new row, nothing to inherit). EXP-1107: ONE forced read per AGENT per
//!   beat ([`RotationTracker::plan_beat`], [`InflightProbes`]), however many
//!   of its runs are walled, and every one of them decided off that one
//!   result ([`RotationTracker::decide_batch`]) — N per-run probes raced the
//!   usage cache's load→mutate→save and sent N runs to the same login.
//!
//! Guards, each enforced ONCE here: claude only (codex keeps one login per
//! session by contract and waits for its reset); repo-backed runs only (a
//! scratch run's dir is purged when the switch ends it, so its resume has
//! nowhere to go); between turns only (the turn slot, EXP-848, is the
//! authority — the host reads it and passes `idle`); a per-run cooldown and
//! a cap on rotations, both persisted ([`RotationTracker::load`]) so a
//! restart does not reset them; never into a profile that hit the SAME
//! window inside its own reset; the device toggle
//! `Settings.auto_rotate_accounts` (default ON, Danny 2026-09-25) turns the
//! whole thing off. The hop is SAID in the run ([`switch_prompt`]).
//!
//! A START pick only: a resume (merge-upstream, review findings, a refused
//! land, a conflict relaunch) keeps its RECORDED account (EXP-906) and never
//! re-picks; moving a run that hit a wall is the mid-run switch above.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::agent_accounts::Health;
use crate::CodingAgent;

/// One usage window: `percent` used (0–100) and when it resets (unix ms).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub percent: u8,
    pub resets_at: Option<i64>,
}

impl Window {
    /// The percent that still COUNTS at `now_ms`: a window whose reset has
    /// passed since it was read is open again, whatever number it quoted.
    fn effective_percent(&self, now_ms: i64) -> u8 {
        if self.resets_at.is_some_and(|reset| reset <= now_ms) {
            0
        } else {
            self.percent
        }
    }

    /// Spent = at 100 % with a reset still in the future (or none known).
    fn spent(&self, now_ms: i64) -> bool {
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
    fn model_window(&self, model: Option<&str>) -> Option<&Window> {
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
    fn by_key(&self, key: &str, now_ms: i64) -> Option<Window> {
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
    fn eligible(&self, agent: CodingAgent) -> bool {
        self.agent == agent && self.signed_in && self.health == Health::Ok
    }

    /// EXP-1532: PROVABLY unusable — signed out, or its grant is dead. Not
    /// the same as `!eligible`: a login never probed (`unknown`) is not
    /// known broken, and a launch that names it keeps it.
    fn broken(&self) -> bool {
        !self.signed_in || matches!(self.health, Health::SignedOut | Health::NeedsRelogin)
    }

    /// What a person calls the login.
    fn local_name(&self) -> &str {
        &self.name
    }

    /// The ordering key — lowest 5h percent, then weekly, then the model
    /// window the run needs. Windows a profile does not report count as
    /// empty.
    fn headroom_key(&self, model: Option<&str>, now_ms: i64) -> (u8, u8, u8) {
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
    fn spent_for(&self, model: Option<&str>, now_ms: i64) -> bool {
        self.windows.session.as_ref().is_some_and(|w| w.spent(now_ms))
            || self.windows.weekly.as_ref().is_some_and(|w| w.spent(now_ms))
            || self.windows.model_window(model).is_some_and(|w| w.spent(now_ms))
    }
}

/// The brake on a rotating run: no rotation before `cooldown_until` (unix
/// ms), and at most `cap` rotations per wall.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RotationGuard {
    pub cooldown_until: Option<i64>,
    pub rotations_this_wall: u32,
    pub cap: u32,
}

/// How long after a rotation the SAME run chain is left alone, whatever its
/// new account reports: a switch replays the transcript into the new login,
/// and a second hop inside this window would only be that replay's own cost
/// walling the next account too.
pub const ROTATION_COOLDOWN_MS: i64 = 10 * 60 * 1000;

/// Rotations one run chain may take inside [`ROTATION_WINDOW_MS`] before it
/// waits for a reset instead — the thrash cap.
pub const ROTATIONS_PER_WALL: u32 = 3;

/// The rolling window the cap counts in (the 5h window the wall usually is).
pub const ROTATION_WINDOW_MS: i64 = 5 * 60 * 60 * 1000;

/// After a probe found NO target, how long the run is left to wait before
/// the host spends another forced collection on it — unless the wall's own
/// reset comes first.
pub const NO_TARGET_RETRY_MS: i64 = 15 * 60 * 1000;

/// How long a chain's state outlives its last LIVE sighting. A switch ends
/// the old row and registers the resumed one only after `coding::prepare`
/// (a git fetch, a token mint: seconds), so a beat landing in that gap sees
/// no session on the worktree — dropping the state there would void the
/// cooldown and the cap on every desktop switch.
pub const CHAIN_GRACE_MS: i64 = 10 * 60 * 1000;

/// EXP-1107: after a switch the host could not make (refused: a turn started
/// meanwhile; failed: the resume errored), how long before the chain is
/// probed again. The rotation is UNDONE ([`RotationTracker::undo_switch`]) —
/// it neither counts toward the cap nor starts the 10-minute cooldown — but
/// a switch that fails every time must not buy a forced probe of every
/// login on every 5-second beat either.
pub const SWITCH_RETRY_MS: i64 = 60 * 1000;

/// Whether `windows` on `agent` leave the pick to the picker at all: only
/// claude rotates (codex keeps one login per session — interface E).
pub fn rotates(agent: CodingAgent) -> bool {
    agent == CodingAgent::Claude
}

/// EXP-1005 — whether THIS device handles a wall on `agent` itself (rotates
/// the run between turns), which is what tells the server to send the owner
/// no rate-limit notification (`setBlocked { handled }`). True only when
/// rotation is on, the agent rotates AND `profiles` hold at least two
/// eligible logins (signed in, healthy): a one-login machine has nowhere to
/// move the run, so its owner hears about the wall (EXP-980), as codex's
/// always does — throttled server-side to one per profile per hour.
pub fn wall_handled_by(
    agent: CodingAgent,
    settings: &crate::settings::Settings,
    profiles: &[ProfileUsage],
) -> bool {
    settings.auto_rotate_accounts
        && rotates(agent)
        && profiles.iter().filter(|profile| profile.eligible(agent)).count() >= 2
}

/// [`wall_handled_by`] off the usage cache under `data_dir`.
pub fn wall_handled_here(
    agent: CodingAgent,
    settings: &crate::settings::Settings,
    data_dir: &Path,
) -> bool {
    wall_handled_by(
        agent,
        settings,
        &crate::agent_usage::profile_usage_snapshot(agent, data_dir),
    )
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
fn pick_open_account(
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

/// The profile a run of `agent` (on `model`) that hit `window_hit` on
/// `current` should move to: never one that hit the SAME window inside its
/// own reset, never one spent on ANY window the run would draw on (a
/// candidate open on the 5h window but at 100 % weekly walls the moment the
/// transcript is replayed into it, and the next probe would hop straight
/// back — the ping-pong the cooldown alone cannot stop), never while
/// `guard.cooldown_until` is in the future or `rotations_this_wall >= cap`.
/// `None` = wait for the reset.
///
/// `window_hit` is the wall's own vocabulary (`session` | `weekly` |
/// `model`); a window a candidate does not report counts as open. Among the
/// candidates the one with the most headroom on the HIT window wins, the
/// overall headroom breaking ties.
pub fn pick_rotation_target(
    current: &str,
    agent: CodingAgent,
    profiles: &[ProfileUsage],
    window_hit: &str,
    model: Option<&str>,
    guard: &RotationGuard,
    now_ms: i64,
) -> Option<String> {
    pick_rotation_target_spread(current, agent, profiles, window_hit, model, guard, now_ms, &BTreeMap::new())
}

/// [`pick_rotation_target`] inside one beat's batch (EXP-1107): `claimed`
/// counts the runs this batch already sent to each profile, and the LEAST
/// claimed candidate wins before headroom is weighed — two runs walled on
/// one login move to two different ones. A claimed profile is still a
/// target when no unclaimed one has headroom: parking the run instead would
/// only defer the same move by [`NO_TARGET_RETRY_MS`] (the claims are per
/// beat), leaving a run idle beside a login that can take it; if the shared
/// login then walls too, the cooldown and the cap bound what that costs.
#[allow(clippy::too_many_arguments)]
fn pick_rotation_target_spread(
    current: &str,
    agent: CodingAgent,
    profiles: &[ProfileUsage],
    window_hit: &str,
    model: Option<&str>,
    guard: &RotationGuard,
    now_ms: i64,
    claimed: &BTreeMap<String, u32>,
) -> Option<String> {
    if guard.cooldown_until.is_some_and(|until| now_ms < until) {
        return None;
    }
    if guard.rotations_this_wall >= guard.cap {
        return None;
    }
    if !rotates(agent) {
        return None;
    }
    profiles
        .iter()
        .filter(|profile| profile.profile_id != current && profile.eligible(agent))
        .filter(|profile| !profile.spent_for(model, now_ms))
        .filter(|profile| {
            !profile
                .windows
                .by_key(window_hit, now_ms)
                .is_some_and(|window| window.spent(now_ms))
        })
        .min_by_key(|profile| {
            let hit = profile
                .windows
                .by_key(window_hit, now_ms)
                .map(|window| window.effective_percent(now_ms))
                .unwrap_or(0);
            let claims = claimed.get(&profile.profile_id).copied().unwrap_or(0);
            (claims, hit, profile.headroom_key(model, now_ms))
        })
        .map(|profile| profile.profile_id.clone())
}

// ---------------------------------------------------------------------------
// The start pick, as `coding::prepare` applies it
// ---------------------------------------------------------------------------

/// FEED-61: the 5h-window percent one LIVE run on a login is assumed to
/// still spend. The usage cache holds what a login has already burned, so
/// two runs started minutes apart both read the same "most headroom" and
/// pile onto one account — the release run and a chat shared one window with
/// eight subagents while a second login sat idle.
pub const LIVE_RUN_BURN: u8 = 10;

/// The start pick's view of `profiles` with the runs already live on each
/// (`live`: profile id → count, [`crate::run_registry::live_runs_per_account`])
/// priced in: every live run adds [`LIVE_RUN_BURN`] to the session percent.
/// Capped below 100: a busy login is less attractive, never "walled", so a
/// PINNED launch keeps it (EXP-1107) and a lone login still takes the run.
pub fn weigh_live_runs(
    mut profiles: Vec<ProfileUsage>,
    live: &BTreeMap<String, u32>,
    now_ms: i64,
) -> Vec<ProfileUsage> {
    for profile in &mut profiles {
        let Some(runs) = live.get(&profile.profile_id).copied().filter(|runs| *runs > 0) else {
            continue;
        };
        let session = profile.windows.session.take().unwrap_or_default();
        if session.spent(now_ms) {
            profile.windows.session = Some(session);
            continue;
        }
        let burn = u32::from(LIVE_RUN_BURN).saturating_mul(runs);
        let percent = (u32::from(session.effective_percent(now_ms)) + burn).min(99) as u8;
        profile.windows.session = Some(Window {
            percent,
            // A reset already behind us would zero the estimate again.
            resets_at: session.resets_at.filter(|reset| *reset > now_ms),
        });
    }
    profiles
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
    let pinned = !crate::agent_profiles::is_unpinned(account);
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
    let from = crate::agent_profiles::profile_id(account);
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
    let pinned = named && !crate::agent_profiles::is_unpinned(account.as_deref());
    let pick =
        start_pick_from(profiles, auto_rotate, agent, model, account.as_deref(), pinned, now_ms)?;
    *account = Some(pick.to.clone());
    Some(pick)
}

fn spent_window<'a>(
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

// ---------------------------------------------------------------------------
// The wall beat — what a host runs on its tick
// ---------------------------------------------------------------------------

/// One live run behind its agent's usage wall, as the host reads it off the
/// engine session (`blocked()`, the turn slot) and its own registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalledRun {
    pub session_id: String,
    /// The run's worktree — the identity of the run CHAIN: a switch ends this
    /// row and resumes a new one in the same tree, and the cooldown and cap
    /// must follow the chain, not the row.
    pub chain_key: String,
    pub agent: CodingAgent,
    /// The profile the run is ON.
    pub account: String,
    /// The model the run spends (the run registry's), for the model window.
    pub model: Option<String>,
    /// `blocked.window` — `session` | `weekly` | `model`.
    pub window: String,
    /// `blocked.resetsAt`, unix ms, when the agent named one.
    pub resets_at_ms: Option<i64>,
    /// The turn slot: `true` = between turns.
    pub idle: bool,
    /// No run record on this host: the switch has nothing to resume from,
    /// so it waits for the reset. A repo-less (scratch) run DOES rotate: the
    /// switch suspends it (EXP-1292) and resumes it in the same scratch dir,
    /// which a suspended run's exit never purges.
    pub unrecorded: bool,
    /// #EXP-2593: the run's team (its run record's), and that team's
    /// rotation accounts, read once per probe ([`with_team_allowlists`]);
    /// empty = any login.
    pub team_id: String,
    pub allowed: Vec<String>,
}

/// #EXP-2593: `runs` with each one's team rotation accounts filled in,
/// `fetch` called once per team (`None` = unknown: any login, as before).
pub fn with_team_allowlists(runs: &[WalledRun], fetch: impl Fn(&str) -> Option<Vec<String>>) -> Vec<WalledRun> {
    let mut teams: BTreeMap<String, Vec<String>> = BTreeMap::new();
    runs.iter()
        .map(|run| {
            let mut run = run.clone();
            if !run.team_id.is_empty() {
                run.allowed = teams
                    .entry(run.team_id.clone())
                    .or_insert_with(|| fetch(&run.team_id).unwrap_or_default())
                    .clone();
            }
            run
        })
        .collect()
}

/// Why a walled run is NOT being rotated right now — logged once per change
/// by the host, never shown as an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hold {
    /// `Settings.auto_rotate_accounts` is off on this device.
    Off,
    /// Codex: one login per session by contract; it waits for the reset.
    AgentNeverRotates,
    /// No run record on this host to resume from. It waits for the reset.
    NoRecord,
    /// A turn is in flight — the switch waits for it to finish.
    MidTurn,
    /// Rotated recently; the chain is left alone until `until_ms`.
    CoolingDown { until_ms: i64 },
    /// The cap for this chain is spent; it waits for the reset.
    Capped,
    /// A probe found no target; the next one is due at `until_ms`.
    WaitingForReset { until_ms: i64 },
    /// The last switch was refused or failed (and undone); the next try is
    /// due at `until_ms` ([`SWITCH_RETRY_MS`]).
    RetryingSwitch { until_ms: i64 },
}

/// What the beat wants the host to do for one walled run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Spend a forced usage read on `agent`'s profiles and call
    /// [`RotationTracker::decide`] with the result.
    Probe,
    Hold(Hold),
}

/// The outcome of a probe for one walled run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Resume the run on `target` (a profile id), with `prompt` as the
    /// resume's own first message.
    Switch {
        target: String,
        target_name: String,
        prompt: String,
    },
    /// No profile has headroom on the window the run hit: stay walled until
    /// `until_ms` (the wall's reset, or the retry spacing).
    Wait { until_ms: i64 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ChainState {
    /// Unix ms of every rotation inside the cap window, oldest first.
    rotations: Vec<i64>,
    /// A probe found nothing: no new probe before this.
    no_target_until: Option<i64>,
    /// The wall a `no_target` verdict was given for, so a NEW wall (another
    /// window, another account) probes at once.
    no_target_wall: Option<(String, String)>,
    /// Unix ms of the last beat that saw a live run on this chain.
    last_live_ms: i64,
    /// EXP-1107: an undone switch — no new probe before this.
    switch_retry_until: Option<i64>,
}

impl ChainState {
    /// The newest moment this chain still matters from: its last rotation,
    /// its park, or its last live sighting.
    fn last_touched_ms(&self) -> i64 {
        self.rotations
            .iter()
            .copied()
            .chain(self.no_target_until)
            .chain(Some(self.last_live_ms))
            .max()
            .unwrap_or(0)
    }
}

/// The on-disk form of the chains: `{"chains": {"<chain key>": ...}}`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoredChains {
    chains: BTreeMap<String, ChainState>,
}

/// The chain memory's file, beside `agent-usage.json`.
const STORE_FILE: &str = "account-rotation.json";

fn store_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join(STORE_FILE)
}

fn store_lock_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join(format!("{STORE_FILE}.lock"))
}

fn read_stored(data_dir: &Path) -> StoredChains {
    std::fs::read_to_string(store_path(data_dir))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// The per-host memory the beat needs: one entry per run chain. The cooldown
/// and the cap are PERSISTED ([`Self::load`], [`Self::save`]): a daemon's
/// self-update re-exec or an IDE restart must not hand a thrashing chain a
/// fresh cap.
#[derive(Clone, Debug, Default)]
pub struct RotationTracker {
    chains: BTreeMap<String, ChainState>,
}

impl RotationTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// The tracker as the store under `data_dir` remembers it, pruned to
    /// the chains touched inside [`ROTATION_WINDOW_MS`]: anything older
    /// cannot count against a cap or a cooldown any more. A missing or
    /// unreadable file is an empty tracker.
    pub fn load(data_dir: &Path, now_ms: i64) -> Self {
        let _guard = api::settings_lock::locked_at(&store_lock_path(data_dir));
        let mut chains = read_stored(data_dir).chains;
        chains.retain(|_, state| now_ms - state.last_touched_ms() < ROTATION_WINDOW_MS);
        Self { chains }
    }

    /// Persist this tracker's chains: a read-modify-write under the store's
    /// lock, so the daemon and the IDE (one data dir, REV-20) each keep the
    /// chains they host without clobbering the other's. Chains nobody
    /// touched inside [`ROTATION_WINDOW_MS`] are dropped on the way.
    /// Best-effort: a failed write costs at most one extra rotation after a
    /// restart.
    pub fn save(&self, data_dir: &Path, now_ms: i64) {
        let _guard = api::settings_lock::locked_at(&store_lock_path(data_dir));
        let mut stored = read_stored(data_dir);
        for (key, state) in &self.chains {
            stored.chains.insert(key.clone(), state.clone());
        }
        stored
            .chains
            .retain(|_, state| now_ms - state.last_touched_ms() < ROTATION_WINDOW_MS);
        let Ok(mut json) = serde_json::to_string_pretty(&stored) else {
            return;
        };
        json.push('\n');
        if let Err(err) = api::atomic_file::write_atomic(&store_path(data_dir), &json) {
            log::warn!("account rotation: {} could not be written: {err}", STORE_FILE);
        }
    }

    /// The guard for `chain_key` as [`pick_rotation_target`] reads it.
    pub fn guard(&self, chain_key: &str, now_ms: i64) -> RotationGuard {
        let state = self.chains.get(chain_key);
        let recent = state
            .map(|state| {
                state
                    .rotations
                    .iter()
                    .filter(|at| now_ms - **at < ROTATION_WINDOW_MS)
                    .count() as u32
            })
            .unwrap_or(0);
        let cooldown_until = state
            .and_then(|state| state.rotations.last().copied())
            .map(|last| last + ROTATION_COOLDOWN_MS)
            .filter(|until| now_ms < *until);
        RotationGuard {
            cooldown_until,
            rotations_this_wall: recent,
            cap: ROTATIONS_PER_WALL,
        }
    }

    /// What to do about `run` this beat.
    pub fn step(&self, run: &WalledRun, auto_rotate: bool, now_ms: i64) -> Step {
        if !auto_rotate {
            return Step::Hold(Hold::Off);
        }
        if !rotates(run.agent) {
            return Step::Hold(Hold::AgentNeverRotates);
        }
        if run.unrecorded {
            return Step::Hold(Hold::NoRecord);
        }
        if !run.idle {
            return Step::Hold(Hold::MidTurn);
        }
        let guard = self.guard(&run.chain_key, now_ms);
        if let Some(until_ms) = guard.cooldown_until {
            return Step::Hold(Hold::CoolingDown { until_ms });
        }
        if guard.rotations_this_wall >= guard.cap {
            return Step::Hold(Hold::Capped);
        }
        if let Some(until_ms) = self
            .chains
            .get(&run.chain_key)
            .and_then(|state| state.switch_retry_until)
            .filter(|until| now_ms < *until)
        {
            return Step::Hold(Hold::RetryingSwitch { until_ms });
        }
        if let Some(state) = self.chains.get(&run.chain_key) {
            let same_wall = state.no_target_wall.as_ref()
                == Some(&(run.account.clone(), run.window.clone()));
            if let (true, Some(until_ms)) = (same_wall, state.no_target_until) {
                if now_ms < until_ms {
                    return Step::Hold(Hold::WaitingForReset { until_ms });
                }
            }
        }
        Step::Probe
    }

    /// EXP-1107 — this beat's walled runs, sorted into the holds and ONE
    /// probe batch per agent: however many runs of one login are walled,
    /// the host spends ONE forced read on the agent and decides them all off
    /// it ([`Self::decide_batch`]). A host skips the runs of an agent whose
    /// batch is still in flight ([`InflightProbes::busy`]) before it asks.
    pub fn plan_beat(&self, runs: Vec<WalledRun>, auto_rotate: bool, now_ms: i64) -> BeatPlan {
        let mut plan = BeatPlan::default();
        for run in runs {
            match self.step(&run, auto_rotate, now_ms) {
                Step::Hold(hold) => plan.holds.push((run, hold)),
                Step::Probe => match plan.probes.iter_mut().find(|batch| batch.agent == run.agent) {
                    Some(batch) => {
                        if !batch.runs.iter().any(|seen| seen.chain_key == run.chain_key) {
                            batch.runs.push(run);
                        }
                    }
                    None => plan.probes.push(ProbeBatch { agent: run.agent, runs: vec![run] }),
                },
            }
        }
        for batch in &mut plan.probes {
            batch.runs.sort_by(|a, b| a.chain_key.cmp(&b.chain_key));
        }
        plan
    }

    /// EXP-1107 — decide every run of one [`ProbeBatch`] off the ONE forced
    /// read, under the caller's single tracker lock. The runs go in chain
    /// order (deterministic, [`Self::plan_beat`] sorts them), and each
    /// switch CLAIMS its target so the next run prefers another login with
    /// headroom ([`pick_rotation_target_spread`] — shared only when none is
    /// left). One decision per run, in `runs` order.
    pub fn decide_batch(
        &mut self,
        runs: &[WalledRun],
        profiles: &[ProfileUsage],
        now_ms: i64,
    ) -> Vec<Decision> {
        let mut claimed: BTreeMap<String, u32> = BTreeMap::new();
        runs.iter()
            .map(|run| {
                let decision = self.decide_claimed(run, profiles, now_ms, &claimed);
                if let Decision::Switch { target, .. } = &decision {
                    *claimed.entry(target.clone()).or_default() += 1;
                }
                decision
            })
            .collect()
    }

    /// EXP-1107 — the host could not make the switch [`Self::decide`]
    /// counted at `decided_at_ms` (refused: a turn started; failed: the
    /// resume errored): take the rotation back, so it spends neither the
    /// cap nor the cooldown, and retry after [`SWITCH_RETRY_MS`]. Undo, not
    /// count-on-success: the count must be PERSISTED before the host acts
    /// (a re-exec mid-switch must still remember it), so the rotation exists
    /// the moment it is decided and only a known failure removes it.
    pub fn undo_switch(&mut self, chain_key: &str, decided_at_ms: i64, now_ms: i64) {
        let Some(state) = self.chains.get_mut(chain_key) else {
            return;
        };
        if let Some(at) = state.rotations.iter().rposition(|at| *at == decided_at_ms) {
            state.rotations.remove(at);
        }
        state.switch_retry_until = Some(now_ms + SWITCH_RETRY_MS);
        state.last_live_ms = state.last_live_ms.max(now_ms);
    }

    /// Fold a forced read into a decision for `run`, and remember it: a
    /// switch counts against the chain's cap and starts its cooldown (until
    /// the host reports it could not make it, [`Self::undo_switch`]); a wait
    /// parks the chain until the wall's reset or [`NO_TARGET_RETRY_MS`],
    /// whichever is sooner. A beat with several walled runs of one agent
    /// uses [`Self::decide_batch`].
    pub fn decide(&mut self, run: &WalledRun, profiles: &[ProfileUsage], now_ms: i64) -> Decision {
        self.decide_claimed(run, profiles, now_ms, &BTreeMap::new())
    }

    fn decide_claimed(
        &mut self,
        run: &WalledRun,
        profiles: &[ProfileUsage],
        now_ms: i64,
        claimed: &BTreeMap<String, u32>,
    ) -> Decision {
        // #EXP-2593: only the team's rotation accounts (and the run's own).
        let allowed = rotation_candidates(profiles.to_vec(), &run.allowed, Some(run.account.as_str()));
        // #EXP-2751: and only the logins this backend may use.
        let allowed = backend_candidates(allowed, Some(run.account.as_str()));
        let profiles = allowed.as_slice();
        let guard = self.guard(&run.chain_key, now_ms);
        let state = self.chains.entry(run.chain_key.clone()).or_default();
        state.last_live_ms = now_ms;
        let from = profiles.iter().find(|profile| profile.profile_id == run.account);
        // EXP-1281: a login is its email (`accountName`), never its internal
        // profile id — one the probe did not read is "another account".
        let from_name = from.map(|profile| profile.local_name().to_string());
        match pick_rotation_target_spread(
            &run.account,
            run.agent,
            profiles,
            &run.window,
            run.model.as_deref(),
            &guard,
            now_ms,
            claimed,
        ) {
            Some(target) => {
                let to = profiles.iter().find(|profile| profile.profile_id == target);
                let target_name = to.map(|profile| profile.local_name().to_string());
                state.rotations.retain(|at| now_ms - *at < ROTATION_WINDOW_MS);
                state.rotations.push(now_ms);
                state.no_target_until = None;
                state.no_target_wall = None;
                state.switch_retry_until = None;
                Decision::Switch {
                    prompt: switch_prompt(
                        from_name.as_deref(),
                        target_name.as_deref(),
                        &run.window,
                        run.resets_at_ms,
                    ),
                    target,
                    target_name: target_name.unwrap_or_else(|| UNNAMED_ACCOUNT.to_string()),
                }
            }
            None => {
                let retry = now_ms + NO_TARGET_RETRY_MS;
                let until_ms = run
                    .resets_at_ms
                    .filter(|reset| *reset > now_ms)
                    .map_or(retry, |reset| reset.min(retry));
                state.no_target_until = Some(until_ms);
                state.no_target_wall = Some((run.account.clone(), run.window.clone()));
                Decision::Wait { until_ms }
            }
        }
    }

    /// Note which chains have a LIVE run this beat, and forget the ones no
    /// run has been seen on for [`CHAIN_GRACE_MS`] — never the ones merely
    /// between an ended row and its resumed successor.
    pub fn retain_chains(&mut self, live: &[String], now_ms: i64) {
        for key in live {
            if let Some(state) = self.chains.get_mut(key) {
                state.last_live_ms = now_ms;
            }
        }
        self.chains
            .retain(|_, state| now_ms - state.last_live_ms <= CHAIN_GRACE_MS);
    }
}

/// EXP-1107 — one agent's walled runs, decided off ONE forced read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeBatch {
    pub agent: CodingAgent,
    /// Distinct chains, in chain-key order.
    pub runs: Vec<WalledRun>,
}

/// What [`RotationTracker::plan_beat`] hands the host: the runs it holds
/// (and why), and at most one probe per agent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BeatPlan {
    pub holds: Vec<(WalledRun, Hold)>,
    pub probes: Vec<ProbeBatch>,
}

/// EXP-1107 — the probe batches a host has in flight, per AGENT: a second
/// forced read of the same logins while one is running would race the usage
/// cache (load→mutate→save, last writer wins), so an agent's walled runs
/// wait for its batch to finish. Its chains stay listed while the batch's
/// switches end the old rows and resume the new ones, so the tracker keeps
/// their state across that gap.
#[derive(Clone, Debug, Default)]
pub struct InflightProbes {
    by_agent: Vec<(CodingAgent, Vec<String>)>,
}

impl InflightProbes {
    pub fn new() -> Self {
        Self::default()
    }

    /// A batch of `agent` is in flight.
    pub fn busy(&self, agent: CodingAgent) -> bool {
        self.by_agent.iter().any(|(busy, _)| *busy == agent)
    }

    /// Take `batch`'s agent; `false` = one of its batches is already in
    /// flight (spawn nothing).
    pub fn claim(&mut self, batch: &ProbeBatch) -> bool {
        if self.busy(batch.agent) {
            return false;
        }
        let chains = batch.runs.iter().map(|run| run.chain_key.clone()).collect();
        self.by_agent.push((batch.agent, chains));
        true
    }

    /// The batch of `agent` finished (every switch acted on).
    pub fn release(&mut self, agent: CodingAgent) {
        self.by_agent.retain(|(busy, _)| *busy != agent);
    }

    /// Every chain a batch in flight covers.
    pub fn chains(&self) -> Vec<String> {
        self.by_agent.iter().flat_map(|(_, chains)| chains.iter().cloned()).collect()
    }

    /// [`Self::claim`] for a host's shared set, held by the returned guard:
    /// the agent is released when it drops, so a probe that panics (or a
    /// task dropped mid-batch) cannot park that agent's rotation until a
    /// restart. `None` = a batch of the agent is already in flight.
    pub fn claim_guarded(probes: &Arc<Mutex<Self>>, batch: &ProbeBatch) -> Option<InflightClaim> {
        lock_probes(probes)
            .claim(batch)
            .then(|| InflightClaim { probes: Arc::clone(probes), agent: batch.agent })
    }
}

/// One claimed probe batch ([`InflightProbes::claim_guarded`]); dropping it
/// releases the agent.
#[derive(Debug)]
pub struct InflightClaim {
    probes: Arc<Mutex<InflightProbes>>,
    agent: CodingAgent,
}

impl Drop for InflightClaim {
    fn drop(&mut self) {
        lock_probes(&self.probes).release(self.agent);
    }
}

/// A poisoned lock (a panicking probe held it) still releases.
fn lock_probes(probes: &Mutex<InflightProbes>) -> std::sync::MutexGuard<'_, InflightProbes> {
    match probes.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// The resume's own first message on a rotation: what happened and why,
/// then `prompt::ACCOUNT_SWITCH_CONTINUE_PROMPT` (the launcher appends it to
/// every switch resume). Read by the agent AND shown in the run.
/// `None` = a login the probe could not name: never its profile id.
pub fn switch_prompt(from: Option<&str>, to: Option<&str>, window: &str, resets_at_ms: Option<i64>) -> String {
    let moved = match (from, to) {
        (Some(from), Some(to)) => format!("from {from} to {to}"),
        (None, Some(to)) => format!("to {to}"),
        (Some(from), None) => format!("from {from} to {UNNAMED_ACCOUNT}"),
        (None, None) => format!("to {UNNAMED_ACCOUNT}"),
    };
    if window == SIGNED_OUT_WINDOW {
        return format!("Exponential moved this session {moved}: the login was signed out on this device.");
    }
    format!(
        "Exponential moved this session {moved}: the {} window hit its limit{}.",
        window_label(window),
        until_suffix(resets_at_ms)
    )
}

/// EXP-1532 (#FEED-181) — the device-local wall of a run whose LOGIN broke:
/// its turn failed "Not logged in" (the engine's `signed_out` flag). The
/// rotation beat moves it exactly like a usage wall — the same tracker,
/// cooldown, cap and switch — so a signed-out profile never stops a session
/// while another login can take it. Never on the wire: the contract's
/// `codingSessionBlocked.kinds` stay as they are.
pub const SIGNED_OUT_KIND: &str = "signed_out";

/// The window a [`SIGNED_OUT_KIND`] wall names. No profile reports it, so
/// every healthy login counts as open on it.
pub const SIGNED_OUT_WINDOW: &str = "signed_out";

/// Whether a wall of `kind` is the rotation's to handle.
pub fn rotation_wall(kind: &str) -> bool {
    kind == "rate_limit" || kind == SIGNED_OUT_KIND
}

/// #EXP-2593 (agent-settings.json `rotationAccounts.candidateCases`): the
/// profiles a rotation of a run of a team may land on. `allowed` = the
/// team's rotation accounts (by name); empty = every profile. Otherwise
/// only the allowed names, plus the run's `own` login, so staying put is
/// always possible. Names compare trimmed and case-insensitively.
pub fn rotation_candidates(profiles: Vec<ProfileUsage>, allowed: &[String], own: Option<&str>) -> Vec<ProfileUsage> {
    let key = |name: &str| name.trim().to_lowercase();
    let keys: std::collections::HashSet<String> =
        allowed.iter().map(|name| key(name)).filter(|name| !name.is_empty()).collect();
    if keys.is_empty() {
        return profiles;
    }
    profiles
        .into_iter()
        .filter(|profile| Some(profile.profile_id.as_str()) == own || keys.contains(&key(&profile.name)))
        .collect()
}

/// #EXP-2751: the profiles this process's backend may run on (its
/// [`runner_core::backends::AgentPolicy`], by profile id or the login's
/// name); the run's `own` login stays, so staying put is always possible.
/// Every profile outside a restricted worker.
pub fn backend_candidates(profiles: Vec<ProfileUsage>, own: Option<&str>) -> Vec<ProfileUsage> {
    backend_candidates_under(&runner_core::backends::agent_policy(), profiles, own)
}

fn backend_candidates_under(
    policy: &runner_core::backends::AgentPolicy,
    profiles: Vec<ProfileUsage>,
    own: Option<&str>,
) -> Vec<ProfileUsage> {
    if policy.is_open() {
        return profiles;
    }
    profiles
        .into_iter()
        .filter(|profile| {
            Some(profile.profile_id.as_str()) == own
                || policy.allows(profile.agent.id(), &profile.profile_id, Some(profile.name.as_str()))
        })
        .collect()
}

/// EXP-1281: what the switch line calls a login it cannot name.
const UNNAMED_ACCOUNT: &str = "another account";

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    /// #EXP-2751: a restricted backend's rotation lands only on its own
    /// logins (by profile id or name), and the run's own login stays.
    #[test]
    fn backend_candidates_keep_only_the_backends_logins() {
        let profile = |id: &str, name: &str| ProfileUsage { name: name.to_string(), ..profile(id, 0, 0) };
        let profiles = vec![profile("p1", "work@x.at"), profile("p2", "me@home.at"), profile("p3", "other@x.at")];
        let ids = |kept: Vec<ProfileUsage>| kept.into_iter().map(|p| p.profile_id).collect::<Vec<_>>();
        let open = runner_core::backends::AgentPolicy::default();
        assert_eq!(ids(backend_candidates_under(&open, profiles.clone(), None)), ["p1", "p2", "p3"]);
        let mut policy = runner_core::backends::AgentPolicy::default();
        policy.parse_spec("claude=work@x.at,p3").unwrap();
        assert_eq!(ids(backend_candidates_under(&policy, profiles.clone(), None)), ["p1", "p3"]);
        assert_eq!(ids(backend_candidates_under(&policy, profiles.clone(), Some("p2"))), ["p1", "p2", "p3"]);
        let mut codex_only = runner_core::backends::AgentPolicy::default();
        codex_only.parse_spec("codex=c1").unwrap();
        assert_eq!(ids(backend_candidates_under(&codex_only, profiles, None)), ["p1", "p2", "p3"]);
    }

    /// #EXP-2593: a walled run of a team moves only onto its team's
    /// rotation accounts, however much room another login has; with none
    /// of them free it waits for its reset.
    #[test]
    fn a_wall_rotation_keeps_to_the_team_allowlist() {
        let profiles = vec![profile("p1", 100, 10), profile("p2", 0, 0), profile("p3", 40, 40)];
        let mut run = walled("p1", "session", true);
        run.allowed = vec!["P3@example.com".to_string()];
        match RotationTracker::new().decide(&run, &profiles, NOW) {
            Decision::Switch { target, .. } => assert_eq!(target, "p3", "never p2: the team excluded it"),
            other => panic!("expected a switch to p3, got {other:?}"),
        }
        run.allowed = vec!["nobody@example.com".to_string()];
        assert!(matches!(RotationTracker::new().decide(&run, &profiles, NOW), Decision::Wait { .. }));
        // The list comes once per team; unknown = any login.
        let runs = vec![
            WalledRun { team_id: "t1".into(), ..walled("p1", "session", true) },
            WalledRun { team_id: "t1".into(), session_id: "s2".into(), ..walled("p1", "session", true) },
            WalledRun { team_id: "t2".into(), session_id: "s3".into(), ..walled("p1", "session", true) },
        ];
        let calls = std::cell::Cell::new(0);
        let filled = with_team_allowlists(&runs, |team| {
            calls.set(calls.get() + 1);
            (team == "t1").then(|| vec!["p3@example.com".to_string()])
        });
        assert_eq!(calls.get(), 2);
        assert_eq!(filled[1].allowed, vec!["p3@example.com".to_string()]);
        assert!(filled[2].allowed.is_empty());
    }

    /// #EXP-2593: the team allowlist rule, replayed from the fixture.
    #[test]
    fn rotation_candidates_replay_the_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../packages/domain-contract/fixtures/agent-settings.json"
        ))
        .unwrap();
        let cases = fixture["rotationAccounts"]["candidateCases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let profiles: Vec<ProfileUsage> = case["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| {
                    let (id, name) = entry.as_str().unwrap().split_once(':').unwrap();
                    ProfileUsage { name: name.to_string(), ..profile(id, 0, 0) }
                })
                .collect();
            let allowed: Vec<String> =
                case["allowed"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
            let got: Vec<String> = rotation_candidates(profiles, &allowed, case["own"].as_str())
                .into_iter()
                .map(|p| p.profile_id)
                .collect();
            let expected: Vec<String> =
                case["expected"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
            assert_eq!(got, expected, "{}", case["name"]);
        }
    }

    fn profile(id: &str, session: u8, weekly: u8) -> ProfileUsage {
        ProfileUsage {
            profile_id: id.to_string(),
            agent: CodingAgent::Claude,
            signed_in: true,
            health: Health::Ok,
            windows: UsageWindows {
                session: Some(Window {
                    percent: session,
                    resets_at: Some(NOW + 3_600_000),
                }),
                weekly: Some(Window {
                    percent: weekly,
                    resets_at: Some(NOW + 86_400_000),
                }),
                model: BTreeMap::new(),
            },
            name: format!("{id}@example.com"),
        }
    }

    fn walled(account: &str, window: &str, idle: bool) -> WalledRun {
        WalledRun {
            session_id: "s1".to_string(),
            chain_key: "/tmp/wt".to_string(),
            agent: CodingAgent::Claude,
            account: account.to_string(),
            model: None,
            window: window.to_string(),
            resets_at_ms: Some(NOW + 3_600_000),
            idle,
            unrecorded: false,
            team_id: String::new(),
            allowed: Vec::new(),
        }
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("exp-rotation-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn settings(auto_rotate: bool) -> crate::settings::Settings {
        crate::settings::Settings {
            auto_rotate_accounts: auto_rotate,
            ..crate::settings::Settings::default()
        }
    }

    #[test]
    fn start_picks_the_profile_with_the_most_headroom() {
        // (profiles, expected): lowest session first, weekly breaks a tie,
        // unhealthy and spent-until-reset profiles are skipped.
        let mut unhealthy = profile("c", 0, 0);
        unhealthy.health = Health::NeedsRelogin;
        let table: Vec<(Vec<ProfileUsage>, Option<&str>)> = vec![
            (vec![profile("a", 80, 10), profile("b", 20, 90)], Some("b")),
            (vec![profile("a", 20, 50), profile("b", 20, 10)], Some("b")),
            (vec![profile("a", 60, 10), unhealthy], Some("a")),
            (vec![profile("a", 100, 10)], None),
            (Vec::new(), None),
        ];
        for (profiles, expected) in table {
            assert_eq!(
                pick_start_account(&profiles, CodingAgent::Claude, None, NOW).as_deref(),
                expected
            );
        }
    }

    #[test]
    fn a_passed_reset_reopens_a_spent_window() {
        let mut spent = profile("a", 100, 10);
        spent.windows.session.as_mut().unwrap().resets_at = Some(NOW - 1);
        assert_eq!(
            pick_start_account(&[spent], CodingAgent::Claude, None, NOW).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn live_runs_send_the_next_unpinned_start_to_the_idle_login() {
        let live = |pairs: &[(&str, u32)]| -> BTreeMap<String, u32> {
            pairs.iter().map(|(id, runs)| (id.to_string(), *runs)).collect()
        };
        // `None` = an unpinned launch starting from the home login.
        let pick = |profiles: Vec<ProfileUsage>, live: &BTreeMap<String, u32>, account: Option<&str>| {
            let weighed = weigh_live_runs(profiles, live, NOW);
            start_pick_from(
                &weighed,
                true,
                CodingAgent::Claude,
                None,
                Some(account.unwrap_or("home")),
                account.is_some(),
                NOW,
            )
            .map(|pick| pick.to)
        };
        // Equal cached usage, one run live on the home login: the next
        // unpinned start goes to the other one.
        let both = || vec![profile("home", 40, 10), profile("work", 45, 10)];
        assert_eq!(pick(both(), &live(&[]), None), None);
        assert_eq!(pick(both(), &live(&[("home", 1)]), None).as_deref(), Some("work"));
        // ...and stays put once both carry one.
        assert_eq!(pick(both(), &live(&[("home", 1), ("work", 1)]), None), None);
        // A pinned launch keeps its busy login: busy is never walled.
        assert_eq!(pick(both(), &live(&[("work", 9)]), Some("work")), None);
        // A lone login takes every run, however many it carries.
        let alone = weigh_live_runs(vec![profile("home", 40, 10)], &live(&[("home", 20)]), NOW);
        assert_eq!(alone[0].windows.session.as_ref().unwrap().percent, 99);
        assert_eq!(
            pick_start_account(&alone, CodingAgent::Claude, None, NOW).as_deref(),
            Some("home")
        );
        // A walled login stays walled, and a passed reset counts from zero.
        let mut spent = profile("home", 100, 10);
        let kept = weigh_live_runs(vec![spent.clone()], &live(&[("home", 1)]), NOW);
        assert_eq!(kept[0].windows.session.as_ref().unwrap().percent, 100);
        spent.windows.session.as_mut().unwrap().resets_at = Some(NOW - 1);
        let reopened = weigh_live_runs(vec![spent], &live(&[("home", 2)]), NOW);
        assert_eq!(reopened[0].windows.session.as_ref().unwrap().effective_percent(NOW), 20);
    }

    #[test]
    fn the_model_window_counts_for_the_run_that_needs_it() {
        let mut a = profile("a", 10, 10);
        a.windows.model.insert(
            "fable".to_string(),
            Window { percent: 100, resets_at: Some(NOW + 1000) },
        );
        let b = profile("b", 30, 30);
        // A fable run skips a; an opus run keeps a (most headroom).
        assert_eq!(
            pick_start_account(&[a.clone(), b.clone()], CodingAgent::Claude, Some("fable"), NOW)
                .as_deref(),
            Some("b")
        );
        assert_eq!(
            pick_start_account(&[a, b], CodingAgent::Claude, Some("opus"), NOW).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn codex_never_rotates() {
        let mut codex = profile("a", 0, 0);
        codex.agent = CodingAgent::Codex;
        assert_eq!(pick_start_account(&[codex.clone()], CodingAgent::Codex, None, NOW), None);
        let mut other = codex.clone();
        other.profile_id = "b".to_string();
        assert_eq!(
            pick_rotation_target(
                "a",
                CodingAgent::Codex,
                &[codex, other],
                "session",
                None,
                &RotationGuard { cap: 3, ..Default::default() },
                NOW
            ),
            None
        );
    }

    #[test]
    fn rotation_respects_the_guard_and_the_same_window() {
        let profiles = vec![
            profile("a", 100, 10),
            profile("b", 100, 10),
            profile("c", 5, 5),
        ];
        let open = RotationGuard {
            cooldown_until: None,
            rotations_this_wall: 0,
            cap: 3,
        };
        let pick = |current: &str, profiles: &[ProfileUsage], window: &str, guard: &RotationGuard| {
            pick_rotation_target(current, CodingAgent::Claude, profiles, window, None, guard, NOW)
        };
        // Into the one profile that did NOT hit the session window.
        assert_eq!(pick("a", &profiles, "session", &open).as_deref(), Some("c"));
        // A candidate spent on ANOTHER window is no target either: the
        // replay would wall it at once and the next probe would hop back.
        assert_eq!(
            pick("a", &[profile("a", 100, 10), profile("b", 10, 100)], "session", &open),
            None
        );
        // Cooling down, or at the cap: stay.
        let cooling = RotationGuard {
            cooldown_until: Some(NOW + 1),
            ..open.clone()
        };
        assert_eq!(pick("a", &profiles, "session", &cooling), None);
        let capped = RotationGuard {
            rotations_this_wall: 3,
            ..open
        };
        assert_eq!(pick("a", &profiles, "session", &capped), None);
    }

    #[test]
    fn rotation_weighs_the_hit_window_first() {
        // b has the lower 5h number but the weekly wall is what was hit:
        // c's weekly headroom wins.
        let profiles = vec![profile("a", 10, 100), profile("b", 5, 60), profile("c", 40, 10)];
        let open = RotationGuard { cap: 3, ..Default::default() };
        let pick = |current: &str, profiles: &[ProfileUsage], window: &str, model: Option<&str>| {
            pick_rotation_target(current, CodingAgent::Claude, profiles, window, model, &open, NOW)
        };
        assert_eq!(pick("a", &profiles, "weekly", None).as_deref(), Some("c"));
        // A `model` wall: the candidate's WORST model window must be open.
        let mut d = profile("d", 0, 0);
        d.windows.model.insert("fable".into(), Window { percent: 100, resets_at: Some(NOW + 1) });
        let mut e = profile("e", 50, 50);
        e.windows.model.insert("fable".into(), Window { percent: 20, resets_at: Some(NOW + 1) });
        assert_eq!(
            pick("a", &[profile("a", 0, 0), d.clone(), e.clone()], "model", None).as_deref(),
            Some("e")
        );
        // The run's OWN model window counts on a session wall too: a fable
        // run skips a candidate whose fable window is spent.
        let mut f = profile("f", 30, 30);
        f.windows.model.insert("fable".into(), Window { percent: 100, resets_at: Some(NOW + 1) });
        assert_eq!(
            pick("a", &[profile("a", 100, 0), f.clone(), e.clone()], "session", Some("fable")).as_deref(),
            Some("e")
        );
        assert_eq!(
            pick("a", &[profile("a", 100, 0), f], "session", Some("opus")).as_deref(),
            Some("f")
        );
    }

    /// EXP-1532 (#FEED-181): a RUNNING session whose login signed out (its
    /// turn failed "Not logged in") moves to the next healthy login with
    /// headroom through the same tracker, and says so.
    #[test]
    fn a_signed_out_run_rotates_to_a_working_login() {
        let mut a = profile("a", 0, 0);
        a.signed_in = false;
        a.health = Health::SignedOut;
        let spent = profile("spent", 0, 100);
        let b = profile("b", 50, 50);
        let mut tracker = RotationTracker::new();
        let mut run = walled("a", SIGNED_OUT_WINDOW, true);
        run.resets_at_ms = None;
        match tracker.decide(&run, &[a, spent, b], NOW) {
            Decision::Switch { target, prompt, .. } => {
                assert_eq!(target, "b");
                assert_eq!(
                    prompt,
                    "Exponential moved this session from a@example.com to b@example.com: the login was signed out on this device."
                );
            }
            other => panic!("expected a switch, got {other:?}"),
        }
        assert!(rotation_wall(SIGNED_OUT_KIND) && rotation_wall("rate_limit") && !rotation_wall("stuck"));
    }

    /// EXP-1532 (#FEED-181): a launch PINNED to a signed-out or dead login
    /// moves to a working one — with rotation on or off — and says why; a
    /// login nobody probed yet (`unknown`) is not known broken and stays.
    #[test]
    fn start_pick_moves_a_pinned_launch_off_a_broken_login() {
        let mut out = profile("out", 0, 0);
        out.signed_in = false;
        out.health = Health::SignedOut;
        let mut dead = profile("dead", 0, 0);
        dead.health = Health::NeedsRelogin;
        let ok = profile("ok", 40, 40);
        for auto_rotate in [true, false] {
            for broken in ["out", "dead"] {
                let profiles = vec![out.clone(), dead.clone(), ok.clone()];
                let pick = start_pick(&profiles, auto_rotate, CodingAgent::Claude, None, Some(broken), NOW)
                    .expect("a broken pin moves");
                assert_eq!(pick.to, "ok");
                assert_eq!(pick.message, format!("Starting on ok@example.com — {broken}@example.com is signed out"));
            }
        }
        let mut unknown = profile("fresh", 0, 0);
        unknown.health = Health::Unknown;
        let profiles = vec![unknown, ok.clone()];
        assert_eq!(start_pick(&profiles, true, CodingAgent::Claude, None, Some("fresh"), NOW), None);
        assert_eq!(start_pick(&profiles, false, CodingAgent::Claude, None, Some("fresh"), NOW), None);
        // Nowhere to go: the launch keeps its account and the gate says why.
        let profiles = vec![out.clone()];
        assert_eq!(start_pick(&profiles, true, CodingAgent::Claude, None, Some("out"), NOW), None);
    }

    #[test]
    fn start_pick_keeps_the_launch_account_on_a_tie_and_says_why_it_moved() {
        let profiles = vec![profile("home", 20, 10), profile("b", 20, 10)];
        assert_eq!(start_pick_from(&profiles, true, CodingAgent::Claude, None, Some("home"), false, NOW), None);
        // Off, or codex: nothing.
        assert_eq!(start_pick_from(&profiles, false, CodingAgent::Claude, None, Some("home"), false, NOW), None);
        assert_eq!(start_pick_from(&profiles, true, CodingAgent::Codex, None, Some("home"), false, NOW), None);
        // The default is walled: move, and say so.
        let walled = vec![profile("home", 100, 10), profile("b", 20, 10)];
        let pick = start_pick_from(&walled, true, CodingAgent::Claude, None, Some("home"), false, NOW).unwrap();
        assert_eq!(pick.from, "home");
        assert_eq!(pick.to, "b");
        // Named by email.
        assert!(pick.run_note().starts_with("Note: Exponential moved this session to another account before it started — Starting on b@example.com"), "{}", pick.run_note());
        assert!(pick.message.starts_with("Starting on b@example.com — home@example.com hit its 5h limit"), "{}", pick.message);
        // Less headroom, not walled, UNPINNED: move too (most headroom).
        let less = vec![profile("home", 60, 10), profile("b", 20, 10)];
        let pick = start_pick_from(&less, true, CodingAgent::Claude, None, Some("home"), false, NOW).unwrap();
        assert!(pick.message.ends_with("has less headroom"), "{}", pick.message);
        // Applied: the account becomes the pick's id.
        let mut account = Some("b".to_string());
        let back = vec![profile("b", 100, 10), profile("home", 5, 5)];
        let pick = apply_start_pick(&mut account, true, &back, true, CodingAgent::Claude, None, NOW).unwrap();
        assert_eq!(pick.to, "home");
        assert_eq!(account.as_deref(), Some("home"));
    }

    /// EXP-1669 (2026-11-03, the macbook): the device's ACTIVE login sat at
    /// 100 % weekly with two siblings at 40 % and 33 %, and the launch kept
    /// it. A walled launch login moves to the most headroom pinned or not
    /// (the composer's pick, the device default, the last used login),
    /// rotation toggle on or off, and to a sibling whose health was never
    /// judged when no healthy one has room. Nowhere open = it stays.
    #[test]
    fn a_walled_active_login_moves_whatever_the_pin_or_the_toggle() {
        let weekly = |id: &str, percent: u8| ProfileUsage {
            windows: UsageWindows {
                session: None,
                weekly: Some(Window { percent, resets_at: Some(NOW + 86_400_000) }),
                model: BTreeMap::new(),
            },
            ..profile(id, 0, 0)
        };
        let profiles = vec![weekly("b4bc56c4", 100), weekly("15afe98b", 40), weekly("098c5a75", 33)];
        for auto_rotate in [true, false] {
            for named in [true, false] {
                let mut account = Some("b4bc56c4".to_string());
                let pick = apply_start_pick(&mut account, named, &profiles, auto_rotate, CodingAgent::Claude, None, NOW)
                    .unwrap_or_else(|| panic!("walled launch kept (named {named}, rotate {auto_rotate})"));
                assert_eq!(account.as_deref(), Some("098c5a75"));
                assert_eq!((pick.from.as_str(), pick.to.as_str()), ("b4bc56c4", "098c5a75"));
                assert!(
                    pick.message.starts_with("Starting on 098c5a75@example.com — b4bc56c4@example.com hit its weekly limit"),
                    "{}",
                    pick.message
                );
            }
        }
        // The siblings never had their health judged: still better than a wall.
        let unjudged: Vec<ProfileUsage> = profiles
            .iter()
            .cloned()
            .map(|mut profile| {
                if profile.profile_id != "b4bc56c4" {
                    profile.health = Health::Unknown;
                }
                profile
            })
            .collect();
        let pick = start_pick(&unjudged, true, CodingAgent::Claude, None, Some("b4bc56c4"), NOW).expect("moved");
        assert_eq!(pick.to, "098c5a75");
        // A provably broken sibling is never the way out.
        let mut broken = unjudged.clone();
        for profile in broken.iter_mut().filter(|profile| profile.profile_id != "b4bc56c4") {
            profile.health = Health::NeedsRelogin;
        }
        assert_eq!(start_pick(&broken, true, CodingAgent::Claude, None, Some("b4bc56c4"), NOW), None);
        // Every login walled: the launch keeps its own (its wall says why).
        let all = vec![weekly("b4bc56c4", 100), weekly("15afe98b", 100)];
        assert_eq!(start_pick(&all, false, CodingAgent::Claude, None, Some("b4bc56c4"), NOW), None);
        // An OPEN login with the toggle off stays put, as before.
        assert_eq!(start_pick(&profiles, false, CodingAgent::Claude, None, Some("15afe98b"), NOW), None);
    }

    /// EXP-1107 (owner decision): a launch that NAMES its account keeps it
    /// on "less headroom" — only a walled pin moves; an unpinned launch
    /// still goes to the most headroom.
    #[test]
    fn a_pinned_account_moves_only_when_walled() {
        let profiles = vec![profile("home", 5, 5), profile("work", 90, 10)];
        // Pinned, open, far less headroom: kept, nothing rewritten.
        assert_eq!(start_pick(&profiles, true, CodingAgent::Claude, None, Some("work"), NOW), None);
        let mut account = Some("work".to_string());
        assert_eq!(apply_start_pick(&mut account, true, &profiles, true, CodingAgent::Claude, None, NOW), None);
        assert_eq!(account.as_deref(), Some("work"));
        // The SAME profile unpinned goes to the most headroom.
        let pick = apply_start_pick(&mut account, false, &profiles, true, CodingAgent::Claude, None, NOW).unwrap();
        assert_eq!(pick.to, "home");
        assert_eq!(account.as_deref(), Some("home"));
        // Pinned and walled on the 5h window: moved, and said why.
        let walled = vec![profile("home", 5, 5), profile("work", 100, 10)];
        let pick = start_pick(&walled, true, CodingAgent::Claude, None, Some("work"), NOW).unwrap();
        assert_eq!(pick.to, "home");
        assert!(pick.message.contains("work@example.com hit its 5h limit"), "{}", pick.message);
        // Walled on the MODEL window the run needs: moved; another model's
        // run keeps the pin.
        let mut fable_spent = profile("work", 10, 10);
        fable_spent
            .windows
            .model
            .insert("fable".into(), Window { percent: 100, resets_at: Some(NOW + 1000) });
        let model_walled = vec![profile("home", 50, 50), fable_spent];
        assert_eq!(
            start_pick(&model_walled, true, CodingAgent::Claude, Some("fable"), Some("work"), NOW)
                .map(|pick| pick.to)
                .as_deref(),
            Some("home")
        );
        assert_eq!(start_pick(&model_walled, true, CodingAgent::Claude, Some("opus"), Some("work"), NOW), None);
        // Unpinned: most headroom, as before.
        let unpinned = vec![profile("home", 90, 10), profile("work", 5, 5)];
        let pick = start_pick_from(&unpinned, true, CodingAgent::Claude, None, Some("home"), false, NOW).unwrap();
        assert_eq!(pick.to, "work");
        // The retired `system` is an unpinned slot.
        assert_eq!(start_pick(&unpinned, true, CodingAgent::Claude, None, Some("system"), NOW), None);
    }

    fn walled_on(chain: &str, account: &str) -> WalledRun {
        WalledRun {
            session_id: format!("s-{chain}"),
            chain_key: chain.to_string(),
            ..walled(account, "session", true)
        }
    }

    /// EXP-1107: two walled chains of one login cost ONE forced read, and
    /// the batch sends them to two DIFFERENT logins with headroom.
    #[test]
    fn walled_runs_of_one_agent_share_one_probe_and_spread_over_targets() {
        let tracker = RotationTracker::new();
        let mut codex = walled_on("/tmp/codex", "a");
        codex.agent = CodingAgent::Codex;
        let plan = tracker.plan_beat(
            vec![
                walled_on("/tmp/wt-2", "a"),
                walled_on("/tmp/wt-1", "a"),
                walled_on("/tmp/wt-1", "a"),
                codex,
            ],
            true,
            NOW,
        );
        assert_eq!(plan.probes.len(), 1, "one probe for the agent, not one per run");
        let batch = &plan.probes[0];
        assert_eq!(batch.agent, CodingAgent::Claude);
        let chains: Vec<&str> = batch.runs.iter().map(|run| run.chain_key.as_str()).collect();
        assert_eq!(chains, ["/tmp/wt-1", "/tmp/wt-2"], "distinct chains, in chain order");
        assert_eq!(plan.holds.len(), 1);
        assert_eq!(plan.holds[0].1, Hold::AgentNeverRotates);

        // The host claims the agent once; a second beat while it is in
        // flight spawns nothing.
        let mut inflight = InflightProbes::new();
        assert!(inflight.claim(batch));
        assert!(!inflight.claim(batch));
        assert!(inflight.busy(CodingAgent::Claude));
        assert_eq!(inflight.chains(), ["/tmp/wt-1", "/tmp/wt-2"]);

        // Decided off the ONE read under one lock: b has the most headroom,
        // c the next — the second run does not pile onto b.
        let probes = std::cell::Cell::new(0);
        let probe = |_agent: CodingAgent| {
            probes.set(probes.get() + 1);
            vec![profile("a", 100, 10), profile("b", 10, 10), profile("c", 30, 10)]
        };
        let mut tracker = tracker;
        let profiles = probe(batch.agent);
        let decisions = tracker.decide_batch(&batch.runs, &profiles, NOW);
        assert_eq!(probes.get(), 1);
        let targets: Vec<&str> = decisions
            .iter()
            .map(|decision| match decision {
                Decision::Switch { target, .. } => target.as_str(),
                Decision::Wait { .. } => panic!("expected switches: {decision:?}"),
            })
            .collect();
        assert_eq!(targets, ["b", "c"]);
        inflight.release(CodingAgent::Claude);
        assert!(!inflight.busy(CodingAgent::Claude));
        assert!(inflight.chains().is_empty());

        // The shared set's claim is a drop guard: a probe thread that
        // panics still releases its agent.
        let shared = Arc::new(Mutex::new(InflightProbes::new()));
        let claim = InflightProbes::claim_guarded(&shared, batch).expect("claimed");
        assert!(InflightProbes::claim_guarded(&shared, batch).is_none());
        let panicked = std::thread::spawn(move || {
            let _claim = claim;
            panic!("probe blew up");
        })
        .join();
        assert!(panicked.is_err());
        assert!(!shared.lock().unwrap_or_else(|p| p.into_inner()).busy(CodingAgent::Claude));
        assert!(InflightProbes::claim_guarded(&shared, batch).is_some());

        // Only ONE login with headroom: both runs share it rather than one
        // idling beside it (documented on `pick_rotation_target_spread`).
        let mut tracker = RotationTracker::new();
        let one = vec![profile("a", 100, 10), profile("b", 10, 10), profile("c", 100, 10)];
        let decisions = tracker.decide_batch(&batch.runs, &one, NOW);
        assert!(decisions
            .iter()
            .all(|decision| matches!(decision, Decision::Switch { target, .. } if target == "b")));
    }

    /// EXP-1107: a switch the host could not make is undone — no cap spent,
    /// no 10-minute cooldown — and retried after the short spacing.
    #[test]
    fn a_refused_switch_is_undone_and_retried_soon() {
        let mut tracker = RotationTracker::new();
        let run = walled("a", "session", true);
        let profiles = vec![profile("a", 100, 10), profile("b", 10, 10)];
        assert!(matches!(tracker.decide(&run, &profiles, NOW), Decision::Switch { .. }));
        assert_eq!(tracker.guard(&run.chain_key, NOW).rotations_this_wall, 1);
        tracker.undo_switch(&run.chain_key, NOW, NOW + 5);
        let guard = tracker.guard(&run.chain_key, NOW + 6);
        assert_eq!(guard.rotations_this_wall, 0, "the refused switch spends no cap");
        assert_eq!(guard.cooldown_until, None, "…and starts no cooldown");
        assert_eq!(
            tracker.step(&run, true, NOW + 6),
            Step::Hold(Hold::RetryingSwitch { until_ms: NOW + 5 + SWITCH_RETRY_MS })
        );
        assert_eq!(tracker.step(&run, true, NOW + 5 + SWITCH_RETRY_MS), Step::Probe);
        // A switch that then goes through clears the retry park and counts.
        let later = NOW + 5 + SWITCH_RETRY_MS;
        assert!(matches!(tracker.decide(&run, &profiles, later), Decision::Switch { .. }));
        assert_eq!(tracker.guard(&run.chain_key, later).rotations_this_wall, 1);
        assert!(matches!(tracker.step(&run, true, later + 1), Step::Hold(Hold::CoolingDown { .. })));
        // Undo removes only the rotation it names: an older one still counts.
        tracker.undo_switch(&run.chain_key, NOW, later + 2);
        assert_eq!(tracker.guard(&run.chain_key, later + 2).rotations_this_wall, 1);
        // The undo survives a restart like the count did.
        let dir = temp_dir("undo");
        let mut persisted = RotationTracker::new();
        assert!(matches!(persisted.decide(&run, &profiles, NOW), Decision::Switch { .. }));
        persisted.save(&dir, NOW);
        persisted.undo_switch(&run.chain_key, NOW, NOW + 1);
        persisted.save(&dir, NOW + 1);
        let restarted = RotationTracker::load(&dir, NOW + 2);
        assert_eq!(restarted.guard(&run.chain_key, NOW + 2).rotations_this_wall, 0);
        assert!(matches!(restarted.step(&run, true, NOW + 2), Step::Hold(Hold::RetryingSwitch { .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tracker_holds_probes_and_counts_rotations_per_chain() {
        let mut tracker = RotationTracker::new();
        let run = walled("a", "session", true);
        assert_eq!(tracker.step(&run, false, NOW), Step::Hold(Hold::Off));
        assert_eq!(
            tracker.step(&walled("a", "session", false), true, NOW),
            Step::Hold(Hold::MidTurn)
        );
        let mut codex = run.clone();
        codex.agent = CodingAgent::Codex;
        assert_eq!(tracker.step(&codex, true, NOW), Step::Hold(Hold::AgentNeverRotates));
        assert_eq!(tracker.step(&run, true, NOW), Step::Probe);

        let profiles = vec![profile("a", 100, 10), profile("b", 10, 10)];
        let Decision::Switch { target, prompt, .. } = tracker.decide(&run, &profiles, NOW) else {
            panic!("expected a switch");
        };
        assert_eq!(target, "b");
        // The run's own note names the logins.
        assert!(prompt.starts_with("Exponential moved this session from a@example.com to b@example.com: the 5h window hit its limit"), "{prompt}");
        // The chain keeps its state while its run is momentarily absent (the
        // switch ended the row, the resume has not registered yet) — only a
        // chain unseen past the grace is forgotten.
        tracker.retain_chains(&[], NOW + 1);
        assert!(matches!(
            tracker.step(&run, true, NOW + 2),
            Step::Hold(Hold::CoolingDown { .. })
        ), "a beat with no live run on the chain keeps the cooldown");
        tracker.retain_chains(&[run.chain_key.clone()], NOW + 3);
        let mut lost = tracker.clone();
        lost.retain_chains(&[], NOW + 3 + CHAIN_GRACE_MS + 1);
        assert_eq!(lost.step(&run, true, NOW + 4 + CHAIN_GRACE_MS), Step::Probe);
        // The chain cools down, then counts toward the cap.
        assert!(matches!(
            tracker.step(&run, true, NOW + 1),
            Step::Hold(Hold::CoolingDown { .. })
        ));
        let later = NOW + ROTATION_COOLDOWN_MS;
        assert_eq!(tracker.step(&run, true, later), Step::Probe);
        for i in 1..ROTATIONS_PER_WALL as i64 {
            let at = NOW + i * ROTATION_COOLDOWN_MS;
            assert!(matches!(tracker.decide(&run, &profiles, at), Decision::Switch { .. }));
        }
        let at = NOW + ROTATIONS_PER_WALL as i64 * ROTATION_COOLDOWN_MS;
        assert_eq!(tracker.step(&run, true, at), Step::Hold(Hold::Capped));
        // Past the cap window the chain rotates again.
        assert_eq!(tracker.step(&run, true, NOW + ROTATION_WINDOW_MS + 1), Step::Probe);
        // Another chain is untouched.
        let mut other = run.clone();
        other.chain_key = "/tmp/other".to_string();
        assert_eq!(tracker.step(&other, true, at), Step::Probe);
    }

    #[test]
    fn no_target_parks_the_chain_until_the_reset_or_the_retry_spacing() {
        let mut tracker = RotationTracker::new();
        let run = walled("a", "session", true);
        let spent = vec![profile("a", 100, 10), profile("b", 100, 10)];
        let Decision::Wait { until_ms } = tracker.decide(&run, &spent, NOW) else {
            panic!("expected a wait");
        };
        // The wall resets in an hour; the retry spacing is shorter.
        assert_eq!(until_ms, NOW + NO_TARGET_RETRY_MS);
        assert_eq!(
            tracker.step(&run, true, NOW + 1),
            Step::Hold(Hold::WaitingForReset { until_ms })
        );
        assert_eq!(tracker.step(&run, true, until_ms), Step::Probe);
        // A different wall (the run moved windows) probes at once.
        assert_eq!(tracker.step(&walled("a", "weekly", true), true, NOW + 1), Step::Probe);
        // A sooner reset wins over the spacing.
        let mut soon = run.clone();
        soon.resets_at_ms = Some(NOW + 1000);
        let Decision::Wait { until_ms, .. } = tracker.decide(&soon, &spent, NOW) else {
            panic!("expected a wait");
        };
        assert_eq!(until_ms, NOW + 1000);
    }

    #[test]
    fn the_switch_line_never_names_a_profile_id() {
        // EXP-1281: the walled run's own login is missing from the probe.
        let mut tracker = RotationTracker::new();
        let run = walled("0a1b2c3d", "session", true);
        let mut b = profile("b", 10, 10);
        b.name = "b@acme.test".to_string();
        let Decision::Switch { prompt, target_name, .. } = tracker.decide(&run, &[b], NOW) else {
            panic!("expected a switch");
        };
        assert!(!prompt.contains("0a1b2c3d"), "{prompt}");
        assert!(prompt.starts_with("Exponential moved this session to b@acme.test:"), "{prompt}");
        assert_eq!(target_name, "b@acme.test");
        assert!(switch_prompt(Some("a@x"), None, "session", None).contains("from a@x to another account"));
    }

    #[test]
    fn the_messages_name_account_window_and_reset() {
        assert!(switch_prompt(Some("a@x"), Some("b@x"), "weekly", None).contains("the weekly window hit its limit"));
        assert!(until_suffix(Some(NOW)).contains("(resets "));
        assert_eq!(window_label("session"), "5h");
        assert_eq!(until_suffix(None), "");
    }

    /// A run with no record here is never rotated: the resume would have
    /// nothing to re-enter. It waits like codex.
    #[test]
    fn an_unrecorded_run_holds_for_the_reset() {
        let tracker = RotationTracker::new();
        let mut unrecorded = walled("a", "session", true);
        unrecorded.unrecorded = true;
        assert_eq!(tracker.step(&unrecorded, true, NOW), Step::Hold(Hold::NoRecord));
        // The hold ranks after the agent check and before the turn slot.
        unrecorded.idle = false;
        assert_eq!(tracker.step(&unrecorded, true, NOW), Step::Hold(Hold::NoRecord));
        assert_eq!(tracker.step(&walled("a", "session", true), true, NOW), Step::Probe);
    }

    /// EXP-1292: a repo-less (scratch) run rotates like any other — the
    /// switch suspends it and resumes it in the same dir. The beat walls
    /// it, probes it and switches it; the wall's `handled` agrees.
    #[test]
    fn a_scratch_run_rotates_like_any_other() {
        let mut tracker = RotationTracker::new();
        let scratch = walled("a", "session", true);
        assert!(!scratch.unrecorded);
        assert_eq!(tracker.step(&scratch, true, NOW), Step::Probe);
        let profiles = vec![profile("a", 100, 10), profile("b", 10, 10)];
        assert!(matches!(tracker.decide(&scratch, &profiles, NOW), Decision::Switch { .. }));
        assert!(wall_handled_by(CodingAgent::Claude, &settings(true), &profiles));
    }

    /// `handled` mutes the owner's wall push, so it is true only when this
    /// device can actually move the run: two or more eligible claude logins.
    #[test]
    fn a_wall_is_handled_only_with_two_eligible_logins() {
        let two = vec![profile("a", 100, 10), profile("b", 10, 10)];
        assert!(wall_handled_by(CodingAgent::Claude, &settings(true), &two));
        assert!(!wall_handled_by(CodingAgent::Claude, &settings(false), &two));
        assert!(!wall_handled_by(CodingAgent::Codex, &settings(true), &two));
        // One login, or a second one that is signed out or unhealthy: the
        // owner hears about the wall (EXP-980).
        assert!(!wall_handled_by(CodingAgent::Claude, &settings(true), &two[..1]));
        let mut signed_out = profile("b", 10, 10);
        signed_out.signed_in = false;
        assert!(!wall_handled_by(CodingAgent::Claude, &settings(true), &[profile("a", 100, 10), signed_out]));
        let mut unhealthy = profile("b", 10, 10);
        unhealthy.health = Health::NeedsRelogin;
        assert!(!wall_handled_by(CodingAgent::Claude, &settings(true), &[profile("a", 100, 10), unhealthy]));
        // A spent second login still counts: the cap and the cooldown, not
        // the wall push, decide what happens next.
        assert!(wall_handled_by(CodingAgent::Claude, &settings(true), &[profile("a", 100, 10), profile("b", 100, 100)]));
        assert!(!wall_handled_by(CodingAgent::Claude, &settings(true), &[]));
    }

    /// The cap and the cooldown survive a host restart: the chains are
    /// written after every decision and read back, pruned to the 5h window.
    #[test]
    fn the_chains_survive_a_restart_and_age_out_of_the_window() {
        let dir = temp_dir("persist");
        let run = walled("a", "session", true);
        let profiles = vec![profile("a", 100, 10), profile("b", 10, 10)];
        let mut tracker = RotationTracker::load(&dir, NOW);
        assert!(tracker.chains.is_empty(), "no file yet reads empty");
        assert!(matches!(tracker.decide(&run, &profiles, NOW), Decision::Switch { .. }));
        tracker.save(&dir, NOW);
        assert!(dir.join(STORE_FILE).is_file());
        // A fresh host: still cooling down.
        let restarted = RotationTracker::load(&dir, NOW + 1);
        assert!(matches!(
            restarted.step(&run, true, NOW + 1),
            Step::Hold(Hold::CoolingDown { .. })
        ));
        assert_eq!(restarted.guard(&run.chain_key, NOW + 1).rotations_this_wall, 1);
        // Another host's chain in the same file is kept by a save.
        let mut other = RotationTracker::new();
        let mut elsewhere = run.clone();
        elsewhere.chain_key = "/tmp/other".to_string();
        assert!(matches!(other.decide(&elsewhere, &profiles, NOW + 2), Decision::Switch { .. }));
        other.save(&dir, NOW + 2);
        let both = RotationTracker::load(&dir, NOW + 3);
        assert_eq!(both.chains.len(), 2);
        // Past the window nothing counts any more, and the file shrinks.
        let later = NOW + 3 + ROTATION_WINDOW_MS;
        let aged = RotationTracker::load(&dir, later);
        assert!(aged.chains.is_empty());
        aged.save(&dir, later);
        assert!(read_stored(&dir).chains.is_empty());
        // A corrupt file reads empty rather than failing the beat.
        std::fs::write(dir.join(STORE_FILE), "{not json").unwrap();
        assert!(RotationTracker::load(&dir, NOW).chains.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
