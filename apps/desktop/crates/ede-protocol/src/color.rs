//! Colour profiles of screens (#AOS-15, Color). As Cinnamon does, a profile
//! counts for a screen through its calibration only: the `vcgt` curve that
//! goes into the graphics card's gamma table. Nothing else in the picture is
//! converted.

use std::path::{Path, PathBuf};

/// Larger files are no screen profile (the largest real ones are ~3 MB).
const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// The name in the profile, for the list.
    pub name: String,
    pub calibration: Option<Calibration>,
}

/// One curve each for red, green and blue.
#[derive(Clone, Debug, PartialEq)]
pub enum Calibration {
    /// Equally spaced values over the whole range.
    Table([Vec<u16>; 3]),
    /// `min + (max - min) * x ^ gamma`.
    Formula([[f64; 3]; 3]),
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn tag<'a>(b: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let count = u32_at(b, 128)?.min(1024);
    (0..count).map(|i| 132 + i * 12).find(|at| b.get(*at..at + 4) == Some(name)).and_then(|at| {
        let start = u32_at(b, at + 4)?;
        b.get(start..start.checked_add(u32_at(b, at + 8)?)?)
    })
}

fn is_screen(b: &[u8]) -> bool {
    b.len() >= 128 && &b[36..40] == b"acsp" && &b[12..16] == b"mntr" && &b[16..20] == b"RGB "
}

/// A screen's RGB profile; `None` for anything else (a printer's, a broken file).
pub fn parse(b: &[u8]) -> Option<Profile> {
    is_screen(b).then_some(())?;
    Some(Profile { name: tag(b, b"desc").and_then(description).unwrap_or_default(), calibration: tag(b, b"vcgt").and_then(calibration) })
}

fn description(t: &[u8]) -> Option<String> {
    let text = match t.get(..4)? {
        b"desc" => String::from_utf8_lossy(t.get(12..12usize.checked_add(u32_at(t, 8)?)?)?).into_owned(),
        b"mluc" => {
            let records = u32_at(t, 8)?.min(256);
            let record = |i: usize| 16 + i * 12;
            let at = (0..records).map(record).find(|at| t.get(*at..at + 2) == Some(b"en")).unwrap_or(record(0));
            let (len, start) = (u32_at(t, at + 4)?, u32_at(t, at + 8)?);
            let units: Vec<u16> = t.get(start..start.checked_add(len)?)?.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        }
        _ => return None,
    };
    let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
    (!text.is_empty()).then_some(text)
}

fn calibration(t: &[u8]) -> Option<Calibration> {
    (t.get(..4)? == b"vcgt").then_some(())?;
    match u32_at(t, 8)? {
        0 => {
            let (channels, entries, size) = (u16_at(t, 12)? as usize, u16_at(t, 14)? as usize, u16_at(t, 16)? as usize);
            (matches!(channels, 1 | 3) && entries >= 2 && matches!(size, 1 | 2)).then_some(())?;
            let data = t.get(18..18 + channels * entries * size)?;
            let curve = |channel: usize| -> Vec<u16> {
                let data = &data[channel * entries * size..][..entries * size];
                if size == 1 { data.iter().map(|v| *v as u16 * 257).collect() } else { data.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect() }
            };
            Some(Calibration::Table(std::array::from_fn(|c| curve(if channels == 1 { 0 } else { c }))))
        }
        1 => {
            let mut out = [[0.0; 3]; 3];
            for (i, value) in out.iter_mut().flatten().enumerate() {
                *value = u32_at(t, 12 + i * 4)? as u32 as i32 as f64 / 65536.0;
            }
            out.iter().all(|[gamma, ..]| *gamma > 0.0).then_some(Calibration::Formula(out))
        }
        _ => None,
    }
}

impl Calibration {
    /// The curves at `size` equally spaced points, as the card takes them.
    pub fn table(&self, size: usize) -> [Vec<u16>; 3] {
        std::array::from_fn(|channel| {
            (0..size)
                .map(|i| {
                    let x = if size < 2 { 0.0 } else { i as f64 / (size - 1) as f64 };
                    let y = match self {
                        Calibration::Table(curves) => {
                            let curve = &curves[channel];
                            let at = x * (curve.len() - 1) as f64;
                            let (low, high) = (at.floor() as usize, at.ceil() as usize);
                            (curve[low] as f64 + (curve[high] as f64 - curve[low] as f64) * at.fract()) / 65535.0
                        }
                        Calibration::Formula(curves) => {
                            let [gamma, min, max] = curves[channel];
                            min + (max - min) * x.powf(gamma)
                        }
                    };
                    (y.clamp(0.0, 1.0) * 65535.0).round() as u16
                })
                .collect()
        })
    }
}

/// The straight line: no profile, or one without a calibration.
pub fn straight(size: usize) -> [Vec<u16>; 3] {
    Calibration::Formula([[1.0, 0.0, 1.0]; 3]).table(size)
}

pub fn read(path: &Path) -> Option<Profile> {
    use std::io::Read;
    std::fs::metadata(path).ok()?.is_file().then_some(())?;
    let mut file = std::fs::File::open(path).ok()?;
    let mut bytes = vec![0; 128];
    file.read_exact(&mut bytes).ok()?;
    is_screen(&bytes).then_some(())?;
    file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    let mut profile = parse(&bytes)?;
    if profile.name.is_empty() {
        profile.name = path.file_stem()?.to_string_lossy().into_owned();
    }
    Some(profile)
}

/// The person's own folder, where an added one goes.
pub fn own_folder() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"));
    std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(home).map(|d| d.join("icc"))
}

/// Where profiles are installed: the person's own first, then colord's and
/// the system's.
pub fn folders() -> Vec<PathBuf> {
    let old = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".color/icc"));
    own_folder().into_iter().chain(old).chain(["/var/lib/colord/icc", "/usr/local/share/color/icc", "/usr/share/color/icc"].map(PathBuf::from)).collect()
}

/// Every screen profile in `folders`, by name.
pub fn installed(folders: &[PathBuf]) -> Vec<(PathBuf, Profile)> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, Profile)>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 {
                    walk(&path, depth + 1, out);
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("icc") || e.eq_ignore_ascii_case("icm")) {
                out.extend(read(&path).map(|profile| (path, profile)));
            }
        }
    }
    let mut out = Vec::new();
    folders.iter().for_each(|dir| walk(dir, 0, &mut out));
    out.sort_by_key(|(path, profile)| (profile.name.to_lowercase(), path.clone()));
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile with these tags.
    fn profile(class: &[u8; 4], tags: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut b = vec![0; 128];
        b[12..16].copy_from_slice(class);
        b[16..20].copy_from_slice(b"RGB ");
        b[36..40].copy_from_slice(b"acsp");
        b.extend((tags.len() as u32).to_be_bytes());
        let mut at = 132 + tags.len() * 12;
        for (name, data) in tags {
            b.extend(*name);
            b.extend((at as u32).to_be_bytes());
            b.extend((data.len() as u32).to_be_bytes());
            at += data.len();
        }
        tags.iter().for_each(|(_, data)| b.extend(data));
        b
    }

    fn vcgt(kind: u32, rest: &[u8]) -> Vec<u8> {
        [b"vcgt\0\0\0\0", &kind.to_be_bytes()[..], rest].concat()
    }

    fn table(channels: u16, curves: &[&[u16]]) -> Vec<u8> {
        let head = [channels, curves[0].len() as u16, 2].map(u16::to_be_bytes).concat();
        vcgt(0, &[head, curves.concat().iter().flat_map(|v| v.to_be_bytes()).collect()].concat())
    }

    #[test]
    fn the_table_written_is_the_profiles_curve() {
        let (r, g, b): (Vec<u16>, Vec<u16>, Vec<u16>) = ((0..256).map(|i| i * 257).collect(), (0..256).map(|i| i * 200).collect(), (0..256).map(|i| (i * i) as u16).collect());
        let read = parse(&profile(b"mntr", &[(b"vcgt", table(3, &[&r, &g, &b]))])).unwrap().calibration.unwrap();
        assert_eq!(read.table(256), [r.clone(), g.clone(), b.clone()]);
        // A larger table of the card goes through the same points.
        let large = read.table(1021);
        for i in 0..256 {
            assert_eq!([large[0][i * 4], large[1][i * 4], large[2][i * 4]], [r[i], g[i], b[i]]);
        }
        assert!(large.iter().all(|c| c.windows(2).all(|w| w[0] <= w[1])));
    }

    #[test]
    fn one_curve_counts_for_all_and_bytes_reach_the_top() {
        let one = parse(&profile(b"mntr", &[(b"vcgt", table(1, &[&[0, 30000, 60000]]))])).unwrap().calibration.unwrap().table(3);
        assert_eq!(one, [vec![0, 30000, 60000], vec![0, 30000, 60000], vec![0, 30000, 60000]]);
        let bytes = vcgt(0, &[&[0, 1, 0, 2, 0, 1][..], &[0, 255]].concat());
        assert_eq!(parse(&profile(b"mntr", &[(b"vcgt", bytes)])).unwrap().calibration.unwrap().table(2)[0], [0, 65535]);
    }

    #[test]
    fn a_formula_is_followed() {
        let fixed = |v: f64| ((v * 65536.0) as i32).to_be_bytes();
        let t = vcgt(1, &[[2.0, 0.0, 1.0], [1.0, 0.0, 0.5], [1.0, 0.25, 1.0]].concat().into_iter().flat_map(fixed).collect::<Vec<_>>());
        let out = parse(&profile(b"mntr", &[(b"vcgt", t)])).unwrap().calibration.unwrap().table(3);
        assert_eq!(out, [vec![0, 16384, 65535], vec![0, 16384, 32768], vec![16384, 40959, 65535]]);
    }

    #[test]
    fn without_a_profile_the_line_is_straight() {
        let line: Vec<u16> = (0..256).map(|i: u16| i * 257).collect();
        assert_eq!(straight(256), [line.clone(), line.clone(), line]);
        assert!(straight(0).iter().all(Vec::is_empty));
    }

    #[test]
    fn names_are_read_and_other_files_refused() {
        let v2 = [&b"desc\0\0\0\0"[..], &7u32.to_be_bytes(), b"Screen\0"].concat();
        assert_eq!(parse(&profile(b"mntr", &[(b"desc", v2)])), Some(Profile { name: "Screen".into(), calibration: None }));
        let text: Vec<u8> = "Büro".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let v4 = [b"mluc\0\0\0\0", &1u32.to_be_bytes()[..], &12u32.to_be_bytes(), b"deDE", &8u32.to_be_bytes(), &28u32.to_be_bytes(), &text].concat();
        assert_eq!(parse(&profile(b"mntr", &[(b"desc", v4)])).unwrap().name, "Büro");
        assert_eq!(parse(&profile(b"prtr", &[])), None);
        assert_eq!(parse(b"hello"), None);
    }

    /// Cut off or overwritten anywhere, a file is never more than refused.
    #[test]
    fn broken_files_do_no_harm() {
        let whole = profile(b"mntr", &[(b"vcgt", table(3, &[&[0, 9], &[0, 9], &[0, 9]])), (b"desc", [b"desc\0\0\0\0", &3u32.to_be_bytes()[..], b"ab\0"].concat())]);
        for at in 0..whole.len() {
            let _ = parse(&whole[..at]);
            let mut bad = whole.clone();
            bad[at] = 0xff;
            if let Some(c) = parse(&bad).and_then(|p| p.calibration) {
                assert_eq!(c.table(256)[2].len(), 256);
            }
        }
    }
}
