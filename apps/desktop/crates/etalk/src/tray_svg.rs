//! The tray icon in its states, as SVG text: a 100-unit square app icon
//! with a white disc, whose lower right corner takes the dots. The app's own
//! tray (`etalk-gpui`) and the computer's one tray (#EXP-2939) draw the same.

use crate::voice::TrayIcon;

/// The dark that cuts the dots (and the Windows ring) out of the disc.
const CUT: &str = "#27272a";

/// eUI's dark `destructive` red (`etalk-gpui` tests that it is).
pub const RED: &str = "#ff6467";

/// `svg` as the platform draws it. Windows: the white disc gains a dark
/// ring, so it reads on a light taskbar as well as on the default dark one
/// (macOS tints its template image itself; Linux panels are dark by default,
/// like the hicolor icon `desktop_integration` installs). #NEW-56: `Listening`
/// adds the always-on microphone dot. #FEED-163: `Recording` adds the red
/// record dot in the same corner; macOS draws it NOT templated (a template
/// is monochrome), so there the disc carries the dark ring too and reads on
/// a light menu bar.
pub fn icon_svg(svg: &str, icon: TrayIcon) -> String {
    let ring = cfg!(target_os = "windows") || (cfg!(target_os = "macos") && icon == TrayIcon::Recording);
    let svg = if ring { ringed(svg) } else { svg.to_string() };
    match icon {
        TrayIcon::App => svg,
        TrayIcon::Listening => dotted(&svg),
        TrayIcon::Recording => recording(&svg),
    }
}

/// #FEED-163: whether the OS may tint `icon` as a template image (macOS):
/// everything but the red record dot.
pub fn templated(icon: TrayIcon) -> bool {
    icon != TrayIcon::Recording
}

/// The icon with the microphone dot in its lower right corner: the
/// design tokens' `destructive` red, cut out of the disc by a dark ring.
fn dotted(svg: &str) -> String {
    svg.replace("</svg>", &format!("  <circle cx=\"86\" cy=\"86\" r=\"21\" fill=\"{RED}\" stroke=\"{CUT}\" stroke-width=\"7\"></circle>\n</svg>"))
}

/// #FEED-163: the icon with the record dot in the same corner, distinct
/// from the microphone dot: a red ring around a red core (⏺), on a larger
/// dark cut-out.
fn recording(svg: &str) -> String {
    svg.replace(
        "</svg>",
        &format!(
            "  <circle cx=\"84\" cy=\"84\" r=\"28\" fill=\"{CUT}\"></circle>\n  <circle cx=\"84\" cy=\"84\" r=\"21\" fill=\"none\" stroke=\"{RED}\" stroke-width=\"6\"></circle>\n  <circle cx=\"84\" cy=\"84\" r=\"12\" fill=\"{RED}\"></circle>\n</svg>"
        ),
    )
}

/// The icon with a dark ring around its disc.
pub fn ringed(svg: &str) -> String {
    svg.replace("</svg>", &format!("  <circle cx=\"50\" cy=\"50\" r=\"48\" fill=\"none\" stroke=\"{CUT}\" stroke-width=\"5\"></circle>\n</svg>"))
}
