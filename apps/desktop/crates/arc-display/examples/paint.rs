//! Paints `arc.show` surfaces as the ARC would (the reference painter), and
//! prints what `arc.show` would refuse (`Display::check_drawing_from`):
//!
//! ```sh
//! cargo run -p arc-display --example paint -- <out dir> <surface.json>…
//! ```

use arc_display::{Display, Origin};
use arc_proto::local;
use eui_micro::assets::Assets;
use eui_micro::raster::Screen;
use eui_micro::ScreenSpec;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().ok_or("paint <out dir> <surface.json>…")?);
    let assets = Assets::embedded();
    for file in args {
        let path = std::path::Path::new(&file);
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let text = std::fs::read_to_string(path).map_err(|e| format!("{file}: {e}"))?;
        let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
        let surface = match arc_core::a2ui::surface_arg(&value) {
            Ok(Some(surface)) => surface,
            Ok(None) => continue,
            Err(e) => {
                println!("{name} refused: {e}");
                continue;
            }
        };
        if let Err(e) = Display::check_drawing_from(&surface, Origin::ThisComputer) {
            println!("{name} refused: {e}");
        }
        for (shape, w, h, round) in [("round", 466, 466, true)] {
            let surface = surface.clone();
            let arc = [1u8; 32];
            let mut display = Display::new(None);
            if let Err(e) = display.show(surface, &[]) {
                println!("{name}: {e}");
                break;
            }
            let frames = display.refresh(
                arc,
                Some(1),
                Some(local::Screen { w, h, round }),
                Some(assets.icons.len() as u16),
            );
            let mut screen = Screen::new(ScreenSpec::new(w.into(), h.into(), round)?);
            for frame in &frames {
                screen.apply(&assets, &eui_micro::wire::decode(frame).map_err(|e| format!("{e:?}"))?);
            }
            screen
                .golden()
                .save(out.join(format!("{name}-{shape}.png")))
                .map_err(|e| e.to_string())?;
            println!("{name} {shape}: {} B", frames.iter().map(Vec::len).sum::<usize>());
        }
    }
    Ok(())
}
