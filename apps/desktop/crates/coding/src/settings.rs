//! Coding-side settings (masterplan-v3 §7.7, DC-3) — the launcher knobs:
//!
//! | Setting            | Default              | Used by                      |
//! |--------------------|----------------------|------------------------------|
//! | Claude CLI path    | `claude`             | §7.1 step 7 spawn + doctor   |
//! | Repos root         | `~/Exponential/repos`| §7.1 step 3 worktree layout  |
//! | Branch prefix      | `exp/`               | `<prefix><IDENTIFIER>` branch|
//! | Claude model       | `opus`               | §7.1 step 7 `--model` argv   |
//!
//! Persisted to a small `settings.json` in the app data dir — **local,
//! per-install, never synced**. Saving merges into the existing JSON object
//! (unknown top-level keys from other subsystems are preserved), so this file
//! can be shared with future ui/steer settings without clobbering them.
//!
//! **There is deliberately NO personal-API-key field here**: the
//! `expu_` key is hidden state in the api crate's file token store; settings
//! render a status row + Regenerate, never a value (§7.2).

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::agent::{CodingAgent, CODEX_EFFORTS, CODEX_MODELS};

pub const DEFAULT_CLAUDE_PATH: &str = "claude";
pub const DEFAULT_CODEX_PATH: &str = "codex";
pub const DEFAULT_REPOS_ROOT: &str = "~/Exponential/repos";
pub const DEFAULT_BRANCH_PREFIX: &str = "exp/";
/// §7.7 default coding model — passed as `--model opus` on every spawn
/// (#EXP-1734: ONE default for every session, roots, team agents and
/// children alike). Explicit-always so the user's `claude` CLI default is
/// never silently consumed by coding sessions or E2E tests. `opus` is Claude
/// Code's FAMILY alias, resolved by the CLI to the newest Opus. Deliberately
/// an alias, never a pinned id: pinning would go stale at the next release
/// and churn the contract on four clients.
pub const DEFAULT_CLAUDE_MODEL: &str = domain::contract::DEVICE_AGENT_DEFAULTS_MODEL;
/// The fresh-install codex model, contract `deviceAgentDefaults.codexModel`.
pub const DEFAULT_CODEX_MODEL: &str = domain::contract::DEVICE_AGENT_DEFAULTS_CODEX_MODEL;
/// THE claude model vocabulary (contract `codingModel.values`) for EVERY
/// pick: the session model and computer use.
/// [`Settings::load`] normalizes anything else back to the field default.
pub const MODEL_ALIASES: &[&str] = domain::contract::CODING_MODEL_VALUES;
/// EXP-1236: the fast one, computer use is many short look-and-click turns
/// (contract `deviceComputerUseDefaults.model`).
pub const DEFAULT_COMPUTER_USE_MODEL: &str = domain::contract::DEVICE_COMPUTER_USE_DEFAULTS_MODEL;
/// The `--effort` levels the CLI accepts (blank = omit the flag) —
/// [`Settings::load`] normalizes anything else back to blank.
pub const EFFORT_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Default reasoning effort — EMPTY, meaning "omit --effort" (the CLI's own
/// default applies). Blank is a VALID value here (EXP-56).
pub const DEFAULT_CLAUDE_EFFORT: &str = "";

/// [`Settings::computer_use_display_id_pushed`] on disk.
const PUSHED_KEY: &str = "computerUseDisplayIdPushed";

/// The resolved coding settings. `repos_root` is stored in its raw
/// (possibly `~`-prefixed) form and tilde-expanded at use
/// ([`Settings::repos_root_path`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// The agent the Start-coding dialog preselects (EXP-201) — still
    /// overridable per launch. EXP-1158: the LAST USED agent — the launcher
    /// stamps it when a PERSON starts a run (`launcher::prepare`); the
    /// settings UI never writes it. Lenient on load: an unknown/hand-edited value
    /// degrades to Claude WITHOUT failing the whole settings parse (a typed
    /// enum error would silently reset every other setting).
    #[serde(deserialize_with = "lenient_agent")]
    pub default_agent: CodingAgent,
    /// Program name or absolute path of the Claude CLI (§7.7 — the doctor's
    /// target and the launcher's spawn program, used verbatim).
    pub claude_path: String,
    /// Program name or absolute path of the Codex CLI (EXP-201).
    pub codex_path: String,
    /// Raw repos-&-worktrees root; may start with `~`.
    pub repos_root: String,
    /// Prepended to the issue identifier for the coding branch (`exp/EXP-42`).
    pub branch_prefix: String,
    /// The Claude model, passed as `--model <value>` on every spawn (§7.7 —
    /// explicit-always). One of [`MODEL_ALIASES`]; `load` normalizes anything
    /// else to [`DEFAULT_CLAUDE_MODEL`].
    pub claude_model: String,
    /// Reasoning effort, passed as `--effort <value>` when non-blank. One of
    /// [`EFFORT_LEVELS`] or blank (= omit the flag); `load` normalizes
    /// anything else to blank.
    pub claude_effort: String,
    /// Codex model slug (`-m`), one of [`CODEX_MODELS`]; `load` normalizes
    /// blank/unknown to [`DEFAULT_CODEX_MODEL`] (no blank "CLI default").
    pub codex_model: String,
    /// Codex reasoning effort (`-c model_reasoning_effort=<v>`); one of
    /// [`CODEX_EFFORTS`] or blank (= omit).
    pub codex_effort: String,
    /// EXP-1005: let the host move an unattended run
    /// to another signed-in profile when its usage window is spent — ON by
    /// default, a missing key reads TRUE (the manual [`Default`], locked by a
    /// test). Claude-only: it rides `launch_defaults.agents.claude`.
    pub auto_rotate_accounts: bool,
    /// EXP-1196: whether runs on THIS machine get the computer-use MCP
    /// server (see the screen, click, type). OFF by default: the switch is
    /// the person's consent. Device-level, so it rides the TOP of
    /// `launch_defaults` (`computerUse`), not an agent's entry.
    pub computer_use: bool,
    /// EXP-1236: the model alias the run's screen-driving SUBAGENTS run on
    /// (the computer-use section tells the agent to delegate screen work to
    /// subagents on it). One of [`MODEL_ALIASES`], default
    /// [`DEFAULT_COMPUTER_USE_MODEL`]. Device-level like `computer_use`
    /// (`launch_defaults.computerUseModel`); claude-only in effect.
    pub computer_use_model: String,
    /// #EXP-2524: the genUI model runs on this device write views with
    /// (`launch_defaults.genuiModel`, `fixtures/genui-model.json`): a hosted
    /// alias or `local:<id>`; `None` = Off (no `generate_ui` tool, no prompt
    /// line). Device-level like `computer_use`.
    pub genui_model: Option<String>,
    /// #EXP-2524: `generate_ui`'s fallback (`launch_defaults.genuiFallback`):
    /// `off` or a hosted alias; `None` = the fixture's default (haiku).
    pub genui_fallback: Option<String>,
    /// NEW-59: the Work screen, the stable id of the display agents drive
    /// (`launch_defaults.computerUseDisplayId`, `fixtures/work-screen.json`;
    /// #FEED-161: an id, never the OS order); `None` = Auto. Device-level
    /// like `computer_use`; the computer hub reads it through
    /// [`crate::computer::set_work_display`].
    pub computer_use_display_id: Option<String>,
    /// #FEED-161 UPGRADE: this device pushed its `computerUseDisplayId` (or
    /// adopted a row carrying the key) at least once. Until then a row
    /// WITHOUT the key does not mean Auto: the local pick stays and is
    /// pushed on the converge ([`crate::remote_admin::display_push_pending`]).
    /// Local bookkeeping, never on the wire.
    pub computer_use_display_id_pushed: bool,
    /// #EXP-1919 SAME MONITOR: the `base@connector` form of the display
    /// last seen carrying `computer_use_display_id`, so the pick follows
    /// its monitor when a twin connects or goes
    /// ([`crate::remote_admin::upgrade_display_pick`]). Local bookkeeping,
    /// never on the wire.
    pub computer_use_display_seen: Option<String>,
    /// EXP-288: program name or absolute path of the shell new terminal tabs
    /// spawn (launched as a login shell on unix). Not a launcher knob — it
    /// lives here because this file is the app's ONE merge-preserving
    /// per-install store. `None`/blank = auto (the platform's
    /// `default_shell()` resolution in the terminal crate).
    pub terminal_shell: Option<String>,
    /// EXP-723: id of the newest `ui::changelog::LATEST` entry the user
    /// dismissed or opened — the rail's "What's new" card renders only while
    /// this differs from it (the desktop mirror of the web
    /// `changelog-seen.ts` per-device key). Per-DEVICE like every other key
    /// here, never synced. `None` = never seen anything.
    pub changelog_seen_id: Option<String>,
    /// #EXP-2976 (appearance.json): `light`, `dark` or `system`; `None` = the
    /// default (dark). Per-DEVICE, never synced; `domain::appearance` reads it.
    pub appearance: Option<String>,
    /// EXP-551: recently picked BASE emoji unicodes, most recent first (the
    /// picker's "Recent" section). Capped at 24 by the ui writer. Per-DEVICE
    /// like the rail state, never synced. (The EXP-551 `emojiSkinTone` key is
    /// retired — EXP-600 dropped skin tones — and merges through saves like
    /// any other unknown key.)
    pub emoji_recents: Vec<String>,
    /// EXP-367: whether this install has shown the first-run "Set up your
    /// tools" onboarding step. Per-DEVICE (the toolchain is local), so it
    /// lives here and not on the account; shown once on every fresh install
    /// and never again after Continue/"Set up later".
    pub tools_setup_seen: bool,
    /// EXP-638: whether THIS machine raises OS notifications when a synced
    /// `notifications` row lands. Per-DEVICE by design (a user-level column
    /// would fight across devices), so it lives here and never syncs; the
    /// server-side per-type prefs still decide which types may leave the
    /// app at all. ON by default — a fresh install toasts until switched off.
    pub os_notifications: bool,
}

/// Deserialize [`Settings::default_agent`] leniently: any non-string or
/// unknown value degrades to Claude instead of failing the WHOLE settings
/// parse (which would silently reset every other field to defaults).
fn lenient_agent<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<CodingAgent, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .and_then(CodingAgent::parse)
        .unwrap_or_default())
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_agent: CodingAgent::Claude,
            claude_path: DEFAULT_CLAUDE_PATH.to_string(),
            codex_path: DEFAULT_CODEX_PATH.to_string(),
            repos_root: DEFAULT_REPOS_ROOT.to_string(),
            branch_prefix: DEFAULT_BRANCH_PREFIX.to_string(),
            claude_model: DEFAULT_CLAUDE_MODEL.to_string(),
            claude_effort: DEFAULT_CLAUDE_EFFORT.to_string(),
            codex_model: DEFAULT_CODEX_MODEL.to_string(),
            codex_effort: String::new(),
            auto_rotate_accounts: true,
            computer_use: false,
            computer_use_model: DEFAULT_COMPUTER_USE_MODEL.to_string(),
            genui_model: None,
            genui_fallback: None,
            computer_use_display_id: None,
            computer_use_display_id_pushed: false,
            computer_use_display_seen: None,
            terminal_shell: None,
            changelog_seen_id: None,
            appearance: None,
            tools_setup_seen: false,
            emoji_recents: Vec::new(),
            os_notifications: true,
        }
    }
}

impl Settings {
    /// #EXP-2524: the two genUI keys as the contract's settings.
    pub fn genui_settings(&self) -> domain::genui_model::GenuiSettings {
        domain::genui_model::GenuiSettings { genui_model: self.genui_model.clone(), genui_fallback: self.genui_fallback.clone() }
    }

    /// Canonical settings file location: `{data_dir}/settings.json`
    /// (`data_dir` = [`api::default_data_dir`]).
    pub fn default_path(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    /// Load settings, tolerating a missing/corrupt file (→ defaults) and
    /// unknown keys (→ ignored, but see [`Settings::save`] which preserves
    /// them). Empty strings degrade to the field default and model/effort
    /// values normalize to the known alias sets, so a hand-edited file can
    /// never produce an unusable launcher or an argv the CLI rejects.
    pub fn load(path: &Path) -> Settings {
        let raw = fs::read_to_string(path).ok();
        let mut settings = raw
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Settings>(raw).ok())
            .unwrap_or_default();
        let defaults = Settings::default();
        if settings.claude_path.trim().is_empty() {
            settings.claude_path = defaults.claude_path;
        }
        if settings.codex_path.trim().is_empty() {
            settings.codex_path = defaults.codex_path;
        }
        if settings.repos_root.trim().is_empty() {
            settings.repos_root = defaults.repos_root;
        }
        if settings.branch_prefix.trim().is_empty() {
            settings.branch_prefix = defaults.branch_prefix;
        }
        // Every model is explicit: blank or unknown reads as the default.
        settings.claude_model = normalize_claude_model(&settings.claude_model, DEFAULT_CLAUDE_MODEL);
        settings.claude_effort = normalize_choice(&settings.claude_effort, &EFFORT_LEVELS, "");
        settings.codex_model =
            normalize_choice(&settings.codex_model, &CODEX_MODELS, DEFAULT_CODEX_MODEL);
        settings.codex_effort = normalize_choice(&settings.codex_effort, &CODEX_EFFORTS, "");
        settings.computer_use_model =
            normalize_claude_model(&settings.computer_use_model, DEFAULT_COMPUTER_USE_MODEL);
        // #EXP-2524: an unknown genUI model reads as Off, an unknown fallback
        // as the default (genui-model.json `clampCases`).
        // A retired `sonnet` reads as `opus` first.
        settings.genui_model = fold_retired_genui(settings.genui_model.take());
        settings.genui_fallback = fold_retired_genui(settings.genui_fallback.take());
        let genui = domain::genui_model::clamp(&settings.genui_settings());
        settings.genui_model = genui.genui_model;
        settings.genui_fallback = genui.genui_fallback;
        // #EXP-2302: the Models report's `active` ui model = this pick.
        genui_local::local::set_genui_model(settings.genui_model.as_deref());
        // A blank or overlong hand-edited display id reads as Auto.
        settings.computer_use_display_id = settings
            .computer_use_display_id
            .filter(|id| crate::remote_admin::valid_display_id(id));
        // Blank/whitespace shell degrades to None (= auto-detect).
        settings.terminal_shell = settings
            .terminal_shell
            .filter(|shell| !shell.trim().is_empty());
        // EXP-551: a hand-edited file must not produce an unbounded recents
        // list.
        settings.emoji_recents.truncate(24);
        settings
    }

    /// Persist, merging over any existing JSON object so top-level keys owned
    /// by other subsystems survive a coding-settings save.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.write_over_disk(path, None)
    }

    /// #AOS-1: persist only the fields this copy changed against `base`
    /// (the copy it was edited from), re-read under the lock: another
    /// writer's change to any other field (the daemon's settings pages,
    /// signed out the app never re-reads the file) survives a stale copy.
    pub fn save_changes(&self, base: &Settings, path: &Path) -> io::Result<()> {
        self.write_over_disk(path, Some(base))
    }

    fn write_over_disk(&self, path: &Path, base: Option<&Settings>) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let _guard = path.parent().map(api::settings_lock::locked);
        let mut root = fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| serde_json::Value::Object(Default::default()));
        let ours = serde_json::to_value(self).expect("settings serialize cannot fail");
        let base = base.map(|base| serde_json::to_value(base).expect("settings serialize cannot fail"));
        if let (Some(target), Some(source)) = (root.as_object_mut(), ours.as_object()) {
            // #FEED-161: the pushed flag only ever turns on; a stale
            // in-memory copy (the IDE hub's) never turns it back off.
            let pushed = target.get(PUSHED_KEY).and_then(serde_json::Value::as_bool) == Some(true);
            for (key, value) in source {
                if base.as_ref().is_some_and(|base| base.get(key) == Some(value)) {
                    continue;
                }
                target.insert(key.clone(), value.clone());
            }
            if pushed {
                target.insert(PUSHED_KEY.to_string(), serde_json::Value::Bool(true));
            }
        }
        let mut rendered = serde_json::to_string_pretty(&root).expect("render settings json");
        rendered.push('\n');
        // EXP-766: settings.json has four writers across two processes (this
        // one, the launch-defaults marker, the CLI's prefs, the device
        // identity). A truncating `fs::write` let one of them read a HALF
        // file; the replacement is a rename.
        api::atomic_file::write_atomic(path, &rendered)
    }

    /// The claude program to spawn / doctor-check. An explicit path (anything
    /// other than the bare default) is used verbatim; the bare `claude` is
    /// probed against the well-known per-user install locations before
    /// falling back to PATH resolution. GUI apps launched from the desktop
    /// don't inherit a login-shell PATH, so bare `claude` can otherwise
    /// resolve to a stale system-wide install (an old `npm -g` shim in
    /// /usr/local/bin) while the user's shell runs the current native
    /// install from `~/.local/bin` — version skew that surfaces as startup
    /// warnings about invalid config files in the embedded terminal.
    pub fn resolved_claude_path(&self) -> String {
        resolve_claude_program(&self.claude_path, dirs::home_dir())
    }

    /// The program every spawn of `agent` runs. Claude: the configured
    /// path, probed like [`Self::resolved_claude_path`]. Codex (EXP-1232):
    /// the MANAGED build under the data dir ([`crate::managed_codex`]) —
    /// whether or not it has been fetched yet — unless `codexPath` names a
    /// custom binary, which is used verbatim.
    pub fn resolved_path_for(&self, agent: CodingAgent) -> String {
        match agent {
            CodingAgent::Claude => self.resolved_claude_path(),
            CodingAgent::Codex if self.codex_is_managed() => {
                crate::managed_codex::binary_path(&api::default_data_dir())
                    .to_string_lossy()
                    .into_owned()
            }
            CodingAgent::Codex => self.codex_path.clone(),
        }
    }

    /// EXP-1232: whether Codex is the managed download (the default) rather
    /// than a custom `codexPath` (dev boxes, air-gapped installs).
    pub fn codex_is_managed(&self) -> bool {
        self.codex_path.trim() == DEFAULT_CODEX_PATH
    }

    /// The RAW configured path field for `agent` (settings UI + doctor copy).
    pub fn path_for(&self, agent: CodingAgent) -> &str {
        match agent {
            CodingAgent::Claude => &self.claude_path,
            CodingAgent::Codex => &self.codex_path,
        }
    }

    /// The default model choice for `agent` (dialog seed).
    pub fn model_for(&self, agent: CodingAgent) -> &str {
        match agent {
            CodingAgent::Claude => &self.claude_model,
            CodingAgent::Codex => &self.codex_model,
        }
    }

    /// The default effort/thinking choice for `agent` (dialog seed).
    pub fn effort_for(&self, agent: CodingAgent) -> &str {
        match agent {
            CodingAgent::Claude => &self.claude_effort,
            CodingAgent::Codex => &self.codex_effort,
        }
    }

    /// The `<repos_root>` of §7.1's worktree layout, tilde-expanded.
    pub fn repos_root_path(&self) -> PathBuf {
        expand_tilde(
            &self.repos_root,
            dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
        )
    }
}

/// Lowercase-trim `raw`; anything outside `allowed` (except blank, which
/// always maps to `fallback`) also maps to `fallback`. Keeps every persisted
/// model/effort value inside the closed alias sets the CLI accepts.
pub(crate) fn normalize_choice(raw: &str, allowed: &[&str], fallback: &str) -> String {
    let cleaned = raw.trim().to_ascii_lowercase();
    if allowed.contains(&cleaned.as_str()) {
        cleaned
    } else {
        fallback.to_string()
    }
}

/// A stored claude model as its alias: a resolved id (`claude-fable-5-1`,
/// `claude-opus-5-5`) folds onto its family's alias, so a saved Fable 5.1
/// runs on [`crate::agent::CLAUDE_FABLE_MODEL`] and a saved Opus 5.5 on
/// [`crate::agent::CLAUDE_OPUS_MODEL`]; a retired family (`sonnet`,
/// `claude-sonnet-4-5`) reads as its successor, `opus`
/// ([`crate::agent::claude_model_pick`]); blank or unknown = `fallback`.
pub(crate) fn normalize_claude_model(raw: &str, fallback: &str) -> String {
    let folded = crate::agent::claude_model_pick(raw).unwrap_or(raw);
    normalize_choice(folded, MODEL_ALIASES, fallback)
}

/// A stored genUI model or fallback with a retired hosted alias (`sonnet`)
/// read as its successor (`opus`, as the server's migration rewrote stored
/// rows), BEFORE the fixture's clamp drops anything unknown.
pub fn fold_retired_genui(value: Option<String>) -> Option<String> {
    value.map(|value| {
        let cleaned = value.trim().to_ascii_lowercase();
        crate::agent::CLAUDE_RETIRED_MODELS
            .iter()
            .find(|(retired, _)| *retired == cleaned)
            .map_or(value, |(_, successor)| successor.to_string())
    })
}

/// See [`Settings::resolved_claude_path`]. Split out (with `home` injected)
/// for testability.
pub fn resolve_claude_program(raw: &str, home: Option<PathBuf>) -> String {
    resolve_program(
        raw,
        DEFAULT_CLAUDE_PATH,
        &[
            // The official native installer's location — the install the
            // user's login shell almost certainly runs.
            &[".local", "bin", "claude"],
            // Older `claude install` local location.
            &[".claude", "local", "claude"],
        ],
        home,
    )
}

/// The shared bare-name probe (see [`Settings::resolved_claude_path`] for
/// the PATH-skew rationale): an explicit non-default `raw` is used verbatim;
/// the bare default probes each home-relative `candidates` segment list
/// before falling back to PATH resolution.
pub fn resolve_program(
    raw: &str,
    default: &str,
    candidates: &[&[&str]],
    home: Option<PathBuf>,
) -> String {
    if raw != default {
        return raw.to_string();
    }
    if let Some(home) = home {
        for candidate in candidate_paths(&home, candidates, cfg!(windows)) {
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    raw.to_string()
}

/// The concrete probe paths for the home-relative candidate segment lists.
/// On Windows the native installers ship `<name>.exe` (EXP-419 — the
/// extensionless probe always missed there), so each candidate is probed
/// with `.exe` appended first, then bare.
fn candidate_paths(home: &Path, candidates: &[&[&str]], windows: bool) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for segments in candidates {
        let mut candidate = home.to_path_buf();
        for segment in *segments {
            candidate.push(segment);
        }
        if windows {
            let mut exe = candidate.clone().into_os_string();
            exe.push(".exe");
            paths.push(PathBuf::from(exe));
        }
        paths.push(candidate);
    }
    paths
}

/// `~` / `~/…` → `home`-rooted path; anything else passes through. (Only the
/// current user's home is expanded — `~other` is left verbatim, matching
/// common CLI behavior.)
///
/// The tail is pushed segment-by-segment: a single `home.join(rest)` keeps
/// the embedded `/` of `DEFAULT_REPOS_ROOT` verbatim, which renders mixed
/// separators on Windows (`C:\Users\x\Exponential/repos` — EXP-366). On
/// Windows a hand-typed `~\…` tail with backslashes is accepted too;
/// elsewhere `\` stays an ordinary filename character.
pub fn expand_tilde(raw: &str, home: PathBuf) -> PathBuf {
    let tail = raw.strip_prefix("~/").or_else(|| {
        if cfg!(windows) {
            raw.strip_prefix("~\\")
        } else {
            None
        }
    });
    if raw == "~" {
        home
    } else if let Some(rest) = tail {
        let separators: &[char] = if cfg!(windows) { &['/', '\\'] } else { &['/'] };
        let mut path = home;
        for segment in rest.split(separators).filter(|s| !s.is_empty()) {
            path.push(segment);
        }
        path
    } else {
        PathBuf::from(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut path = std::env::temp_dir();
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            path.push(format!(
                "exp-coding-settings-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// ONE claude model vocabulary (contract `codingModel`) for every pick,
    /// and every default is the contract's.
    #[test]
    fn model_vocabulary_and_defaults_mirror_the_contract() {
        assert_eq!(MODEL_ALIASES, domain::contract::CODING_MODEL_VALUES);
        assert_eq!(MODEL_ALIASES, ["fable", "opus", "haiku"]);
        // eagent spells the Opus pin and the retired families itself (it
        // depends on no app crate); they must stay the contract's.
        assert_eq!(crate::agent::CLAUDE_OPUS_MODEL, domain::contract::CODING_MODEL_OPUS_MODEL);
        assert_eq!(crate::agent::CLAUDE_RETIRED_MODELS, domain::contract::CODING_MODEL_RETIRED);
        // A saved Fable 5.1 id reads as `fable` (= 5.2 at the CLI); the
        // default stays Opus.
        assert_eq!(normalize_claude_model("claude-fable-5-1", DEFAULT_CLAUDE_MODEL), "fable");
        assert_eq!(normalize_claude_model("", DEFAULT_CLAUDE_MODEL), "opus");
        let settings = Settings::default();
        assert_eq!(settings.computer_use_model, "haiku");
        assert_eq!(settings.claude_model, "opus");
        assert_eq!(settings.codex_model, "gpt-6.3-astra");
    }

    /// No blank "CLI default" model survives a load: blank, unknown or
    /// missing model keys read as the contract defaults, a known one stays.
    #[test]
    fn blank_and_unknown_models_normalize_to_the_defaults() {
        let dir = TempDir::new("explicit-models");
        let path = dir.0.join("settings.json");
        fs::write(
            &path,
            r#"{"claudeModel":"","codexModel":"","computerUseModel":""}"#,
        )
        .unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.claude_model, "opus");
        assert_eq!(settings.codex_model, "gpt-6.3-astra");
        assert_eq!(settings.computer_use_model, "haiku");
        // #EXP-1734: a file from before still carries the retired subagent
        // and thread models; it loads (the keys are ignored).
        fs::write(
            &path,
            r#"{"claudeModel":"haiku","claudeSubagentModel":" Sonnet ","claudeThreadModel":"fable","codexThreadModel":"gpt-5.6-terra"}"#,
        )
        .unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.claude_model, "haiku");
        assert_eq!(settings.codex_model, "gpt-6.3-astra");
    }

    #[test]
    fn bare_claude_prefers_the_per_user_native_install() {
        let dir = TempDir::new("resolve");
        // No install in the fake home → PATH fallback.
        assert_eq!(
            resolve_claude_program("claude", Some(dir.0.clone())),
            "claude"
        );
        // The native installer's binary wins over PATH.
        let bin = dir.0.join(".local").join("bin");
        fs::create_dir_all(&bin).unwrap();
        let installed = bin.join("claude");
        fs::write(&installed, "").unwrap();
        assert_eq!(
            resolve_claude_program("claude", Some(dir.0.clone())),
            installed.to_string_lossy()
        );
        // An explicit override is always used verbatim.
        assert_eq!(
            resolve_claude_program("/opt/homebrew/bin/claude", Some(dir.0.clone())),
            "/opt/homebrew/bin/claude"
        );
    }

    #[test]
    fn windows_candidates_probe_exe_first() {
        let home = Path::new("/home/x");
        let candidates: &[&[&str]] = &[&[".local", "bin", "claude"]];
        let unix = candidate_paths(home, candidates, false);
        assert_eq!(unix, vec![home.join(".local/bin/claude")]);
        // EXP-419: the native Windows installer ships claude.exe — it must be
        // probed (before the bare name, which can't execute there anyway).
        let windows = candidate_paths(home, candidates, true);
        assert_eq!(
            windows,
            vec![
                PathBuf::from(format!("{}.exe", home.join(".local/bin/claude").display())),
                home.join(".local/bin/claude"),
            ]
        );
    }

    #[test]
    fn defaults_match_the_spec_table() {
        let settings = Settings::default();
        assert_eq!(settings.default_agent, CodingAgent::Claude);
        assert_eq!(settings.claude_path, "claude");
        assert_eq!(settings.codex_path, "codex");
        assert_eq!(settings.repos_root, "~/Exponential/repos");
        assert_eq!(settings.branch_prefix, "exp/");
        assert_eq!(settings.claude_model, "opus");
        assert_eq!(settings.claude_effort, "");
        // Codex: the contract model, the CLI's own effort (blank = omit).
        assert_eq!(settings.codex_model, "gpt-6.3-astra");
        assert_eq!(settings.codex_effort, "");
        // S-3: no plan-mode default. EXP-690: skip-permissions is no longer
        // a setting — every run bypasses.
        // EXP-288: no shell override by default (auto-detect).
        assert_eq!(settings.terminal_shell, None);
        // EXP-367: a fresh install has not seen the tools onboarding step.
        assert!(!settings.tools_setup_seen);
    }

    /// EXP-288: a blank/whitespace `terminalShell` degrades to None (auto)
    /// instead of spawning an empty program.
    #[test]
    fn blank_terminal_shell_degrades_to_auto() {
        let dir = TempDir::new("shell");
        let path = dir.0.join("settings.json");
        fs::write(&path, r#"{"terminalShell":"  "}"#).unwrap();
        assert_eq!(Settings::load(&path).terminal_shell, None);
        fs::write(&path, r#"{"terminalShell":"/opt/homebrew/bin/fish"}"#).unwrap();
        assert_eq!(
            Settings::load(&path).terminal_shell.as_deref(),
            Some("/opt/homebrew/bin/fish")
        );
    }

    /// EXP-201: `defaultAgent` round-trips; unknown or mistyped values
    /// degrade to Claude WITHOUT resetting the rest of the file (the lenient
    /// deserializer must never fail the whole parse).
    #[test]
    fn default_agent_round_trips_and_degrades_leniently() {
        let dir = TempDir::new("agent");
        let path = dir.0.join("settings.json");

        fs::write(&path, r#"{"defaultAgent":"codex","claudeModel":"haiku"}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.default_agent, CodingAgent::Codex);
        assert_eq!(settings.claude_model, "haiku");

        // Unknown string → Claude, other fields intact.
        fs::write(&path, r#"{"defaultAgent":"cursor","claudeModel":"haiku"}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.default_agent, CodingAgent::Claude);
        assert_eq!(settings.claude_model, "haiku", "parse must not reset the file");

        // Wrong TYPE → Claude, other fields intact.
        fs::write(&path, r#"{"defaultAgent":42,"claudeModel":"haiku"}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.default_agent, CodingAgent::Claude);
        assert_eq!(settings.claude_model, "haiku");

        // Save writes the lowercase id.
        let mut settings = Settings::default();
        settings.default_agent = CodingAgent::Codex;
        settings.save(&path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains(r#""defaultAgent": "codex""#), "raw: {raw}");
        assert_eq!(Settings::load(&path).default_agent, CodingAgent::Codex);
    }

    /// EXP-201: the codex model + effort fields normalize into their own
    /// closed sets (effort falls back to blank, the model to its default).
    #[test]
    fn codex_choices_normalize_on_load() {
        let dir = TempDir::new("agent-choices");
        let path = dir.0.join("settings.json");
        fs::write(
            &path,
            r#"{"codexModel":" GPT-5.6-Sol ","codexEffort":"minimal"}"#,
        )
        .unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.codex_model, "gpt-6.3-astra");
        assert_eq!(settings.codex_effort, "", "#EXP-2314: codex has no minimal — degrade to blank");
    }

    #[test]
    fn os_notifications_default_on_and_round_trip_off() {
        // EXP-638: a file written before the key existed keeps toasting
        // (missing = ON), and an explicit opt-out survives a merge-save.
        let dir = TempDir::new("os-notifications");
        let path = dir.0.join("settings.json");
        fs::write(&path, r#"{"claudePath":"claude"}"#).unwrap();
        assert!(Settings::load(&path).os_notifications);

        let mut settings = Settings::load(&path);
        settings.os_notifications = false;
        settings.save(&path).unwrap();
        assert!(!Settings::load(&path).os_notifications);
        let raw: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["osNotifications"], serde_json::Value::Bool(false));
    }

    #[test]
    fn missing_file_loads_defaults() {
        let dir = TempDir::new("missing");
        let settings = Settings::load(&dir.0.join("settings.json"));
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn corrupt_file_loads_defaults() {
        let dir = TempDir::new("corrupt");
        let path = dir.0.join("settings.json");
        fs::write(&path, "{not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }

    #[test]
    fn blank_values_degrade_to_defaults() {
        let dir = TempDir::new("blank");
        let path = dir.0.join("settings.json");
        fs::write(
            &path,
            r#"{"claudePath":"","reposRoot":"  ","branchPrefix":"","claudeModel":"  "}"#,
        )
        .unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }

    /// Blank effort is a VALID value ("omit --effort") — it must survive load
    /// as blank, and a known level round-trips (EXP-56).
    #[test]
    fn blank_effort_is_preserved_and_a_set_effort_round_trips() {
        let dir = TempDir::new("effort");
        let path = dir.0.join("settings.json");
        fs::write(&path, r#"{"claudeEffort":"  "}"#).unwrap();
        assert_eq!(Settings::load(&path).claude_effort, "");
        fs::write(&path, r#"{"claudeEffort":"high"}"#).unwrap();
        assert_eq!(Settings::load(&path).claude_effort, "high");
        // Absent key → the empty default.
        fs::write(&path, r#"{}"#).unwrap();
        assert_eq!(Settings::load(&path).claude_effort, "");
    }

    /// Opus 5.6 (2026-12-21): Sonnet and Opus 5.5 left every picker. A file
    /// that still pins one reads as `opus` everywhere it is a claude model
    /// (never the computer-use default, haiku), and `opus` reaches the CLI as
    /// `claude-opus-5-6`.
    #[test]
    fn retired_and_old_models_migrate_to_opus_5_6() {
        let dir = TempDir::new("retired-models");
        let path = dir.0.join("settings.json");
        for (claude, computer, genui, fallback) in [
            ("sonnet", "sonnet", "sonnet", "sonnet"),
            (" Sonnet ", "claude-sonnet-4-5", "Sonnet", "sonnet"),
            ("claude-opus-5-5", "claude-opus-5-5", "opus", "opus"),
            ("claude-sonnet-4-6[1m]", "claude-opus-4-6[1m]", "sonnet", "opus"),
        ] {
            fs::write(
                &path,
                serde_json::json!({
                    "claudeModel": claude,
                    "computerUseModel": computer,
                    "genuiModel": genui,
                    "genuiFallback": fallback,
                })
                .to_string(),
            )
            .unwrap();
            let settings = Settings::load(&path);
            assert_eq!(settings.claude_model, "opus", "{claude}");
            assert_eq!(settings.computer_use_model, "opus", "{computer}");
            assert_eq!(settings.genui_model.as_deref(), Some("opus"), "{genui}");
            assert_eq!(settings.genui_fallback.as_deref(), Some("opus"), "{fallback}");
            assert_eq!(crate::agent::claude_cli_model(&settings.claude_model), "claude-opus-5-6");
            assert_eq!(crate::agent::claude_cli_model(claude), "claude-opus-5-6", "{claude}");
        }
        // Fable and Haiku stay what they were.
        fs::write(&path, r#"{"claudeModel":"fable","computerUseModel":"haiku","genuiModel":"haiku"}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!((settings.claude_model.as_str(), settings.computer_use_model.as_str()), ("fable", "haiku"));
        assert_eq!(settings.genui_model.as_deref(), Some("haiku"));
    }

    /// Model/effort values normalize on load: lowercase-trim into the closed
    /// alias sets; anything unknown falls back (model → opus, effort →
    /// blank) so the argv can never carry a value the CLI rejects.
    #[test]
    fn model_and_effort_values_normalize_on_load() {
        let dir = TempDir::new("normalize");
        let path = dir.0.join("settings.json");
        fs::write(&path, r#"{"claudeModel":" Opus ","claudeEffort":" XHigh "}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.claude_model, "opus");
        assert_eq!(settings.claude_effort, "xhigh");

        fs::write(&path, r#"{"claudeModel":"haiku","claudeEffort":"extreme"}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.claude_model, "haiku", "haiku is in the vocabulary");
        assert_eq!(settings.claude_effort, "", "unknown effort → omit");
        fs::write(&path, r#"{"claudeModel":"gpt-5.6-sol"}"#).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.claude_model, "opus", "unknown model → opus");
        assert_eq!(settings.claude_effort, "", "unknown effort → omit");
    }

    /// Per-agent run fields (EXP-206): MISSING keys must fill from the
    /// manual `Default` impl (container-level `#[serde(default)]`) —
    /// auto-rotate TRUE, everything else FALSE. Explicit bools round-trip; the
    /// dead release-era AND per-run-mode keys are ignored on load.
    #[test]
    fn agent_run_fields_fill_from_defaults_and_dead_keys_are_ignored() {
        let dir = TempDir::new("agent-fields");
        let path = dir.0.join("settings.json");
        fs::write(&path, r#"{"claudeModel":"haiku"}"#).unwrap();
        let settings = Settings::load(&path);
        assert!(settings.auto_rotate_accounts, "missing key must default TRUE");
        assert!(!settings.computer_use, "missing key must default FALSE");

        fs::write(
            &path,
            r#"{"claudeUltracode":true,"claudePlanMode":false,"piPath":"pi","piModel":"grok-4.5","piThinking":"high","piPlanMode":false,"claudeSkipPermissions":true,"codexSkipPermissions":true,"subagentModel":"opus","releaseUltracode":false,"issueUltracode":true,"batchPlanMode":true,"issueSkipPermissions":true}"#,
        )
        .unwrap();
        // #EXP-2306: an old file still carrying `claudeUltracode` loads.
        let settings = Settings::load(&path);
        assert_eq!(settings.claude_model, DEFAULT_CLAUDE_MODEL);
    }

    #[test]
    fn save_load_round_trips_camel_case() {
        let dir = TempDir::new("roundtrip");
        let path = dir.0.join("settings.json");
        let settings = Settings {
            default_agent: CodingAgent::Codex,
            claude_path: "/opt/homebrew/bin/claude".to_string(),
            codex_path: "/opt/homebrew/bin/codex".to_string(),
            repos_root: "~/code/repos".to_string(),
            branch_prefix: "feat/".to_string(),
            claude_model: "haiku".to_string(),
            claude_effort: "xhigh".to_string(),
            codex_model: "gpt-5.6-terra".to_string(),
            codex_effort: "high".to_string(),
            auto_rotate_accounts: false,
            computer_use: true,
            computer_use_model: "opus".to_string(),
            genui_model: Some("opus".to_string()),
            genui_fallback: Some("off".to_string()),
            computer_use_display_id: Some("37D8832A-2D66-02CA-B9F7-8F30A301B230".to_string()),
            computer_use_display_id_pushed: true,
            computer_use_display_seen: Some("37D8832A-2D66-02CA-B9F7-8F30A301B230@1".to_string()),
            terminal_shell: Some("/opt/homebrew/bin/fish".to_string()),
            changelog_seen_id: Some("2026-09-relations-and-design-refresh".to_string()),
            appearance: Some("light".to_string()),
            tools_setup_seen: true,
            emoji_recents: vec!["🎉".to_string()],
            os_notifications: true,
        };
        settings.save(&path).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"claudePath\""), "camelCase keys: {raw}");
        assert!(raw.contains("\"toolsSetupSeen\""), "camelCase keys: {raw}");
        assert!(raw.contains("\"terminalShell\""), "camelCase keys: {raw}");
        assert!(raw.contains("\"claudeModel\""), "camelCase keys: {raw}");
        assert!(raw.contains("\"claudeEffort\""), "camelCase keys: {raw}");
        assert!(raw.contains("\"changelogSeenId\""), "camelCase keys: {raw}");
        assert_eq!(Settings::load(&path), settings);
    }

    /// #EXP-2708: the retired-key scrub and the EXP-1158 one-time
    /// `defaultAccount` upgrade are gone (every install at the 0.14.195
    /// floor already ran them). A retired key is an unknown key like any
    /// other: it loads ignored and rides the merge-save untouched, and a
    /// stored `defaultAccount` neither seeds the last used login nor leaves
    /// the file on load.
    #[test]
    fn retired_keys_are_plain_unknown_keys() {
        let dir = TempDir::new("exp-2708-retired-keys");
        let path = dir.0.join("settings.json");
        let agent = CodingAgent::Codex;
        let work = crate::agent_profiles::create(&dir.0, agent).unwrap();
        let home = crate::agent_profiles::create(&dir.0, agent).unwrap();
        let raw = format!(
            r#"{{"defaultAgent":"codex","defaultAccount":"{}","railExpanded":false,"usageWindow":{{"claude":"model:fable"}},"externalAgents":[],"startInTerminal":true,"computerUseDisplay":2}}"#,
            home.id
        );
        fs::write(&path, &raw).unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.default_agent, agent, "the rest still parses");
        assert_eq!(settings.computer_use_display_id, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), raw, "load leaves the file alone");
        assert_eq!(
            crate::agent_profiles::active_profile(&dir.0, agent),
            Some(work.id.clone()),
            "the stored default account seeds nothing"
        );

        settings.save(&path).unwrap();
        let root: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for key in ["defaultAccount", "railExpanded", "usageWindow", "externalAgents", "startInTerminal", "computerUseDisplay"] {
            assert!(root.get(key).is_some(), "{key} rides the merge-save");
        }
        assert_eq!(root["defaultAgent"], "codex");
    }

    /// #FEED-161: the pushed flag only turns on: a stale copy saving false
    /// keeps it; a blank display id is Auto.
    #[test]
    fn the_display_pushed_flag_only_turns_on() {
        let dir = TempDir::new("display-pushed");
        let path = dir.0.join("settings.json");
        Settings { computer_use_display_id_pushed: true, ..Settings::default() }.save(&path).unwrap();
        Settings::default().save(&path).unwrap();
        assert!(Settings::load(&path).computer_use_display_id_pushed);
        fs::write(&path, r#"{"computerUseDisplayId":"  "}"#).unwrap();
        assert_eq!(Settings::load(&path).computer_use_display_id, None, "blank = Auto");
    }

    /// EXP-551: the emoji prefs are hand-editable like every other key —
    /// `load` caps the recents list (and ignores the retired EXP-551
    /// `emojiSkinTone` key like any other unknown key).
    #[test]
    fn emoji_prefs_normalize_on_load() {
        let dir = TempDir::new("emoji");
        let path = dir.0.join("settings.json");
        let recents: Vec<String> = (0..40).map(|i| format!("e{i}")).collect();
        let raw = serde_json::json!({
            "emojiSkinTone": 9,
            "emojiRecents": recents,
        });
        fs::write(&path, raw.to_string()).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded.emoji_recents.len(), 24);
        assert_eq!(loaded.emoji_recents[0], "e0");
        assert!(Settings::default().emoji_recents.is_empty());
    }

    #[test]
    fn save_preserves_foreign_top_level_keys() {
        let dir = TempDir::new("merge");
        let path = dir.0.join("settings.json");
        fs::write(&path, r#"{"deviceId":"dev-123","claudePath":"old"}"#).unwrap();
        Settings::default().save(&path).unwrap();
        let root: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["deviceId"], "dev-123"); // §7.7 deviceId etc. survive
        assert_eq!(root["claudePath"], "claude");
    }

    /// #AOS-1: a stale copy (the app's, signed out) writes only the field
    /// it edited; the daemon's change to another field survives.
    #[test]
    fn save_changes_writes_only_the_edited_fields() {
        let dir = TempDir::new("changes");
        let path = dir.0.join("settings.json");
        let stale = Settings::default();
        Settings { computer_use: true, claude_effort: "high".into(), ..Settings::default() }.save(&path).unwrap();
        let edited = Settings { claude_model: "haiku".into(), ..stale.clone() };
        edited.save_changes(&stale, &path).unwrap();
        let now = Settings::load(&path);
        assert_eq!((now.claude_model.as_str(), now.claude_effort.as_str(), now.computer_use), ("haiku", "high", true));
    }

    #[test]
    fn tilde_expansion() {
        let home = PathBuf::from("/home/tester");
        assert_eq!(expand_tilde("~", home.clone()), home);
        assert_eq!(
            expand_tilde("~/Exponential/repos", home.clone()),
            PathBuf::from("/home/tester/Exponential/repos")
        );
        assert_eq!(
            expand_tilde("/abs/path", home.clone()),
            PathBuf::from("/abs/path")
        );
        assert_eq!(expand_tilde("~other/x", home), PathBuf::from("~other/x"));
    }

    /// EXP-366: the tilde tail must be pushed segment-by-segment — a single
    /// `join` keeps the embedded `/`, which renders mixed separators on
    /// Windows (`C:\Users\x\Exponential/repos`). Locked platform-neutrally:
    /// every tail segment becomes its own path component with no separator
    /// characters left inside.
    #[test]
    fn tilde_expansion_splits_tail_into_components() {
        let home = PathBuf::from("/home/tester");
        let expanded = expand_tilde("~/Exponential/repos", home.clone());
        assert_eq!(
            expanded.components().count(),
            home.components().count() + 2,
            "each tail segment is one component: {expanded:?}"
        );
        for component in expanded.components() {
            if let std::path::Component::Normal(part) = component {
                let part = part.to_string_lossy();
                assert!(
                    !part.contains('/') && !part.contains('\\'),
                    "no separator may survive inside a component: {part:?}"
                );
            }
        }
        // Doubled/trailing separators collapse instead of producing empty
        // components.
        assert_eq!(
            expand_tilde("~//Exponential//repos/", home.clone()),
            expand_tilde("~/Exponential/repos", home)
        );
    }
}
