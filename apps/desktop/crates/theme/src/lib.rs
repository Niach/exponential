//! `theme` — the Exponential Dark theme (masterplan-v3 §3.1 / §4.3 / §4.4).
//!
//! `src/tokens.generated.rs` (emitted from `@exp/design-tokens`, COMMITTED,
//! drift-guarded in CI) holds the palette as [`Srgb8`] byte structs. This
//! hand-written `lib.rs` owns the `Srgb8 → gpui::Rgba → Hsla` bridge and the
//! builder that assembles the gpui-component [`ThemeColor`] programmatically
//! from those consts. The design tokens are the single source of truth — there
//! is no hand-authored theme JSON (§4.3: the web tokens are OKLCH, which the
//! JSON theme parser cannot read).
//!
//! Bootstrap contract (§3.6 — ORDER IS LOAD-BEARING):
//!
//! ```ignore
//! gpui_component::init(cx);          // installs the ThemeRegistry + Theme globals
//! theme::init(cx);                   // = Theme::change(Dark) THEN apply_exponential_dark
//! ```
//!
//! `Theme::change` → `apply_config` reassigns BOTH `theme.colors` and
//! `theme.tokens` from the stock dark `ThemeConfig`, so it clobbers any palette
//! set before it. [`init`] therefore forces dark FIRST, then overwrites colors
//! and rebuilds tokens.
//!
//! #EXP-2976: every colour token holds a dark and a light value ([`Token`]);
//! [`mode`] picks. A process starts dark and only the IDE ever calls
//! [`set_mode`], so arcOS, the ARC and the tray stay as they are. Never call
//! gpui-component's `sync_system_appearance`: it installs the stock palette.

pub use eui_core::theme::Mode;
use gpui::{px, App, Hsla, Rgba};
use gpui_component::theme::{Colorize as _, Theme, ThemeColor, ThemeMode, ThemeTokens};

/// An sRGB color as explicit named bytes (masterplan-v3 §2.4). Emitted-into by
/// the design-tokens generator; sidesteps gpui's `rgb(0xRRGGBB)` vs
/// `rgba(0xRRGGBBAA)` byte-order hazard entirely.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Srgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Srgb8 {
    /// Bridge to gpui's float-channel [`Rgba`] (0.0..=1.0 per channel).
    pub const fn to_rgba(self) -> Rgba {
        Rgba {
            r: self.r as f32 / 255.,
            g: self.g as f32 / 255.,
            b: self.b as f32 / 255.,
            a: self.a as f32 / 255.,
        }
    }

    /// Bridge to gpui's [`Hsla`] (what every `ThemeColor` field holds).
    pub fn to_hsla(self) -> Hsla {
        self.to_rgba().into()
    }
}

impl From<Srgb8> for Rgba {
    fn from(c: Srgb8) -> Self {
        c.to_rgba()
    }
}

impl From<Srgb8> for Hsla {
    fn from(c: Srgb8) -> Self {
        c.to_hsla()
    }
}

/// #EXP-2976: one colour token, a value per appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token {
    pub dark: Srgb8,
    pub light: Srgb8,
}

impl Token {
    /// The value in `mode`.
    pub const fn at(self, mode: Mode) -> Srgb8 {
        match mode {
            Mode::Dark => self.dark,
            Mode::Light => self.light,
        }
    }

    /// The value in the app's current [`mode`].
    pub fn to_rgba(self) -> Rgba {
        self.at(mode()).to_rgba()
    }

    /// The value in the app's current [`mode`].
    pub fn to_hsla(self) -> Hsla {
        self.at(mode()).to_hsla()
    }
}

impl From<Token> for Hsla {
    fn from(token: Token) -> Self {
        token.to_hsla()
    }
}

/// The appearance this process paints in (dark until [`set_mode`]); the genUI
/// surfaces (eui-gpui) read the same one.
pub fn mode() -> Mode {
    eui_core::theme::host_mode()
}

/// Is the app painting light?
pub fn is_light() -> bool {
    mode() == Mode::Light
}

/// Paint the whole app in `mode` from the next frame on.
pub fn set_mode(mode: Mode, cx: &mut App) {
    if self::mode() == mode {
        return;
    }
    eui_core::theme::set_host_mode(mode);
    apply(cx);
    cx.refresh_windows();
}

pub mod tokens {
    include!("tokens.generated.rs");
}

pub mod genui;
pub mod motion;
pub mod terminal;

use tokens as t;

/// Base font size — the app's rem (§4.4 knob 1).
///
/// EXP-723: this now EQUALS the web's `text-sm` (14px), the size the web app's
/// own chrome is set in, so the two products read at the same density instead
/// of the IDE running a notch tighter. Every rem-derived metric in the app
/// (gpui-component's control sizing, `controls.rs`, the tab-strip measurers)
/// scales off this one number. SLOP-18: read from the shared type scale
/// (`typography::size::SM`; tokens.json `type.baseSize` is the web's 16px
/// root, not the component base).
pub const FONT_SIZE_PX: f32 = t::typography::size::SM;

/// #EDE-278 — the window's rem: the web's 16px root (genUI
/// `$type.size.base`), NOT the body text. gpui's rem helpers (`gap_2`,
/// `px_3`, `text_xs`, `rounded_md`) and gpui-component's controls are
/// Tailwind/shadcn's rem multiples; at the old rem = [`FONT_SIZE_PX`] every
/// one painted 12.5% under the web's pixel (`gap_2` 7px, `text_xs` 10.5px,
/// `text_sm` 12.25px). Body text stays [`FONT_SIZE_PX`] (the vendored Root
/// sizes it from `theme.font_size`, PATCHES.md #EDE-278).
pub const REM_PX: f32 = t::typography::BASE_SIZE;

/// EXP-877 — Anthropic's brand orange, the ONE place the tab strip's Claude
/// group mark is tinted. NOT a design token: the token file is the product's
/// palette, and this is somebody else's mark, carried literally (the desktop
/// brand assets in `assets/icons/claude.svg` are hand-maintained for the same
/// reason). Codex has no counterpart — its mark rides the current text colour.
/// #EXP-1764: EXACTLY `#D97757` (icons.json `brand-claude`'s fill, what
/// genUI parses), not the rounded hsl(14.8, 63.1 %, 59.6 %), which drew a
/// level of green apart on the mark's antialiased edge.
pub const CLAUDE_BRAND: Hsla = Hsla {
    h: 32. / 780.,
    s: 130. / 206.,
    l: 152. / 255.,
    a: 1.,
};

/// Build the full Exponential Dark palette as a gpui-component [`ThemeColor`].
///
/// Starts from the component's stock dark palette, then overwrites EVERY field
/// (§4.3: "leave none defaulted so the look is fully ours") from the generated
/// tokens. Two kinds of mapping are in play:
///
/// 1. **Direct token fields** — the 22 `palette` consts map 1:1 onto their
///    shadcn-named `ThemeColor` fields.
/// 2. **Derived fields** — `ThemeColor` carries ~90 more fields than the web
///    theme (hover/active states, buttons, lists, tables, tabs, charts, …).
///    Where the web has a concrete surface, we mirror it (documented inline
///    against the web component/class). Where it does not, we apply
///    gpui-component's own dark-mode derivation formulas from
///    `theme/schema.rs::apply_config` — the sanctioned fallbacks for themes
///    that only define base colors — so widgets look native to the component
///    set while staying token-locked.
///
/// §4.3 note: there is NO `card`/`card_foreground` field on `ThemeColor`; the
/// generated `CARD` token (web's `#171717` card surface) maps onto the desktop
/// chrome surfaces that play that role (`tab_bar`, `title_bar`, `status_bar`,
/// `tiles`). The `list`/`list_head` fields that tokens.json lacks map from the
/// real web issue-list surfaces (see inline notes).
pub fn exponential_dark() -> ThemeColor {
    exponential(Mode::Dark)
}

/// [`exponential_dark`] in either appearance. The light palette is the same
/// mapping over the light values; where a DERIVED colour only works on a dark
/// ground (a pressed fill, the selection, the switch), it says so inline.
pub fn exponential(mode: Mode) -> ThemeColor {
    let light = mode == Mode::Light;
    let token = |token: Token| token.at(mode).to_hsla();
    // ThemeColor::dark() returns Arc<Self>; ThemeColor is Copy, so deref-copy it.
    let mut c = if light { *ThemeColor::light() } else { *ThemeColor::dark() };

    let transparent = Hsla::transparent_black();
    // gpui-component's dark-mode derivation constants (schema.rs::apply_config).
    let active_darken = if light { 0.1 } else { 0.2 };
    let hover_opacity = 0.9;

    // #EDE-278: every field genUI's theme names is READ from it
    // (`genui::color`), the one palette eui-gpui paints surfaces with; the
    // design-token twins are pinned byte-equal in `genui::tests`.
    let g = |name: &str| genui::srgb_in(mode, name).to_hsla();
    let bg = g("background");
    let fg = g("foreground");
    let border = g("border"); // white @ 10% — matches web `--border`
    // white @ 15% — the web `--input` token. It stays the GHOST BUTTON
    // formula's base below; the input FIELD chrome no longer reads it
    // (EXP-698 — see `c.input`).
    let input = g("input");
    let primary = g("primary");
    let primary_foreground = g("primaryForeground");
    let secondary = token(t::SECONDARY);
    let accent = token(t::ACCENT);
    let muted_foreground = g("mutedForeground");
    let danger = g("destructive");
    let green = g("success");
    let red = token(t::RED);
    let blue = g("info");
    let yellow = g("warning");

    // ---- Core surfaces (direct 1:1 token fields) ----------------------------
    c.background = bg;
    c.foreground = fg;
    c.border = border;
    // EXP-698 — the text FIELD is a glass field now: `theme.input` becomes the
    // glass CARD stroke, byte-equal to the hairline a `glass_card` /
    // `glass_pill` wears (white 10%, down from the web `--input` white 15%).
    //
    // `theme.input` is NOT input-only, so this moves more than the text
    // fields. Everything gpui-component paints from it drops to the same card
    // hairline: `Input`/`Textarea`/`NumberInput`/`OtpInput` borders, the
    // unchecked `Checkbox` and `Radio` borders, `Select` / `Combobox` /
    // `DatePicker` trigger borders, and the `Default`-variant `Button` border
    // (`ButtonVariant::border_color` reads `theme.input` for that one
    // variant). That is the intended end state — every control edge in the
    // app is now the ONE glass card stroke — but it is why this line is worth
    // more than a token swap's usual attention. Fills are untouched:
    // `c.button*` below still derives from the local `input` binding (the web
    // `--input` value), so ghost/default button surfaces do not move.
    //
    // There is no separate input-BACKGROUND field to set. `input_background()`
    // is a DERIVED METHOD on gpui-component's `Theme`, not a field:
    // `input.mix_oklab(transparent, 0.3)`, and that mix weights SELF by the
    // factor (`a = self.a * factor + other.a * (1 - factor)`), so the enabled
    // fill is 30% of the border's alpha — white ~3.1% here, down from ~4.5%.
    // The DISABLED fill is `input.mix_oklab(transparent, 0.8)` then
    // `.opacity(0.5)`, i.e. 40% of the alpha == white ~4.1%: still painted,
    // and still BRIGHTER than the enabled fill, which is the upstream
    // relationship and the only thing that has to hold for a disabled field
    // to stay legible. The theme exposes no hook to set either fill
    // independently (only `highlight_theme.style.editor_background`, which
    // covers the CODE EDITOR mode alone), so the stroke is what this knob
    // buys — and the stroke is the half you actually see.
    c.input = token(t::glass::STROKE_CARD);
    // EXP-594: the indigo brand accent is retired — focus rings return to the
    // neutral RING token (web `--ring` parity; it also drives the scrollbar
    // thumb below).
    c.ring = g("ring");
    c.muted = token(t::MUTED);
    c.muted_foreground = muted_foreground;
    // EXP-811: `accent` is what gpui-component paints EVERY menu item hover
    // and keyboard selection with (`menu_item.rs`), plus SearchableList rows,
    // calendar days and pressed toggles. The web token is an opaque
    // `#262626`, which over the `#252525` opaque popover is invisible — so on
    // the desktop the accent IS the glass active fill: the one hover/selected
    // wash every list row, tab and chip already wears.
    c.accent = g("accent");
    c.accent_foreground = g("accentForeground");
    // EXP-697: popovers and dropdown menus wear the mobile GLASS MENU fill —
    // the card glass tint composited over the opaque popover surface, i.e.
    // white 6% over #171717 == #252525. Android spells the same value
    // `GlassTokens.OpaqueCardFill` (`ui/theme/Glass.kt`) and iOS derives it in
    // `GlassMenu.swift`; the generator does not own it on any platform, so it
    // is computed here from the same two tokens rather than hard-coded.
    // Opaque on purpose: gpui has no in-scene backdrop blur, so a translucent
    // menu would show the list scrolling underneath it.
    // #EDE-278: genUI's `$color.popover` IS that composite (#252525).
    c.popover = g("popover");
    c.popover_foreground = g("popoverForeground");

    // ---- Primary / secondary (+ derived hover/active) -----------------------
    c.primary = primary;
    c.primary_foreground = primary_foreground;
    c.primary_hover = bg.blend(primary.opacity(hover_opacity));
    c.primary_active = primary.darken(active_darken);
    c.secondary = secondary;
    c.secondary_foreground = token(t::SECONDARY_FOREGROUND);
    c.secondary_hover = bg.blend(secondary.opacity(hover_opacity));
    c.secondary_active = secondary.darken(active_darken);

    // ---- Sidebar (direct tokens; accent-fg/primary derived like web) --------
    c.sidebar = token(t::SIDEBAR);
    c.sidebar_foreground = token(t::SIDEBAR_FOREGROUND);
    // EXP-811: same story for gpui-component's own SidebarMenu items.
    c.sidebar_accent = c.accent;
    // web --sidebar-accent-foreground == --accent-foreground in the zinc theme
    c.sidebar_accent_foreground = token(t::ACCENT_FOREGROUND);
    c.sidebar_border = token(t::SIDEBAR_BORDER);
    // web --sidebar-primary(-foreground) == --primary(-foreground) in dark zinc
    c.sidebar_primary = primary;
    c.sidebar_primary_foreground = primary_foreground;

    // ---- Buttons (component dark formulas; ghost/base button = input mixes) -
    c.button = input.mix_oklab(transparent, 0.3);
    c.button_foreground = fg;
    c.button_hover = input.mix_oklab(transparent, 0.5);
    c.button_active = input.mix_oklab(transparent, 0.7);
    c.button_primary = primary;
    c.button_primary_foreground = primary_foreground;
    c.button_primary_hover = c.primary_hover;
    c.button_primary_active = c.primary_active;
    // #EDE-278: THE secondary button = genUI's `secondary` recipe — the glass
    // card fill (`$color.secondary`), hover/pressed on `$color.accent` like
    // its outline twin — not the opaque `#262626` web-shadcn chip. `secondary`
    // itself stays opaque: it is what solid fills (avatars, skeleton rings)
    // paint under content.
    c.button_secondary = g("secondary");
    c.button_secondary_foreground = g("secondaryForeground");
    c.button_secondary_hover = c.accent;
    c.button_secondary_active = c.accent;

    // ---- Danger (web `--destructive`; white text like web destructive btn) --
    c.danger = danger;
    c.danger_foreground = if light { gpui::white() } else { fg };
    c.danger_hover = bg.blend(danger.opacity(hover_opacity));
    c.danger_active = danger.darken(active_darken);
    // EXP-1554: THE destructive button = the eUI `destructive` recipe
    // (`bg-destructive text-white dark:bg-destructive/60`), FILLED — never the
    // tinted chip (destructive at 20% under red text) it used to be.
    // Light has the full red (60 % of it under white text would not read).
    c.button_danger = if light { danger } else { danger.mix_oklab(transparent, 0.6) };
    c.button_danger_foreground = gpui::white();
    c.button_danger_hover = if light { c.danger_hover } else { danger.mix_oklab(transparent, 0.7) };
    c.button_danger_active = if light { c.danger_active } else { danger.mix_oklab(transparent, 0.8) };

    // ---- Success / info / warning (no web tokens; semantic accents + the
    //      component's own derivation formulas). info uses BLUE — tokens carry
    //      no cyan, and blue is the web's informational accent. ---------------
    c.success = green;
    c.success_foreground = primary_foreground;
    c.success_hover = bg.blend(green.opacity(hover_opacity));
    c.success_active = green.darken(active_darken);
    c.button_success = green.mix_oklab(transparent, 0.2);
    c.button_success_foreground = green;
    c.button_success_hover = green.mix_oklab(transparent, 0.3);
    c.button_success_active = green.mix_oklab(transparent, 0.4);
    c.info = blue;
    c.info_foreground = primary_foreground;
    c.info_hover = bg.blend(blue.opacity(hover_opacity));
    c.info_active = blue.darken(active_darken);
    c.button_info = blue.mix_oklab(transparent, 0.2);
    c.button_info_foreground = blue;
    c.button_info_hover = blue.mix_oklab(transparent, 0.3);
    c.button_info_active = blue.mix_oklab(transparent, 0.4);
    c.warning = yellow;
    c.warning_foreground = primary_foreground;
    c.warning_hover = bg.blend(yellow.opacity(hover_opacity));
    // NB: warning_active blends with background in the component formula
    // (unlike the other *_active) — copied exactly.
    c.warning_active = bg.blend(yellow.darken(active_darken));
    c.button_warning = yellow.mix_oklab(transparent, 0.2);
    c.button_warning_foreground = yellow;
    c.button_warning_hover = yellow.mix_oklab(transparent, 0.3);
    c.button_warning_active = yellow.mix_oklab(transparent, 0.4);

    // ---- Lists — glass surfaces (EXP-269, GlassTheme parity). Transparent
    //      rows sit directly on the page gradient (the opaque
    //      `.bg(colors.list)` panel paints become no-ops); hover = row fill,
    //      selection = active fill + active stroke — the exact mobile
    //      row/section/active alphas. EXP-285: headers are transparent too —
    //      ONE glassy surface, no grey band between groups and content. -------
    c.list = transparent;
    c.list_head = transparent;
    c.list_hover = token(t::glass::FILL_ROW);
    c.list_even = transparent; // web has no row striping
    c.list_active = token(t::glass::FILL_ACTIVE);
    c.list_active_border = token(t::glass::STROKE_ACTIVE);

    // ---- Tables mirror the list surfaces (component's own fallback rule) ----
    c.table = c.list;
    c.table_head = c.list_head;
    c.table_head_foreground = muted_foreground;
    c.table_hover = c.list_hover;
    c.table_even = c.list_even;
    c.table_active = c.list_active;
    c.table_active_border = c.list_active_border;
    c.table_foot = c.list_head;
    c.table_foot_foreground = muted_foreground;
    c.table_row_border = border;

    // ---- Tabs — web filter-bar pills (issue-filter-bar.tsx): active =
    //      `bg-accent text-foreground`, inactive = transparent +
    //      `text-muted-foreground`. tab_bar is desktop-only dock chrome → the
    //      web card surface (also gpui-component's stock-dark intent);
    //      segmented = web `bg-muted`. ------------------------------------------
    c.tab = transparent;
    c.tab_foreground = muted_foreground;
    c.tab_active = token(t::glass::FILL_ACTIVE);
    c.tab_active_foreground = fg;
    c.tab_bar = transparent; // glass: tab strips float on the gradient
    c.tab_bar_segmented = token(t::glass::FILL_CARD);

    // ---- Window chrome — glass (EXP-269): the titlebar/status bar are
    //      transparent strips over the page gradient. EXP-277 drops the
    //      hairline strokes between chrome and content — the bars and the
    //      panels below read as one blended surface; the Linux CSD frame
    //      keeps the strong active stroke. -------------------------------------
    c.title_bar = transparent;
    c.title_bar_border = transparent;
    c.status_bar = transparent;
    c.status_bar_border = transparent;
    c.window_border = token(t::glass::STROKE_ACTIVE); // Linux CSD only

    // ---- Overlay / selection / caret ----------------------------------------
    // web dialog overlay is `bg-black/60` (@exp/ui dialog.tsx)
    c.overlay = gpui::black().opacity(0.6);
    // text selection: white-alpha primary (EXP-594 — the glass selection
    // wash; 0.25 keeps the selected glyphs legible over dark surfaces)
    c.selection = primary.opacity(if light { 0.16 } else { 0.25 });
    // web caret is currentColor → foreground (component fallback uses primary;
    // same near-white family, foreground is the web-true pick)
    c.caret = fg;

    // ---- Remaining component surfaces (dark formulas, token-locked) ---------
    // (accordion_hover was dropped upstream in the EXP-519 pin bump — hover now
    // derives from the base accordion color inside the component.)
    c.accordion = bg;
    c.group_box = bg.blend(secondary.opacity(0.3));
    c.group_box_foreground = fg;
    c.description_list_label = bg.blend(border.opacity(0.2));
    c.description_list_label_foreground = muted_foreground;
    // EXP-594: interaction accents are white/glass (the indigo brand accent
    // is retired; primary stays near-white for buttons).
    c.drag_border = fg.opacity(0.65);
    c.drop_target = token(t::glass::FILL_ACTIVE);
    // Links are BODY TEXT — full foreground white (the component underlines
    // them, which carries the affordance); hover brightens to pure white and
    // the pressed state dims, so the three states stay distinct.
    //
    // #EDE-278: links wear genUI's `$color.link` (web `--link`, the markdown
    // and editor link ink on every other platform), not body white.
    let link = g("link");
    c.link = link;
    c.link_hover = if light { link.darken(0.1) } else { link.lighten(0.1) };
    c.link_active = link.opacity(0.8);
    c.progress_bar = primary;
    // web skeleton is `bg-accent` (@exp/ui skeleton.tsx) — the opaque
    // web token, not the glass accent above: a skeleton is a placeholder
    // fill, not a hover.
    c.skeleton = accent;
    // scrollbar: transparent track (stock-dark behavior — a solid track would
    // stripe the #171717 sidebar/popover surfaces); thumb from RING so it is
    // token-locked and visible on every surface
    c.scrollbar = transparent;
    c.scrollbar_thumb = token(t::RING).opacity(0.7);
    c.scrollbar_thumb_hover = token(t::RING);
    // slider: filled bar = near-white primary (EXP-594), thumb = background
    // (the dark thumb reads on the white bar)
    c.slider_bar = primary;
    c.slider_thumb = bg;
    // switch: single thumb token serves checked (primary, near-white) AND
    // unchecked tracks, so the thumb must be dark → background (stock-dark
    // scheme). The unchecked track lightens MUTED toward stock's neutral-700 so
    // the dark thumb stays visible on it.
    // Light: genUI's own track and thumb (#EXP-2941: the off track must stay
    // visible on a hovered row); white reads on the near-black checked track.
    c.switch = if light { g("switchTrack") } else { token(t::MUTED).lighten(0.15) };
    c.switch_thumb = bg;

    // ---- Charts — genUI's `$color.chart1..5` (web `--chart-*`, #EDE-278) ----
    c.chart_1 = g("chart1");
    c.chart_2 = g("chart2");
    c.chart_3 = g("chart3");
    c.chart_4 = g("chart4");
    c.chart_5 = g("chart5");
    c.chart_bullish = green;
    c.chart_bearish = red;

    // ---- Base ANSI-ish colors (semantic tokens + component light-variant
    //      formula). magenta/cyan have no design token and no product surface —
    //      they keep the stock dark values (documented intentional inherit;
    //      charts-only in gpui-component). ------------------------------------
    c.red = red;
    c.red_light = bg.blend(red.opacity(0.8));
    c.green = green;
    c.green_light = bg.blend(green.opacity(0.8));
    c.blue = blue;
    c.blue_light = bg.blend(blue.opacity(0.8));
    c.yellow = yellow;
    c.yellow_light = bg.blend(yellow.opacity(0.8));
    // c.magenta / c.cyan (+ _light): intentionally stock — see note above.

    c
}

/// Overwrite the global gpui-component [`Theme`] with the current [`mode`]'s
/// Exponential palette + compact density (§4.3 / §4.4).
///
/// MUST run AFTER `gpui_component::init(cx)` and after the theme global exists
/// — `Theme::change` reassigns both `theme.colors` and
/// `theme.tokens` from the stock config and would clobber this palette if it
/// ran later. Use [`init`] for the correctly-ordered pair.
fn apply_exponential(cx: &mut App) {
    let mode = mode();
    let colors = exponential(mode);
    let theme = Theme::global_mut(cx);
    theme.mode = component_mode(mode);
    theme.colors = colors;
    // MUST rebuild tokens whenever colors change, else half the widgets (which
    // read theme.tokens, not theme.colors) desync from the palette.
    theme.tokens = ThemeTokens::from(&colors);

    // Web-parity type: the web app renders `"Inter", ui-sans-serif, …`
    // (packages/ui/src/styles.css). The app shell embeds the Inter TTFs via its
    // AssetSource and registers them with `cx.text_system().add_fonts(...)`
    // BEFORE any window opens (§3.2 — no runtime font path), so the family is
    // always resolvable. Mono stays the component's platform default (web's
    // mono stack is ui-monospace/system too); the TERMINAL grid uses its own
    // bundled JetBrains Mono family (`terminal::FONT_FAMILY`, §6.9).
    theme.font_family = genui::family("sans").into();
    // Compact density (§4.4): base font one notch under web's 14px text-sm;
    // radius from the generated token scale — EXP-269 glass ladder: general
    // controls take the mobile row radius (MD = 10), Dialog/Notification
    // chrome the section radius (LG = 12).
    // #EDE-278: rem, body text and radii are genUI's `$type.size.base`,
    // `$type.size.sm`, `$radius.md` / `$radius.lg`.
    theme.font_size = px(genui::number_type_size("sm"));
    theme.rem_size = Some(px(genui::number_type_size("base")));
    theme.radius = px(genui::number("radius", "md"));
    theme.radius_lg = px(genui::number("radius", "lg"));
    // Inline code/mono runs match the terminal's bundled JetBrains Mono
    // (EXP-269 — beats the platform-default mono for glass-dark contrast; the
    // TTFs are embedded by the app shell alongside Inter).
    theme.mono_font_family = genui::family("mono").into();
    // window.refresh() on the next frame / first window open picks up the new
    // palette — no live window exists at bootstrap time.
}

/// EXP-277: how far the desktop lifts the gradient's top stop toward the
/// bottom stop. The token `BACKGROUND_TOP` (#09090B) is near-black and read as
/// a hard band behind the titlebar against the white-alpha panel washes below;
/// mixing 60% toward `BACKGROUND_BOTTOM` (≈ #121215) blends chrome and panels
/// into one surface. Desktop-only presentation — the token values stay
/// mobile-verbatim in tokens.json, and web/mobile keep the full ramp.
const GRADIENT_TOP_MIX: f32 = 0.6;

/// Channel-wise sRGB lerp used to derive the desktop gradient's top stop.
fn mix_rgba(a: Rgba, b: Rgba, k: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

/// The desktop gradient's top stop as raw sRGB (the lerp endpoint that both
/// [`blended_background_top`] and [`background_gradient_color_at`] start from).
fn blended_background_top_rgba() -> Rgba {
    mix_rgba(
        t::glass::BACKGROUND_TOP.to_rgba(),
        t::glass::BACKGROUND_BOTTOM.to_rgba(),
        GRADIENT_TOP_MIX,
    )
}

/// The desktop gradient's top stop: `BACKGROUND_TOP` mixed
/// [`GRADIENT_TOP_MIX`] of the way toward `BACKGROUND_BOTTOM`.
pub fn blended_background_top() -> Hsla {
    blended_background_top_rgba().into()
}

/// The SOLID color of [`background_gradient`] at vertical fraction `t` (0 =
/// window top, 1 = window bottom).
///
/// EXP-285 dropped the opaque fills so everything sits on the one page
/// gradient — but an element that genuinely must occlude what is behind it
/// (the terminal's IME composition underlay, which covers the grid cells the
/// composition text overlays) still needs an OPAQUE paint. Stamping a flat
/// `palette.background` there banded visibly against the ramp; this samples
/// the ramp at the quad's own y instead, so the occluder disappears into the
/// page. `t` is clamped, so a caller passing a NaN/─ve ratio still gets the
/// top stop rather than a garbage color.
///
/// EXP-290 made the painted gradient translucent ([`glass_ground_alpha`]);
/// this sampler stays FULLY OPAQUE on purpose — an occluder that lets the cells
/// behind it through is not an occluder. It therefore reads slightly more solid
/// than the page it sits on, which is the correct trade for one IME quad.
pub fn background_gradient_color_at(t: f32) -> Hsla {
    let k = if t.is_finite() { t.clamp(0., 1.) } else { 0. };
    mix_rgba(
        blended_background_top_rgba(),
        t::glass::BACKGROUND_BOTTOM.to_rgba(),
        k,
    )
    .into()
}

/// Whether this platform really puts a BLURRED backdrop behind a non-opaque
/// window — the precondition for the EXP-290 glass look. Translucency without
/// blur is not glass: it is a sharp, unsmeared ghost of the desktop showing
/// through the page (EXP-293 — wallpaper icons and filenames were legible
/// through the Linux sidebar), so where this is false the page paints FULLY
/// OPAQUE and the glass reduces to the web's subtle top→bottom gradient.
///
/// The three platform answers, at the pinned gpui rev:
/// - **macOS: yes.** `WindowBackgroundAppearance::Blurred` installs a real
///   `NSVisualEffectView` behind the window (`gpui_macos::window`).
/// - **Windows: no.** Our windows deliberately stay `Opaque` (its `Blurred` is
///   the legacy `ACCENT_ENABLE_BLURBEHIND`, a non-opaque window loses ClearType,
///   and the DirectX renderer clears an Opaque target to WHITE — a translucent
///   page there washes out instead of revealing anything).
/// - **Linux: no.** The X11 backend has no blur code at all, and gpui's
///   Wayland blur is an OPTIONAL `org_kde_kwin_blur_manager` bind that we
///   cannot detect: EXP-1135 saw raw, unblurred transparency on Wayland under
///   the old KDE env probe. Transparency without blur is never acceptable, so
///   Linux paints opaque everywhere (its windows stay `Transparent` only for
///   the CSD shadow margins).
pub fn blur_backdrop_available() -> bool {
    cfg!(target_os = "macos")
}

/// EXP-767: how opaque the page paints — ONE value for the whole window
/// ground. The rail, the settings nav, the decoration band and the cutout
/// panel's margins all sit on this one ramp; no column is glassier or
/// brighter than the one next to it.
///
/// History: EXP-293 made the rail "the glass column" (0.72) beside a nearly
/// solid content column (0.96), the Finder idiom, and EXP-303 restored that
/// split after the layering broke. Once EXP-723 floated the content as a
/// card, the split read as a second, glassier grey next to the ground with
/// a hard seam where the two columns met. The web has ONE ground and the
/// sidebar sits on it implicitly; the desktop now does the same, so the
/// only brightness step left is the cutout panel's own wash.
///
/// 0.96 is the reviewed content value (0.88 through 0.98 were tried once the
/// REAL macOS blur landed — a working backdrop makes even a tiny bleed read
/// strongly). 1.0 without a real blur backdrop ([`blur_backdrop_available`]):
/// everywhere but macOS the page stays fully opaque.
pub fn glass_ground_alpha() -> f32 {
    if blur_backdrop_available() {
        0.96
    } else {
        1.0
    }
}

/// The glass page background (EXP-269): the mobile `AppBackground` gradient —
/// top to bottom, at [`glass_ground_alpha`]. Paint it ONCE on the root
/// content element of every window (the Shell root, undocked windows,
/// dialogs, the login + update-required surfaces); everything above it is
/// transparent or a white-alpha glass fill so the ramp shows through.
/// EXP-277 softens the desktop's top stop (see [`blended_background_top`]) so
/// the titlebar band no longer steps hard against the content panels.
///
/// EXP-767: the Shell window paints this on its ROOT, under the rail column
/// and the content column alike — never per column (the old
/// `sidebar_background_gradient` at its own alpha is gone), and never
/// stacked (EXP-303: two stacked translucent gradients do not composite to
/// the intended alpha — the page reads opaque).
///
/// EXP-290/EXP-293: the stops carry the alpha — the ONE place the window
/// turns translucent. It pairs with `WindowBackgroundAppearance::Blurred` on
/// the window itself; without the blur this would just be a smeared raw
/// desktop (hence [`blur_backdrop_available`]), and without the alpha the
/// blur would be invisible behind an opaque page. Deliberately NOT applied to
/// [`background_gradient_color_at`], which must stay an opaque occluder.
pub fn background_gradient() -> gpui::Background {
    let (top, bottom) = background_gradient_stops();
    gpui::linear_gradient(
        180.,
        gpui::linear_color_stop(top, 0.),
        gpui::linear_color_stop(bottom, 1.),
    )
}

/// The page gradient's stop colors as painted (top, bottom) — the exact pair
/// [`background_gradient`] hands gpui, factored out because `Background`'s
/// fields are private at the pinned gpui rev, so the EXP-290/EXP-293 alpha
/// contract is otherwise untestable.
pub fn background_gradient_stops() -> (Hsla, Hsla) {
    let alpha = glass_ground_alpha();
    (
        blended_background_top().opacity(alpha),
        t::glass::BACKGROUND_BOTTOM.to_hsla().opacity(alpha),
    )
}

fn component_mode(mode: Mode) -> ThemeMode {
    match mode {
        Mode::Dark => ThemeMode::Dark,
        Mode::Light => ThemeMode::Light,
    }
}

/// The current [`mode`]'s stock theme, then ours over it.
fn apply(cx: &mut App) {
    Theme::change(component_mode(mode()), None, cx);
    apply_exponential(cx);
    Theme::update(cx, |theme| theme.cursor_blink = CARET);
}

/// One-call bootstrap entry (§3.6): the stock theme, then the
/// Exponential palette over it. ORDER IS LOAD-BEARING — `Theme::change` installs the
/// Theme global (if missing) and resets colors AND tokens from the stock dark
/// config, so it must run first.
///
/// Call AFTER `gpui_component::init(cx)`, BEFORE opening any window.
/// The palette is [`mode`]'s; [`set_mode`] changes it later.
pub fn init(cx: &mut App) {
    apply(cx);
}

/// #EXP-2555 (Danny, 2026-12-09): a focused field's caret blinks at 500 ms
/// and stays solid once nothing happened in it for 10 s (it drew two frames
/// a second for as long as a composer kept the focus). Web, iOS and
/// Android draw the platform's own caret.
pub const CARET: gpui_component::input::CursorBlink = gpui_component::input::CursorBlink::blinking(std::time::Duration::from_millis(500)).with_idle_timeout(CARET_IDLE);

/// How long a caret blinks after the last edit, move or focus.
pub const CARET_IDLE: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn assert_hsla_eq(actual: Hsla, expected: Hsla, what: &str) {
        assert!(
            approx(actual.h, expected.h)
                && approx(actual.s, expected.s)
                && approx(actual.l, expected.l)
                && approx(actual.a, expected.a),
            "{what}: {actual:?} != {expected:?}"
        );
    }

    #[test]
    fn srgb8_to_rgba_maps_bytes_to_unit_floats() {
        let c = Srgb8 { r: 255, g: 0, b: 127, a: 51 };
        let rgba = c.to_rgba();
        assert!(approx(rgba.r, 1.0));
        assert!(approx(rgba.g, 0.0));
        assert!(approx(rgba.b, 127. / 255.));
        assert!(approx(rgba.a, 0.2));
    }

    #[test]
    fn srgb8_to_hsla_matches_gpui_conversion() {
        // BACKGROUND is pure gray: hue/sat 0, lightness 10/255.
        let h = tokens::BACKGROUND.to_hsla();
        assert!(approx(h.s, 0.0), "gray has no saturation: {h:?}");
        assert!(approx(h.l, 10. / 255.), "lightness from byte: {h:?}");
        assert!(approx(h.a, 1.0));
        // BORDER carries token alpha (white @ 10%).
        let b = tokens::BORDER.to_hsla();
        assert!(approx(b.a, 26. / 255.), "alpha survives the bridge: {b:?}");
        assert!(approx(b.l, 1.0), "white: {b:?}");
    }

    #[test]
    fn palette_uses_generated_tokens_not_stock() {
        let c = exponential_dark();
        assert_hsla_eq(c.background, tokens::BACKGROUND.to_hsla(), "background");
        assert_hsla_eq(c.foreground, tokens::FOREGROUND.to_hsla(), "foreground");
        assert_hsla_eq(c.primary, tokens::PRIMARY.to_hsla(), "primary");
        assert_hsla_eq(c.muted_foreground, tokens::MUTED_FOREGROUND.to_hsla(), "muted_foreground");
        assert_hsla_eq(c.border, tokens::BORDER.to_hsla(), "border");
        assert_hsla_eq(c.sidebar, tokens::SIDEBAR.to_hsla(), "sidebar");
        assert_hsla_eq(c.danger, tokens::DESTRUCTIVE.to_hsla(), "danger");
        // EXP-697: the glass menu fill — white 6% over #171717 == #252525,
        // opaque, byte-equal to Android's `GlassTokens.OpaqueCardFill`.
        assert_hsla_eq(c.popover, genui::color("popover"), "popover");
        let popover = gpui::Rgba::from(c.popover);
        assert!(approx(popover.a, 1.0), "popover must stay opaque");
        assert_eq!(
            (
                (popover.r * 255.).round() as u8,
                (popover.g * 255.).round() as u8,
                (popover.b * 255.).round() as u8,
            ),
            (0x25, 0x25, 0x25),
            "popover must be the shared opaque glass menu fill #252525"
        );

        // The web zinc border is translucent white — categorically different
        // from stock neutral-800; proves we are not on component defaults.
        let stock = *ThemeColor::dark();
        assert!(
            !approx(c.border.a, stock.border.a) || !approx(c.border.l, stock.border.l),
            "border must differ from stock dark"
        );
        assert!(
            !approx(c.list_hover.a, stock.list_hover.a),
            "list_hover must be the web accent/30 surface"
        );
        // EXP-811: menu hover/selection (gpui-component reads `accent`) is the
        // glass active fill, never the opaque web token that vanished on the
        // opaque popover.
        assert_hsla_eq(c.accent, tokens::glass::FILL_ACTIVE.to_hsla(), "accent");
        assert_hsla_eq(c.sidebar_accent, tokens::glass::FILL_ACTIVE.to_hsla(), "sidebar_accent");
        assert_hsla_eq(c.skeleton, tokens::ACCENT.to_hsla(), "skeleton keeps the opaque token");
    }

    /// #EDE-278: the chrome's genUI-named fields are the genUI theme's, and
    /// the window runs the web's 16px rem under 14px body text.
    #[test]
    fn genui_named_fields_come_from_the_genui_theme() {
        let c = exponential_dark();
        for (field, name) in [
            (c.background, "background"),
            (c.foreground, "foreground"),
            (c.border, "border"),
            (c.ring, "ring"),
            (c.primary, "primary"),
            (c.primary_foreground, "primaryForeground"),
            (c.muted_foreground, "mutedForeground"),
            (c.accent, "accent"),
            (c.accent_foreground, "accentForeground"),
            (c.popover, "popover"),
            (c.popover_foreground, "popoverForeground"),
            (c.danger, "destructive"),
            (c.success, "success"),
            (c.warning, "warning"),
            (c.info, "info"),
            (c.link, "link"),
            (c.button_secondary, "secondary"),
            (c.chart_1, "chart1"),
            (c.chart_2, "chart2"),
            (c.chart_3, "chart3"),
            (c.chart_4, "chart4"),
            (c.chart_5, "chart5"),
        ] {
            assert_hsla_eq(field, genui::color(name), name);
        }
        assert_eq!(REM_PX, 16.);
        assert_eq!(FONT_SIZE_PX, 14.);
    }

    #[test]
    fn list_surfaces_are_glass_fills() {
        // EXP-269: transparent rows on the gradient, row-fill hover,
        // active-fill selection — the mobile glass alphas. EXP-285 flattened
        // the section header band to transparent: one glassy surface.
        let c = exponential_dark();
        assert!(approx(c.list.a, 0.0), "list rows are transparent: {:?}", c.list);
        assert!(approx(c.list_head.a, 0.0), "list_head is transparent (EXP-285): {:?}", c.list_head);
        assert_hsla_eq(c.list_hover, tokens::glass::FILL_ROW.to_hsla(), "list_hover");
        assert_hsla_eq(c.list_active, tokens::glass::FILL_ACTIVE.to_hsla(), "list_active");
        assert_hsla_eq(c.table, c.list, "table mirrors list");
        assert_hsla_eq(c.table_hover, c.list_hover, "table_hover mirrors list_hover");
    }

    #[test]
    fn glass_chrome_and_white_accents() {
        // EXP-269: transparent titlebar strips (the gradient shows through the
        // gpui-component TitleBar via theme.tokens); EXP-277 dropped the
        // chrome hairlines so bars and panels blend into one surface. EXP-594
        // retired the indigo brand accent — every interaction color is
        // white/glass.
        let c = exponential_dark();
        assert!(approx(c.title_bar.a, 0.0), "title_bar is transparent: {:?}", c.title_bar);
        assert!(approx(c.tab_bar.a, 0.0), "tab_bar is transparent: {:?}", c.tab_bar);
        assert!(
            approx(c.title_bar_border.a, 0.0),
            "title_bar_border is transparent (EXP-277): {:?}",
            c.title_bar_border
        );
        assert!(
            approx(c.status_bar_border.a, 0.0),
            "status_bar_border is transparent (EXP-277): {:?}",
            c.status_bar_border
        );
        assert_hsla_eq(c.window_border, tokens::glass::STROKE_ACTIVE.to_hsla(), "window_border");
        // EXP-698: the text FIELD wears the glass card stroke. gpui-component
        // reads `theme.input` as the input BORDER and derives the fill from
        // it (`input_background()` == `input * 0.7` alpha), so this one field
        // is the whole field chrome — it must be the glass token, not the
        // brighter web `--input`.
        assert_hsla_eq(c.input, tokens::glass::STROKE_CARD.to_hsla(), "input");
        assert!(
            !approx(c.input.a, tokens::INPUT.to_hsla().a),
            "input must have left the web --input alpha behind: {:?}",
            c.input
        );
        // EXP-594: ring is the neutral token (web --ring parity), selection
        // is the white-alpha glass wash. #EDE-278: links wear genUI's
        // `$color.link` (web `--link`), the ink eui-gpui's markdown paints.
        assert_hsla_eq(c.ring, tokens::RING.to_hsla(), "ring");
        assert_hsla_eq(c.link, genui::color("link"), "link");
        assert_hsla_eq(c.selection, tokens::PRIMARY.to_hsla().opacity(0.25), "selection");
        // primary deliberately stays near-white (web/mobile primary button).
        assert_hsla_eq(c.primary, tokens::PRIMARY.to_hsla(), "primary");
    }

    #[test]
    fn background_gradient_is_a_linear_gradient() {
        // Smoke test: the helper builds a gradient background (not a solid).
        // Background's tag field is private at the pinned gpui rev, so probe
        // the Debug representation.
        let bg = format!("{:?}", background_gradient());
        assert!(bg.contains("LinearGradient"), "{bg}");
    }

    #[test]
    fn page_gradient_stops_carry_the_ground_alpha() {
        // EXP-290/EXP-293: the page is the ONE translucent layer — both stops
        // carry the ground alpha so the window's behind-window blur shows the
        // desktop through. Hues/lightnesses are untouched.
        let (top, bottom) = background_gradient_stops();
        let alpha = glass_ground_alpha();
        assert!(approx(top.a, alpha), "top stop alpha: {top:?}");
        assert!(approx(bottom.a, alpha), "bottom stop alpha: {bottom:?}");
        assert!(approx(top.l, blended_background_top().l), "top color unchanged");
        assert!(
            approx(bottom.l, tokens::glass::BACKGROUND_BOTTOM.to_hsla().l),
            "bottom color unchanged"
        );
        // The occluder sampler is deliberately NOT translucent (it hides the
        // grid cells behind IME composition text) — the two must not drift.
        assert!(approx(background_gradient_color_at(0.).a, 1.0));
    }

    #[test]
    fn the_ground_is_one_alpha_and_stays_legible() {
        // EXP-767: there is ONE ground alpha — the rail is no longer a
        // glassier region of its own (the seam between a 0.72 rail column
        // and a 0.96 content column is what the issue removed). Guard rail:
        // never below 0.85 (body text, code, diffs sit on it).
        let ground = glass_ground_alpha();
        assert!((0.85..=1.0).contains(&ground), "ground alpha: {ground}");
        if blur_backdrop_available() {
            // A real blurred backdrop exists — the page must actually be
            // see-through (EXP-303: the glass is the whole point on macOS).
            assert!(ground < 1.0, "the ground must actually be see-through");
        } else {
            // EXP-293: no blur means translucency would be a sharp ghost of the
            // desktop (the Linux/X11 report), so the page is FULLY opaque and
            // the glass reduces to the ramp itself.
            assert!(approx(ground, 1.0), "no-blur ground must be opaque: {ground}");
        }
    }

    #[test]
    fn blur_backdrop_availability_matches_the_platform_backends() {
        // Locks the per-platform answer documented on the fn: only macOS
        // (NSVisualEffectView) has a real blur; Linux + Windows stay opaque
        // (EXP-1135: no transparency without blur, Wayland included).
        assert_eq!(blur_backdrop_available(), cfg!(target_os = "macos"));
    }

    #[test]
    fn gradient_top_is_lifted_between_the_token_stops() {
        // EXP-277: the desktop top stop sits strictly between the token stops
        // — lighter than the near-black BACKGROUND_TOP (no hard titlebar
        // band), darker than BACKGROUND_BOTTOM (the ramp still ramps).
        let top = blended_background_top();
        assert!(top.l > tokens::glass::BACKGROUND_TOP.to_hsla().l);
        assert!(top.l < tokens::glass::BACKGROUND_BOTTOM.to_hsla().l);
        assert!(approx(top.a, 1.0));
    }

    #[test]
    fn gradient_sample_matches_the_stops_and_stays_opaque() {
        // EXP-285: the terminal's IME underlay paints this instead of a flat
        // `palette.background`, so it must reproduce the ramp's endpoints and
        // stay fully opaque (it is an occluder — see the fn docs).
        let top = background_gradient_color_at(0.);
        let bottom = background_gradient_color_at(1.);
        assert_hsla_eq(top, blended_background_top(), "sample at t=0");
        assert_hsla_eq(
            bottom,
            tokens::glass::BACKGROUND_BOTTOM.to_hsla(),
            "sample at t=1",
        );
        // Monotonic in between, and never see-through.
        let mid = background_gradient_color_at(0.5);
        assert!(mid.l > top.l && mid.l < bottom.l, "mid={mid:?}");
        for t in [0., 0.5, 1.] {
            assert!(approx(background_gradient_color_at(t).a, 1.0));
        }
        // Out-of-range / non-finite ratios clamp instead of producing garbage.
        assert_hsla_eq(background_gradient_color_at(-3.), top, "clamped low");
        assert_hsla_eq(background_gradient_color_at(9.), bottom, "clamped high");
        assert_hsla_eq(background_gradient_color_at(f32::NAN), top, "NaN ratio");
    }

    /// #EXP-2976: the light palette is light, its text dark, and nothing of
    /// the dark look is left in the fields that carry text or controls.
    #[test]
    fn the_light_palette_is_light() {
        let c = exponential(Mode::Light);
        for (what, ground) in [("background", c.background), ("popover", c.popover), ("switch thumb", c.switch_thumb)] {
            assert!(ground.l > 0.95 && approx(ground.a, 1.), "{what}: {ground:?}");
        }
        for (what, ink) in [("foreground", c.foreground), ("primary", c.primary), ("caret", c.caret), ("tab", c.tab_active_foreground)] {
            assert!(ink.l < 0.15, "{what}: {ink:?}");
        }
        for (what, ink) in [("muted", c.muted_foreground), ("danger", c.danger), ("link", c.link), ("warning", c.warning)] {
            assert!(ink.l < 0.5, "{what}: {ink:?}");
        }
        // Black-alpha washes and hairlines, where dark has white ones.
        for (what, wash) in [("hover", c.list_hover), ("active", c.list_active), ("border", c.border), ("accent", c.accent)] {
            assert!(approx(wash.l, 0.) && wash.a > 0. && wash.a < 0.2, "{what}: {wash:?}");
        }
        assert_eq!(c.button_danger_foreground, gpui::white());
        assert!(approx(c.button_danger.a, 1.));
    }

    #[test]
    fn a_process_starts_dark() {
        assert_eq!(mode(), Mode::Dark);
        assert_eq!(tokens::BACKGROUND.to_hsla(), tokens::BACKGROUND.dark.to_hsla());
    }

    #[test]
    fn no_field_left_at_stock_light_default() {
        // Sanity: the builder starts from ThemeColor::dark(), never ::default()
        // (all-zero) — background must be a real color, not transparent black.
        let c = exponential_dark();
        assert!(c.background.a > 0.9);
        assert!(c.foreground.l > 0.9);
    }
}
