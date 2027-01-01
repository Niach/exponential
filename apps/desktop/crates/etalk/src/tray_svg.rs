//! The tray icon in its states, as SVG text: the white mark on a 100-unit
//! square, whose empty lower right corner takes the dots. The app's own
//! tray (`etalk-gpui`) and the computer's one tray (#EXP-2939) draw the same.

use crate::voice::TrayIcon;

/// The dark plate, and the ring that sets the dots off the mark.
const CUT: &str = "#27272a";

/// eUI's dark `destructive` red (`etalk-gpui` tests that it is).
pub const RED: &str = "#ff6467";

/// `svg` as the platform draws it. Windows: the white mark gains a dark
/// plate, so it reads on a light taskbar as well as on the default dark one
/// (macOS tints its template image itself; Linux panels are dark by default,
/// like the hicolor icon `desktop_integration` installs). #NEW-56: `Listening`
/// adds the always-on microphone dot. #FEED-163: `Recording` adds the red
/// record dot in the same corner; macOS draws it NOT templated (a template
/// is monochrome), so there the mark carries the dark plate too and reads on
/// a light menu bar.
pub fn icon_svg(svg: &str, icon: TrayIcon) -> String {
    let plate = cfg!(target_os = "windows") || (cfg!(target_os = "macos") && icon == TrayIcon::Recording);
    let svg = if plate { plated(svg) } else { svg.to_string() };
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
/// design tokens' `destructive` red, set off by a dark ring.
fn dotted(svg: &str) -> String {
    svg.replace("</svg>", &format!("  <circle cx=\"81\" cy=\"81\" r=\"16\" fill=\"{RED}\" stroke=\"{CUT}\" stroke-width=\"6\"></circle>\n</svg>"))
}

/// #FEED-163: the icon with the record dot in the same corner, distinct
/// from the microphone dot: a red ring around a red core (⏺), on a larger
/// dark cut-out.
fn recording(svg: &str) -> String {
    svg.replace(
        "</svg>",
        &format!(
            "  <circle cx=\"79\" cy=\"79\" r=\"25\" fill=\"{CUT}\"></circle>\n  <circle cx=\"79\" cy=\"79\" r=\"18\" fill=\"none\" stroke=\"{RED}\" stroke-width=\"5\"></circle>\n  <circle cx=\"79\" cy=\"79\" r=\"10\" fill=\"{RED}\"></circle>\n</svg>"
        ),
    )
}

/// The icon on a dark rounded plate, behind everything it draws.
pub fn plated(svg: &str) -> String {
    let body = svg.find("<svg").and_then(|start| svg[start..].find('>').map(|end| start + end + 1)).unwrap_or(0);
    format!("{}\n  <rect width=\"100\" height=\"100\" rx=\"22\" fill=\"{CUT}\"></rect>{}", &svg[..body], &svg[body..])
}
