//! A screen's calibration (#AOS-15, Settings › Color): the curve of the ICC
//! profile `[[outputs]] color_profile` names, written into the graphics
//! card's gamma table. The picture itself is rendered as before. Without a
//! profile the table is a straight line, so no other desktop's stays.

use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use ede_protocol::color;
use smithay::output::Output;

/// A screen's place on a graphics card.
pub trait Card {
    /// Entries per colour, 0 = it has no table.
    fn entries(&self) -> io::Result<usize>;
    fn write(&self, table: &[Vec<u16>; 3]) -> io::Result<()>;
}

#[cfg(feature = "udev")]
pub(crate) struct Crtc<'a> {
    pub drm: &'a smithay::backend::drm::DrmDevice,
    pub crtc: smithay::reexports::drm::control::crtc::Handle,
}

#[cfg(feature = "udev")]
impl Card for Crtc<'_> {
    fn entries(&self) -> io::Result<usize> {
        use smithay::reexports::drm::control::Device;
        Ok(self.drm.get_crtc(self.crtc)?.gamma_length() as usize)
    }

    fn write(&self, [red, green, blue]: &[Vec<u16>; 3]) -> io::Result<()> {
        use smithay::reexports::drm::control::Device;
        self.drm.set_gamma(self.crtc, red, green, blue)
    }
}

#[derive(Default)]
struct Takes(AtomicBool);

/// Whether `output`'s card takes a calibration: what Settings asks before
/// it offers one.
pub fn takes(output: &Output) -> bool {
    output.user_data().get::<Takes>().is_some_and(|t| t.0.load(Ordering::Relaxed))
}

/// Shows `output` with the calibration of `profile`. True when what
/// [`takes`] says changed.
pub fn calibrate(output: &Output, profile: Option<&str>, card: &impl Card) -> bool {
    let name = output.name();
    let written = match card.entries() {
        Ok(0) => Ok(false),
        Ok(entries) => card.write(&table(&name, profile, entries)).map(|()| true),
        Err(e) => Err(e),
    };
    if let Err(e) = &written {
        tracing::warn!("{name}: the calibration was not written: {e}");
    }
    let takes_it = written.unwrap_or(false);
    output.user_data().insert_if_missing_threadsafe(Takes::default);
    output.user_data().get::<Takes>().unwrap().0.swap(takes_it, Ordering::Relaxed) != takes_it
}

fn table(name: &str, profile: Option<&str>, entries: usize) -> [Vec<u16>; 3] {
    let Some(path) = profile else { return color::straight(entries) };
    match color::read(Path::new(path)).map(|p| p.calibration) {
        Some(Some(calibration)) => calibration.table(entries),
        Some(None) => {
            tracing::info!("{name}: {path} has no calibration");
            color::straight(entries)
        }
        None => {
            tracing::warn!("{name}: {path} is no colour profile of a screen");
            color::straight(entries)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use smithay::output::{PhysicalProperties, Subpixel};

    use super::*;

    struct Fake {
        entries: usize,
        fails: bool,
        shown: RefCell<Option<[Vec<u16>; 3]>>,
    }

    impl Card for Fake {
        fn entries(&self) -> io::Result<usize> {
            Ok(self.entries)
        }

        fn write(&self, table: &[Vec<u16>; 3]) -> io::Result<()> {
            if self.fails {
                return Err(io::Error::from_raw_os_error(22));
            }
            *self.shown.borrow_mut() = Some(table.clone());
            Ok(())
        }
    }

    fn card(entries: usize) -> Fake {
        Fake { entries, fails: false, shown: RefCell::default() }
    }

    fn output() -> Output {
        Output::new("DP-1".into(), PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: String::new(), model: String::new(), serial_number: String::new() })
    }

    /// A screen profile with one `vcgt` table of three entries per colour.
    fn profile(curve: [u16; 9]) -> Vec<u8> {
        let mut b = vec![0; 128];
        b[12..20].copy_from_slice(b"mntrRGB ");
        b[36..40].copy_from_slice(b"acsp");
        b.extend([&1u32.to_be_bytes()[..], b"vcgt", &144u32.to_be_bytes(), &36u32.to_be_bytes()].concat());
        b.extend(b"vcgt\0\0\0\0\0\0\0\0");
        b.extend([3u16, 3, 2].into_iter().chain(curve).flat_map(u16::to_be_bytes));
        b
    }

    #[test]
    fn the_card_gets_the_profiles_curve_and_without_one_a_straight_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("screen.icc");
        std::fs::write(&path, profile([0, 30000, 65535, 0, 32768, 60000, 100, 20000, 50000])).unwrap();
        let (output, card) = (output(), card(3));
        assert!(!takes(&output), "not before the card was asked");
        assert!(calibrate(&output, path.to_str(), &card));
        assert!(takes(&output));
        assert_eq!(card.shown.take().unwrap(), [vec![0, 30000, 65535], vec![0, 32768, 60000], vec![100, 20000, 50000]]);
        let straight = [vec![0, 32768, 65535], vec![0, 32768, 65535], vec![0, 32768, 65535]];
        for none in [None, Some("/nowhere.icc")] {
            assert!(!calibrate(&output, none, &card), "it takes one as before");
            assert_eq!(card.shown.take().unwrap(), straight);
        }
    }

    #[test]
    fn a_card_without_a_table_or_that_refuses_takes_none() {
        let output = output();
        assert!(!calibrate(&output, None, &card(0)));
        assert!(!takes(&output));
        calibrate(&output, None, &card(3));
        assert!(calibrate(&output, None, &Fake { fails: true, ..card(3) }));
        assert!(!takes(&output));
    }
}
