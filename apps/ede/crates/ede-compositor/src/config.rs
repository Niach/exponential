//! `~/.config/arcos/compositor.toml`: the compositor's own settings.
//!
//! Every key is optional; a missing file is the defaults. A file that fails
//! to parse is reported and ignored (the session still starts), so a typo
//! never locks the person out of their desktop.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub keyboard: Keyboard,
    pub windows: Windows,
    /// The colour behind every window until the shell draws a wallpaper,
    /// `#rrggbb`. Defaults to the design-token `background` (oklch 0.145).
    pub background: String,
    /// Run X11 apps through Xwayland.
    pub xwayland: bool,
    pub lock: Lock,
    pub idle: Idle,
    pub protected: Protected,
    pub spaces: Spaces,
    /// `[space_gpu]`: the GPU agent spaces render on (#EDE-162).
    pub space_gpu: SpaceGpu,
    /// Per-output settings (#EDE-18): `[[outputs]]` with the connector name
    /// (`DP-1`, `HEADLESS-1`); an output not listed takes its preferred
    /// mode, scale 1 and the next place to the right.
    pub outputs: Vec<OutputSettings>,
    /// `[diagnostics] send`: crash, performance and log reports to the
    /// signed-in server (#LOGS-2; ede-observability reads it, Settings ›
    /// About writes it).
    pub diagnostics: Diagnostics,
    /// `[theme]`: the bridge's (#EDE-19, arcos-theme reads it), kept
    /// here only so the Theme page's writes do not make this file invalid.
    pub theme: toml::Table,
    /// `[session]`: how the session's own programs start (#EDE-172).
    pub session: Session,
    /// `[control]`: who may present the root token (#EDE-172, design v3).
    pub control: Control,
    /// `[display]`: scaling across outputs (#EDE-250).
    pub display: Display,
    /// `[hot_corners]` (#EDE-246): Cinnamon's, all off by default.
    pub hot_corners: HotCorners,
    /// `[effects]` (#AOS-32): motion and window shadows, both on by default.
    pub effects: Effects,
    /// `[accessibility]` (#AOS-15): all off by default.
    pub accessibility: Accessibility,
    /// `[input_method]` (#AOS-15): none by default.
    pub input_method: InputMethodChoice,
    /// `[zoom]` (#AOS-28): the monitor under the pointer enlarged.
    pub zoom: Zoom,
    /// `[secrets]` (#EDE-316): the secret manager, off by default.
    pub secrets: Secrets,
    /// `[mouse]` (#AOS-15): every pointer that is no touchpad.
    pub mouse: Mouse,
    /// `[touchpad]` (#AOS-15).
    pub touchpad: Touchpad,
    /// `[clock]` (#AOS-15): the panel's and the lock's; the shell reads it.
    pub clock: Clock,
    /// `[shortcuts]` (#AOS-15): the keys of [`ede_protocol::keymap`]'s
    /// commands where the person chose others; an empty list = none.
    pub shortcuts: std::collections::BTreeMap<String, Vec<String>>,
    /// `[[custom_shortcuts]]` (#AOS-15): the person's own commands.
    pub custom_shortcuts: Vec<CustomShortcut>,
}

/// `[secrets]` (#EDE-316). Read at the compositor's start only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Secrets {
    /// `true`: the compositor starts `arcos-secrets` as a helper of
    /// its own ([`crate::services`]) and the services daemon serves the
    /// shell its `secrets` domain. Off by default: nothing starts and no
    /// file is touched.
    pub enabled: bool,
}

/// `[display]` (#EDE-250): how scaling reaches what is not a native
/// Wayland client, and what the Display page offers.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Display {
    /// Offer 125 %, 150 %, 175 %… on the Display page (Cinnamon's
    /// "fractional scaling"); off = 100 %, 200 %, 300 % only. The compositor
    /// takes any configured scale either way.
    pub fractional_scaling: bool,
    /// X11 apps draw at the full resolution of the most scaled output and
    /// are shown at its scale (sharp; Xwayland told the scale through
    /// XSETTINGS and `Xft.dpi`), as KWin and Mutter's native Xwayland
    /// scaling do. Off = they draw at 1 and are stretched (blurry).
    pub xwayland_native_scaling: bool,
    /// An output with no `[[outputs]]` scale takes 200 % when it is HiDPI
    /// (Mutter's rule: 192 dpi and 1200 px tall), else 100 %.
    pub auto_scale: bool,
}

impl Default for Display {
    fn default() -> Self {
        Self { fractional_scaling: true, xwayland_native_scaling: true, auto_scale: true }
    }
}

/// `[hot_corners]`: `layout` is Cinnamon's `hotcorner-layout`, the corners
/// top-left, top-right, bottom-left, bottom-right as `action:enabled:delay`
/// (`expo`, `scale`, `desktop` or a command); `fullscreen` is
/// `hotcorner-fullscreen`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HotCorners {
    pub layout: Vec<String>,
    pub fullscreen: bool,
}

impl Default for HotCorners {
    fn default() -> Self {
        Self { layout: ["expo:false:0", "scale:false:0", "scale:false:0", "desktop:false:0"].map(String::from).to_vec(), fullscreen: false }
    }
}

impl HotCorners {
    /// Corner `i`; a layout without exactly four entries has none, as
    /// Cinnamon refuses it.
    pub fn corner(&self, i: usize) -> Option<crate::hot_corners::Corner> {
        (self.layout.len() == 4).then(|| self.layout.get(i).and_then(|c| crate::hot_corners::Corner::parse(c))).flatten()
    }
}

/// `[effects]` (#AOS-32), applied on a config reload.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Effects {
    /// Windows, menus and workspaces fade, zoom and slide.
    pub animations: bool,
    /// The active floating window casts a shadow.
    pub window_shadows: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Self { animations: true, window_shadows: true }
    }
}

/// `[accessibility]` (#AOS-15), applied on a config reload: the keys and
/// the pointer here ([`crate::typing_aids`]); how things look is the
/// shell's and the theme bridge's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Accessibility {
    pub high_contrast: bool,
    pub large_text: bool,
    pub sticky_keys: bool,
    pub slow_keys: bool,
    /// Milliseconds, as [`Self::bounce_delay`].
    pub slow_delay: u32,
    pub bounce_keys: bool,
    pub bounce_delay: u32,
    /// The number pad moves the pointer while Num Lock is off.
    pub mouse_keys: bool,
}

impl Default for Accessibility {
    fn default() -> Self {
        Self { high_contrast: false, large_text: false, sticky_keys: false, slow_keys: false, slow_delay: 300, bounce_keys: false, bounce_delay: 300, mouse_keys: false }
    }
}

impl Accessibility {
    /// An aid changes which keys there are.
    pub(crate) fn types(&self) -> bool {
        self.sticky_keys || self.slow_keys || self.bounce_keys
    }

    pub(crate) fn any(&self) -> bool {
        self.types() || self.mouse_keys
    }
}

/// `[input_method]` (#AOS-15), applied on a config reload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputMethodChoice {
    /// `"ibus"` or `"fcitx5"` ([`crate::input_method_run`]).
    pub r#use: Option<ede_protocol::input_method::InputMethod>,
}

/// `[zoom]` (#AOS-28), applied at the start and when a reload changed it;
/// Super+Alt+8, + and - change it too, and the shell writes that down.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Zoom {
    pub enabled: bool,
    /// How large, in percent: 100 to 1000.
    pub percent: u32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self { enabled: false, percent: 200 }
    }
}

impl Zoom {
    pub fn factor(&self) -> f64 {
        (self.percent as f64 / 100.0).clamp(1.0, crate::zoom::MAX)
    }
}

/// `[session]` (#EDE-172). Read at the compositor's start only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Session {
    /// Who starts the shell, the polkit agent, the portal and the services
    /// daemon: `"compositor"` (P4): the compositor itself, each in a scope
    /// of its own, with its channel at fd 3 and its Wayland connection from
    /// the compositor (`WAYLAND_SOCKET`), a pinned environment, and started
    /// again when it ends ([`crate::helpers`]); or `"units"`: their systemd
    /// user units, as before eDE's flip. A real session always takes the
    /// compositor unless root's policy file says `"units"` (P14: the
    /// person's file may not, [`Config::for_a_real_session`]); a test's or a
    /// nested compositor starts nobody unless asked ([`Session::helpers`]).
    pub helpers: Option<Helpers>,
}

impl Session {
    /// Who starts the helpers: unset = nobody (a test's or a nested
    /// compositor; a real session's is set by [`Config::for_a_real_session`]).
    pub fn helpers(&self) -> Helpers {
        self.helpers.unwrap_or(Helpers::Units)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Helpers {
    Units,
    Compositor,
}

/// `[control]` (#EDE-172): `consent`, the root token's gate
/// ([`crate::consent`]): only eDE's own programs, the policy file's and
/// Exponential's app and CLI may use the token. Always on in a real session
/// unless root's policy file says `consent = false` (eDE's flip, P14: the
/// person's file may turn it on, never off, [`Config::for_a_real_session`]);
/// off in a test's or a nested compositor unless the test asks
/// (`--consent-answer`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Control {
    pub consent: Option<bool>,
}

impl Control {
    /// The gate is on ([`Control::consent`]; unset = off, as in a test's compositor).
    pub fn consent(&self) -> bool {
        self.consent.unwrap_or(false)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Diagnostics {
    /// On by default; `EXP_DIAGNOSTICS=0` turns it off too.
    pub send: bool,
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self { send: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputSettings {
    pub name: String,
    /// `"2560x1440@60"` (the refresh is optional: `"2560x1440"`).
    pub mode: Option<String>,
    /// 1.0, 1.25, 1.5, 2.0…; the logical size is the mode divided by it.
    pub scale: Option<f64>,
    /// `[x, y]` in logical px.
    pub position: Option<[i32; 2]>,
    /// #EDE-317: `"normal"`, `"90"`, `"180"`, `"270"`, `"flipped"`,
    /// `"flipped-90"`, `"flipped-180"`, `"flipped-270"` (counter-clockwise,
    /// as wl_output says it).
    pub transform: Option<String>,
    /// #EDE-318: the taskbar's output, where the pointer starts and windows
    /// without a home open; at most one entry says so.
    pub primary: bool,
    /// #AOS-22: `false` = switched off while another screen is on
    /// ([`crate::outputs_off`]).
    pub enabled: Option<bool>,
    /// #AOS-15: the ICC file whose calibration the screen shows
    /// ([`crate::gamma`]).
    pub color_profile: Option<String>,
}

impl OutputSettings {
    /// `(width, height, refresh in mHz)` of `mode`, refresh 0 = any.
    pub fn parsed_mode(&self) -> Option<(i32, i32, i32)> {
        parse_mode(self.mode.as_deref()?)
    }

    /// `transform` as a wl_output transform, `None` = unset or unknown.
    pub fn parsed_transform(&self) -> Option<smithay::utils::Transform> {
        parse_transform(self.transform.as_deref()?)
    }
}

/// The names `[[outputs]] transform` and `set_output` take (#EDE-317).
pub const TRANSFORM_NAMES: [&str; 8] = ["normal", "90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270"];

pub fn parse_transform(text: &str) -> Option<smithay::utils::Transform> {
    use smithay::utils::Transform as T;
    Some(match text {
        "normal" => T::Normal,
        "90" => T::_90,
        "180" => T::_180,
        "270" => T::_270,
        "flipped" => T::Flipped,
        "flipped-90" => T::Flipped90,
        "flipped-180" => T::Flipped180,
        "flipped-270" => T::Flipped270,
        _ => return None,
    })
}

/// The name of `t` [`parse_transform`] reads back.
pub fn transform_name(t: smithay::utils::Transform) -> &'static str {
    use smithay::utils::Transform as T;
    match t {
        T::Normal => "normal",
        T::_90 => "90",
        T::_180 => "180",
        T::_270 => "270",
        T::Flipped => "flipped",
        T::Flipped90 => "flipped-90",
        T::Flipped180 => "flipped-180",
        T::Flipped270 => "flipped-270",
    }
}

/// `WxH[@R]` → `(w, h, refresh mHz)`; `R` may carry decimals (`59.94`).
pub fn parse_mode(text: &str) -> Option<(i32, i32, i32)> {
    let (size, refresh) = match text.split_once('@') {
        Some((s, r)) => (s, r.parse::<f64>().ok()?),
        None => (text, 0.0),
    };
    let (w, h) = size.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?, (refresh * 1000.0).round() as i32))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lock {
    /// An ext-session-lock client for Super+L, idle and suspend, e.g.
    /// `["swaylock", "-f"]`. Empty (the default) = eDE's own sealed lock
    /// screen, `arcos-sealed lock` (#EDE-17).
    pub command: Vec<String>,
    /// Lock before the machine suspends (logind PrepareForSleep, udev
    /// backend). `loginctl lock-session` locks either way (#AOS-16).
    pub on_suspend: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Idle {
    /// Seconds without input before the lock command runs; 0 = never.
    /// Idle inhibitors (a video playing) hold it off.
    pub lock_after: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Protected {
    /// More app ids (X11: WM_CLASS) that are never captured, lent or driven,
    /// on top of the built-in list (polkit, keyring and password prompts,
    /// password managers).
    pub app_ids: Vec<String>,
}

/// `[space_gpu]`: the GPU agent spaces render on (#EDE-162). `device`:
/// `"auto"` = a GPU the person's displays are not on when the machine (not
/// a laptop) has two or more, else the one driving the displays, if its
/// driver is one proven for spaces (nvidia, i915, xe); `"software"` = pixman
/// and software drawing; a render node (`"/dev/dri/renderD128"`) = that GPU,
/// whatever its driver. Read at the compositor's start.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpaceGpu {
    pub device: String,
}

impl Default for SpaceGpu {
    fn default() -> Self {
        Self { device: "auto".into() }
    }
}

/// `[spaces]`: what agent spaces may take of this machine (#EDE-138).
/// The person's to set; no grant and no agent's call carries a limit.
/// Read when a space starts its first program, and when one is made.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spaces {
    /// How many spaces there may be at once; unset = one per GiB of what
    /// all spaces together may use, at most 32 ([`crate::spaces::slice::max_spaces`]).
    pub max: Option<u32>,
    /// How many processes one space may have launched at once.
    pub launches: u32,
    /// Percent of all cores that all spaces together may use.
    pub cpu_quota: u32,
    /// Percent of the memory that all spaces together may use.
    pub memory_max: u32,
    /// Percent of the memory for one space: at least 2 GiB, never more
    /// than all of them together.
    pub space_memory_max: u32,
    /// How many processes and threads one space may have.
    pub tasks_max: u32,
    /// App-wrappers.md 17.2: how many service spaces (a wrapper's app,
    /// [`ede_protocol::ServiceOwner`]) there may be at once, beside the
    /// agents' `max` and never counted in it. 0 (the default) = none: the
    /// one switch that keeps wrappers off until their consent screen and
    /// store exist (#VAPP-354).
    pub wrappers: u32,
}

impl Default for Spaces {
    fn default() -> Self {
        Self { max: None, launches: 32, cpu_quota: 50, memory_max: 50, space_memory_max: 30, tasks_max: 4096, wrappers: 0 }
    }
}

/// `[mouse]`: an unset key leaves the device's own default (libinput's).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mouse {
    /// From -1 (slowest) to 1 (fastest).
    pub speed: Option<f64>,
    /// The page follows the wheel, as on a phone.
    pub natural_scroll: Option<bool>,
}

/// `[touchpad]`: as [`Mouse`].
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Touchpad {
    pub speed: Option<f64>,
    pub natural_scroll: Option<bool>,
    /// `"two-finger"` or `"edge"` ([`ede_protocol::SCROLL_METHODS`]).
    pub scroll: Option<String>,
    /// A tap clicks.
    pub tap: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clock {
    /// `24`, or `12` with AM and PM.
    pub hours: u8,
}

impl Default for Clock {
    fn default() -> Self {
        Self { hours: 24 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CustomShortcut {
    pub name: String,
    /// What `sh -c` runs, as the person.
    pub command: String,
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Keyboard {
    /// xkb layout, e.g. `"de"` or `"us,de"`; empty = the system's
    /// (`/etc/default/keyboard`, else xkb's own default, `us`).
    pub layout: String,
    pub variant: String,
    pub options: String,
    /// ms before a held key repeats.
    pub repeat_delay: i32,
    /// repeats per second.
    pub repeat_rate: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Windows {
    /// Window edges within this many px of a screen edge or another window
    /// snap flush while moving. 0 turns it off.
    pub snap_threshold: i32,
    /// Dropping a window at a screen edge tiles it (sides = half, corners =
    /// quarter, top = maximize).
    pub edge_tiling: bool,
    /// How close (px) the pointer must be to an edge to tile.
    pub edge_tiling_px: i32,
    /// Size (px) of the corner zones along each edge.
    pub corner_px: i32,
    /// The IDE look (#EDE-48): windows sit on a panel inside a frame, so
    /// the work area (maximize, tiling, Super+Up/Left/Right, new windows)
    /// is the output minus exclusive layer zones, inset by this many px on
    /// every side. 0 = flush with the panel and the screen edges.
    pub panel_margin: i32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            keyboard: Keyboard::default(),
            windows: Windows::default(),
            background: "#0a0a0a".into(),
            xwayland: true,
            lock: Lock::default(),
            idle: Idle::default(),
            protected: Protected::default(),
            spaces: Spaces::default(),
            space_gpu: SpaceGpu::default(),
            outputs: Vec::new(),
            diagnostics: Diagnostics::default(),
            theme: toml::Table::new(),
            session: Session::default(),
            control: Control::default(),
            display: Display::default(),
            hot_corners: HotCorners::default(),
            effects: Effects::default(),
            accessibility: Accessibility::default(),
            input_method: InputMethodChoice::default(),
            zoom: Zoom::default(),
            secrets: Secrets::default(),
            mouse: Mouse::default(),
            touchpad: Touchpad::default(),
            clock: Clock::default(),
            shortcuts: Default::default(),
            custom_shortcuts: Vec::new(),
        }
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            layout: String::new(),
            variant: String::new(),
            options: String::new(),
            repeat_delay: 400,
            repeat_rate: 30,
        }
    }
}

impl Default for Lock {
    fn default() -> Self {
        Self { command: Vec::new(), on_suspend: true }
    }
}

impl Default for Idle {
    fn default() -> Self {
        Self { lock_after: 600 }
    }
}

impl Default for Windows {
    fn default() -> Self {
        Self { snap_threshold: 12, edge_tiling: true, edge_tiling_px: 4, corner_px: 120, panel_margin: 10 }
    }
}

/// Debian's and Ubuntu's keyboard file (`keyboard(5)`): what the console
/// and X11 use, so a German keyboard types German at the lock screen too.
pub const SYSTEM_KEYBOARD: &str = "/etc/default/keyboard";

/// `XKBLAYOUT="de"`, `XKBVARIANT=""`, `XKBOPTIONS="..."` lines (quotes
/// optional, `#` comments) → a [`Keyboard`] with those three; `None` when
/// the file names no layout.
pub fn parse_system_keyboard(text: &str) -> Option<Keyboard> {
    let value = |key: &str| {
        text.lines().map(str::trim).filter(|l| !l.starts_with('#')).find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(|v| v.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
    };
    let layout = value("XKBLAYOUT").filter(|l| !l.is_empty())?;
    Some(Keyboard { layout, variant: value("XKBVARIANT").unwrap_or_default(), options: value("XKBOPTIONS").unwrap_or_default(), ..Keyboard::default() })
}

impl Keyboard {
    /// An empty layout takes `system`'s layout, variant and (when empty)
    /// options; a set layout is left alone.
    pub fn or_system(mut self, system: Option<&Keyboard>) -> Self {
        if let (true, Some(system)) = (self.layout.is_empty(), system) {
            self.layout = system.layout.clone();
            self.variant = system.variant.clone();
            if self.options.is_empty() {
                self.options = system.options.clone();
            }
        }
        self
    }
}

impl Config {
    /// #EDE-172 (P14, eDE's flip): a real session (the udev backend on a
    /// real screen, safe mode too) starts its helpers itself and gates the
    /// root token. Only `root`, the root-owned policy file
    /// ([`crate::consent::POLICY_PATH`]), may weaken that: its `[control]
    /// consent = false` and `[session] helpers = "units"` are followed.
    /// The person's own file (any process of theirs can write it) may turn
    /// them on, never off: its `false` and `"units"` are not followed, and
    /// say so in what this returns, the lines the compositor logs once.
    pub fn for_a_real_session(mut self, root: &crate::consent::Policy) -> (Self, Vec<String>) {
        let path = crate::consent::POLICY_PATH;
        let mut said = Vec::new();
        let person_helpers = self.session.helpers.take();
        let person_consent = self.control.consent.take();
        let helpers = if person_helpers == Some(Helpers::Compositor) { Helpers::Compositor } else { root.session.helpers.unwrap_or(Helpers::Compositor) };
        let consent = person_consent == Some(true) || root.control.consent.unwrap_or(true);
        if person_helpers == Some(Helpers::Units) && helpers != Helpers::Units {
            said.push(format!("[session] helpers = \"units\" in the person's compositor.toml is not followed: only {path} (root's) gives the helpers back to the units (#EDE-172)"));
        }
        if person_consent == Some(false) && consent {
            said.push(format!("[control] consent = false in the person's compositor.toml is not followed: only {path} (root's) turns the root token's gate off (#EDE-172)"));
        }
        if helpers == Helpers::Units {
            said.push(format!("[session] helpers = \"units\" ({path}): the session's units start the shell, the polkit agent, the portal and the services daemon (#EDE-172)"));
        }
        if !consent {
            said.push(format!("[control] consent = false ({path}): the root token works from any process of the person's (#EDE-172)"));
        }
        self.session.helpers = Some(helpers);
        self.control.consent = Some(consent);
        (self, said)
    }

    /// The system's keyboard ([`SYSTEM_KEYBOARD`]) for an empty `[keyboard]
    /// layout`: every path that loads a config goes through here (start,
    /// safe mode, reload).
    pub fn with_system_keyboard(mut self) -> Self {
        if self.keyboard.layout.is_empty() {
            let system = std::fs::read_to_string(SYSTEM_KEYBOARD).ok().and_then(|t| parse_system_keyboard(&t));
            self.keyboard = std::mem::take(&mut self.keyboard).or_system(system.as_ref());
        }
        self
    }

    /// `$XDG_CONFIG_HOME/arcos/compositor.toml`, else `~/.config/arcos/compositor.toml`.
    pub fn default_path() -> Option<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("arcos").join("compositor.toml"))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let cfg: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        cfg.background_rgba()?;
        if cfg.windows.panel_margin < 0 {
            return Err("[windows] panel_margin must be 0 or more".into());
        }
        for (name, percent) in [("cpu_quota", cfg.spaces.cpu_quota), ("memory_max", cfg.spaces.memory_max), ("space_memory_max", cfg.spaces.space_memory_max)] {
            if !(1..=100).contains(&percent) {
                return Err(format!("[spaces] {name} is a percentage from 1 to 100, got {percent}"));
            }
        }
        if !(cfg.space_gpu.device == "auto" || cfg.space_gpu.device == "software" || cfg.space_gpu.device.starts_with("/dev/dri/")) {
            return Err(format!("[space_gpu] device is \"auto\", \"software\" or a render node (/dev/dri/renderD128), got {:?}", cfg.space_gpu.device));
        }
        if cfg.spaces.tasks_max < 64 {
            return Err(format!("[spaces] tasks_max must be 64 or more, got {}", cfg.spaces.tasks_max));
        }
        if cfg.spaces.wrappers > 8 {
            return Err(format!("[spaces] wrappers is from 0 to 8, got {}", cfg.spaces.wrappers));
        }
        if cfg.spaces.max.is_some_and(|max| !(1..=32).contains(&max)) {
            return Err(format!("[spaces] max is from 1 to 32, got {}", cfg.spaces.max.unwrap_or_default()));
        }
        if !(1..=256).contains(&cfg.spaces.launches) {
            return Err(format!("[spaces] launches is from 1 to 256, got {}", cfg.spaces.launches));
        }
        for o in &cfg.outputs {
            if o.name.is_empty() {
                return Err("[[outputs]] needs a name".into());
            }
            if o.mode.as_deref().is_some_and(|m| parse_mode(m).is_none()) {
                return Err(format!("output {}: mode must be WxH or WxH@R, got {:?}", o.name, o.mode));
            }
            if o.scale.is_some_and(|s| !(0.5..=4.0).contains(&s)) {
                return Err(format!("output {}: scale must be between 0.5 and 4", o.name));
            }
            if o.transform.as_deref().is_some_and(|t| parse_transform(t).is_none()) {
                return Err(format!("output {}: transform is one of {}, got {:?}", o.name, TRANSFORM_NAMES.join(", "), o.transform));
            }
        }
        if cfg.outputs.iter().filter(|o| o.primary).count() > 1 {
            return Err("only one [[outputs]] entry may say primary = true".into());
        }
        for (table, speed) in [("mouse", cfg.mouse.speed), ("touchpad", cfg.touchpad.speed)] {
            if speed.is_some_and(|s| !(-1.0..=1.0).contains(&s)) {
                return Err(format!("[{table}] speed is from -1 to 1, got {}", speed.unwrap_or_default()));
            }
        }
        if let Some(method) = cfg.touchpad.scroll.as_deref().filter(|m| !ede_protocol::SCROLL_METHODS.contains(m)) {
            return Err(format!("[touchpad] scroll is one of {}, got {method:?}", ede_protocol::SCROLL_METHODS.join(", ")));
        }
        if ![12, 24].contains(&cfg.clock.hours) {
            return Err(format!("[clock] hours is 12 or 24, got {}", cfg.clock.hours));
        }
        crate::keymap::Keymap::new(&cfg)?;
        Ok(cfg)
    }

    /// The settings for output `name`, if listed.
    pub fn output(&self, name: &str) -> Option<&OutputSettings> {
        self.outputs.iter().find(|o| o.name == name)
    }

    /// Reads `path`; missing = defaults, unreadable or invalid = defaults plus
    /// the reason (logged by the caller).
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => match Self::parse(&text) {
                Ok(cfg) => (cfg, None),
                Err(e) => (Self::default(), Some(format!("{}: {e}", path.display()))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Self::default(), None),
            Err(e) => (Self::default(), Some(format!("{}: {e}", path.display()))),
        }
    }

    pub fn background_rgba(&self) -> Result<[f32; 4], String> {
        let hex = self.background.strip_prefix('#').unwrap_or(&self.background);
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("background must be #rrggbb, got {:?}", self.background));
        }
        let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap() as f32 / 255.0;
        Ok([ch(0), ch(2), ch(4), 1.0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_file_is_the_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn keys_override_only_what_they_name() {
        let cfg = Config::parse("background = \"#102030\"\n[windows]\nsnap_threshold = 0\n[keyboard]\nlayout = \"de\"\n").unwrap();
        assert_eq!(cfg.windows.snap_threshold, 0);
        assert!(cfg.windows.edge_tiling);
        assert_eq!(cfg.windows.panel_margin, 10, "the IDE look's default");
        assert_eq!(Config::parse("[windows]\npanel_margin = 0\n").unwrap().windows.panel_margin, 0);
        assert!(Config::parse("[windows]\npanel_margin = -1\n").is_err());
        assert_eq!(cfg.keyboard.layout, "de");
        assert_eq!(cfg.keyboard.repeat_rate, 30);
        let [r, g, b, a] = cfg.background_rgba().unwrap();
        assert_eq!(((r * 255.0).round(), (g * 255.0).round(), (b * 255.0).round(), a), (16.0, 32.0, 48.0, 1.0));
    }

    #[test]
    fn diagnostics_are_on_unless_switched_off() {
        assert!(Config::default().diagnostics.send);
        assert!(!Config::parse("[diagnostics]\nsend = false\n").unwrap().diagnostics.send);
    }

    #[test]
    fn the_theme_pages_table_does_not_invalidate_the_file() {
        let cfg = Config::parse("[keyboard]\nlayout = \"de\"\n[theme]\nbridge = false\nicons = \"Papirus-Dark\"\n").unwrap();
        assert_eq!(cfg.keyboard.layout, "de");
    }

    #[test]
    fn lock_idle_and_protected_apps() {
        let cfg = Config::parse("[lock]\ncommand = [\"swaylock\", \"-f\"]\n[idle]\nlock_after = 0\n[protected]\napp_ids = [\"org.example.Bank\"]\n").unwrap();
        assert_eq!(cfg.lock.command, ["swaylock", "-f"]);
        assert!(cfg.lock.on_suspend);
        assert_eq!(cfg.idle.lock_after, 0);
        assert_eq!(cfg.protected.app_ids, ["org.example.Bank"]);
    }

    /// #EDE-138: the person sets what agent spaces may take.
    #[test]
    fn spaces_take_half_of_the_machine_unless_the_person_says() {
        assert_eq!(Config::parse("").unwrap().spaces, Spaces { max: None, launches: 32, cpu_quota: 50, memory_max: 50, space_memory_max: 30, tasks_max: 4096, wrappers: 0 });
        let cfg = Config::parse("[spaces]\ncpu_quota = 25\nspace_memory_max = 10\nmax = 6\nlaunches = 64\n").unwrap();
        assert_eq!(cfg.spaces, Spaces { max: Some(6), launches: 64, cpu_quota: 25, space_memory_max: 10, ..Spaces::default() });
        assert_eq!(Config::parse("").unwrap().spaces.wrappers, 0, "app-wrappers.md 17.2: wrappers are off unless the person switches them on");
        assert_eq!(Config::parse("[spaces]\nwrappers = 2\n").unwrap().spaces.wrappers, 2);
        for wrong in ["cpu_quota = 0", "cpu_quota = 101", "memory_max = 0", "space_memory_max = 200", "tasks_max = 8", "cpu_weight = 3", "max = 0", "max = 33", "launches = 0", "launches = 1000", "wrappers = 9", "wrappers = -1"] {
            assert!(Config::parse(&format!("[spaces]\n{wrong}\n")).is_err(), "{wrong}");
        }
    }

    #[test]
    fn outputs_name_a_mode_a_scale_and_a_place() {
        let cfg = Config::parse("[[outputs]]\nname = \"DP-1\"\nmode = \"5120x2880@60\"\nscale = 2.0\nposition = [0, 0]\n[[outputs]]\nname = \"DP-2\"\nscale = 1.5\n").unwrap();
        assert_eq!(cfg.output("DP-1").unwrap().parsed_mode(), Some((5120, 2880, 60_000)));
        assert_eq!(cfg.output("DP-2").unwrap().scale, Some(1.5));
        assert!(cfg.output("HDMI-A-1").is_none());
        assert_eq!(parse_mode("1920x1080@59.94"), Some((1920, 1080, 59_940)));
        assert_eq!(parse_mode("1920x1080"), Some((1920, 1080, 0)));
        assert!(Config::parse("[[outputs]]\nname = \"DP-1\"\nmode = \"big\"\n").is_err());
        assert!(Config::parse("[[outputs]]\nname = \"DP-1\"\nscale = 9\n").is_err());
    }

    /// #EDE-317/318: a rotation and the primary output.
    #[test]
    fn outputs_take_a_transform_and_one_primary() {
        let cfg = Config::parse("[[outputs]]\nname = \"DP-1\"\ntransform = \"90\"\n[[outputs]]\nname = \"DP-2\"\nprimary = true\n").unwrap();
        assert_eq!(cfg.output("DP-1").unwrap().parsed_transform(), Some(smithay::utils::Transform::_90));
        assert!(!cfg.output("DP-1").unwrap().primary);
        assert!(cfg.output("DP-2").unwrap().primary);
        assert_eq!(cfg.output("DP-2").unwrap().parsed_transform(), None);
        for name in TRANSFORM_NAMES {
            assert_eq!(transform_name(parse_transform(name).unwrap()), name);
        }
        assert!(Config::parse("[[outputs]]\nname = \"DP-1\"\ntransform = \"45\"\n").is_err());
        assert!(Config::parse("[[outputs]]\nname = \"DP-1\"\nprimary = true\n[[outputs]]\nname = \"DP-2\"\nprimary = true\n").is_err());
    }

    /// #EDE-172 (P14, eDE's flip): in a real session the compositor starts
    /// the session's programs and the root token's gate is on. The person's
    /// file saying off is not followed (and said once); the root-owned
    /// policy file saying off is; the person's file may still turn them on
    /// over it. A test's or a nested compositor starts nothing and gates
    /// nothing unless asked to.
    #[test]
    fn a_real_session_takes_off_only_from_roots_file() {
        use crate::consent::Policy;
        let none = Policy::default();
        let (real, said) = Config::default().for_a_real_session(&none);
        assert_eq!((real.session.helpers(), real.control.consent(), said.len()), (Helpers::Compositor, true, 0));
        assert_eq!((Config::default().session.helpers(), Config::default().control.consent()), (Helpers::Units, false), "a test's or a nested compositor");
        let persons_off = Config::parse("[session]\nhelpers = \"units\"\n[control]\nconsent = false\n").unwrap();
        let (kept, said) = persons_off.clone().for_a_real_session(&none);
        assert_eq!((kept.session.helpers(), kept.control.consent()), (Helpers::Compositor, true), "the person's off is not followed");
        assert!(said.len() == 2 && said.iter().all(|line| line.contains("is not followed")), "{said:?}");
        let roots_off = Policy::parse("[control]\nconsent = false\n[session]\nhelpers = \"units\"\n").unwrap();
        let (off, said) = Config::default().for_a_real_session(&roots_off);
        assert_eq!((off.session.helpers(), off.control.consent()), (Helpers::Units, false), "root's off is followed");
        assert!(said.len() == 2 && said.iter().all(|line| !line.contains("is not followed")), "{said:?}");
        let (both, _) = persons_off.for_a_real_session(&roots_off);
        assert_eq!((both.session.helpers(), both.control.consent()), (Helpers::Units, false));
        let persons_on = Config::parse("[session]\nhelpers = \"compositor\"\n[control]\nconsent = true\n").unwrap();
        let (on, said) = persons_on.for_a_real_session(&roots_off);
        assert_eq!((on.session.helpers(), on.control.consent(), said.len()), (Helpers::Compositor, true, 0), "the person may turn them on over root's off");
        assert!(Config::parse("[session]\nhelpers = \"systemd\"\n").is_err());
        assert!(Policy::parse("[control]\nconsent = \"no\"\n").is_err());
    }

    #[test]
    fn the_input_method_is_one_of_two_or_none() {
        use ede_protocol::input_method::InputMethod;
        assert_eq!(Config::default().input_method.r#use, None);
        assert_eq!(Config::parse("[input_method]\nuse = \"fcitx5\"\n").unwrap().input_method.r#use, Some(InputMethod::Fcitx5));
        assert!(Config::parse("[input_method]\nuse = \"xim\"\n").is_err());
    }

    /// #AOS-15: an unset key is the device's own; a value out of range is no value.
    #[test]
    fn pointer_clock_and_shortcut_keys() {
        let cfg = Config::parse("[mouse]\nspeed = -0.27\n[touchpad]\nscroll = \"edge\"\ntap = true\n[clock]\nhours = 12\n[shortcuts]\n\"window.close\" = [\"LOGO+q\"]\n[[custom_shortcuts]]\nname = \"Files\"\ncommand = \"nemo\"\nkeys = [\"LOGO+e\"]\n").unwrap();
        assert_eq!((cfg.mouse.speed, cfg.mouse.natural_scroll), (Some(-0.27), None));
        assert_eq!((cfg.touchpad.scroll.as_deref(), cfg.touchpad.tap), (Some("edge"), Some(true)));
        assert_eq!((cfg.clock.hours, Config::default().clock.hours), (12, 24));
        assert_eq!(cfg.custom_shortcuts[0].command, "nemo");
        assert_eq!(Config::parse("[effects]\nanimations = false\n").unwrap().effects, Effects { animations: false, window_shadows: true });
        for wrong in [
            "[mouse]\nspeed = 1.5\n",
            "[touchpad]\nscroll = \"three\"\n",
            "[clock]\nhours = 13\n",
            "[shortcuts]\nnothing = []\n",
            "[shortcuts]\nlock = [\"l\"]\n",
            "[shortcuts]\nlock = [\"ALT+Tab\"]\n",
            "[[custom_shortcuts]]\nname = \"x\"\ncommand = \"x\"\nkeys = [\"HYPER+x\"]\n",
        ] {
            assert!(Config::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn typos_are_errors_not_silent_defaults() {
        assert!(Config::parse("[windows]\nsnap_treshold = 3\n").is_err());
        assert!(Config::parse("background = \"red\"\n").is_err());
        assert!(Config::parse("[lock]\ncomand = []\n").is_err());
    }

    #[test]
    fn a_broken_file_falls_back_and_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("compositor.toml");
        std::fs::write(&path, "windows = 3").unwrap();
        let (cfg, err) = Config::load(&path);
        assert_eq!(cfg, Config::default());
        assert!(err.unwrap().contains("compositor.toml"));
        let (cfg, err) = Config::load(&dir.path().join("missing.toml"));
        assert_eq!((cfg, err), (Config::default(), None));
    }

    #[test]
    fn the_system_keyboard_fills_an_empty_layout_only() {
        let debian = "# KEYBOARD CONFIGURATION FILE\n\nXKBMODEL=\"pc105\"\nXKBLAYOUT=\"de\"\nXKBVARIANT=\"\"\nXKBOPTIONS=\"grp:alt_shift_toggle\"\n\nBACKSPACE=\"guess\"\n";
        let system = parse_system_keyboard(debian).unwrap();
        assert_eq!((system.layout.as_str(), system.variant.as_str(), system.options.as_str()), ("de", "", "grp:alt_shift_toggle"));
        assert_eq!(parse_system_keyboard("XKBLAYOUT=us,de\nXKBVARIANT=,nodeadkeys\n").map(|k| (k.layout, k.variant)), Some(("us,de".into(), ",nodeadkeys".into())));
        assert_eq!(parse_system_keyboard("XKBMODEL=\"pc105\"\nXKBLAYOUT=\"\"\n"), None);
        assert_eq!(parse_system_keyboard(""), None);

        let unset = Keyboard::default().or_system(Some(&system));
        assert_eq!((unset.layout.as_str(), unset.options.as_str(), unset.repeat_delay), ("de", "grp:alt_shift_toggle", 400));
        let set = Keyboard { layout: "us".into(), ..Keyboard::default() }.or_system(Some(&system));
        assert_eq!((set.layout.as_str(), set.variant.as_str(), set.options.as_str()), ("us", "", ""), "a configured layout wins");
        assert_eq!(Keyboard::default().or_system(None).layout, "", "no file: xkb's default");
    }
}
