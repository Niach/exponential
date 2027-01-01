//! A screen for the ARC, laid out the way arcd lays out an agent's `show`:
//! checked as the show tool checks it, then written as a picture and as
//! console lines for the ARC simulator (arc-os `sim/`). The ARC docs' "Try
//! a screen" page runs it.
//!
//! ```sh
//! cargo run -p arc-display --example preview -- screen.json --png screen.png --sim screen.disp
//! ```
//!
//! - `screen.json`: the show tool's surface, `{"version": "1.0", "root": …}`.
//! - `--png`: the reference painter's picture of the round 466 × 466 screen.
//! - `--sim`: the keyframe, with its tap table, as `disp <hex>` … `disp end`
//!   lines; the simulator's console paints it (`sim/build/arc_sim`).

use arc_core::bridge::Surface;
use arc_display::{Display, Origin};
use eui_micro::assets::Assets;
use eui_micro::raster::Screen;

/// Hex characters per console line: `disp ` + 112 stays under the
/// console's 128-byte line (arc-os `tools/display_feed.py`).
const CHUNK: usize = 112;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let Some(path) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: preview <screen.json> [--png <out.png>] [--sim <out.disp>]");
        std::process::exit(2);
    };
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    let surface: Surface = serde_json::from_str(&text).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    if let Err(why) = Display::check_drawing_from(&surface, Origin::ThisComputer) {
        fail(&why);
    }

    // One ARC that takes taps (it says so with display.refresh {input: 1}).
    let arc = [1u8; 32];
    let mut display = Display::new(None);
    display.show(surface, &[]).unwrap_or_else(|e| fail(&e));
    let messages = display.refresh(arc, Some(1), None, None);

    if let Some(out) = flag("--png") {
        let assets = Assets::embedded();
        let mut screen = Screen::default();
        for bytes in &messages {
            let m = eui_micro::wire::decode(bytes).unwrap_or_else(|e| fail(&format!("{e:?}")));
            screen.apply(assets, &m);
        }
        screen.golden().save(&out).unwrap_or_else(|e| fail(&format!("{out}: {e}")));
        eprintln!("picture: {out}");
    }
    if let Some(out) = flag("--sim") {
        let mut lines = String::new();
        for bytes in &messages {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            for part in hex.as_bytes().chunks(CHUNK) {
                lines.push_str("disp ");
                lines.push_str(std::str::from_utf8(part).expect("hex"));
                lines.push('\n');
            }
            lines.push_str("disp end\n");
        }
        std::fs::write(&out, lines).unwrap_or_else(|e| fail(&format!("{out}: {e}")));
        eprintln!("simulator lines: {out} ({} messages)", messages.len());
    }
    println!("fits: {} message(s), {} bytes", messages.len(), messages.iter().map(Vec::len).sum::<usize>());
}

fn fail(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1);
}
