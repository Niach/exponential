//! #EDE-314: temperatures from hwmon sensors the caller read out of sysfs.

use serde::Serialize;

/// Sensor readings outside this range are dropped as bogus.
pub const MIN_CELSIUS: f32 = -40.0;
pub const MAX_CELSIUS: f32 = 150.0;

/// One `tempN_*` sensor of a `/sys/class/hwmon/hwmon*` directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwmonInput {
    /// The directory's `name` file (k10temp, coretemp, amdgpu, nvme, acpitz…).
    pub chip_name: String,
    /// `tempN_label`, when present.
    pub label: Option<String>,
    /// `tempN_input`: millidegrees Celsius as text.
    pub input: String,
    /// N.
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Temperature {
    /// `<chip>.temp<N>`, `#2`… appended when chips share a name.
    pub id: String,
    pub chip: String,
    /// Friendly label ("CPU", "GPU", "SSD", "Board", or the raw label).
    pub label: String,
    pub celsius: f32,
}

/// Millidegrees text → °C; None when unreadable or outside −40..=150 °C.
pub fn parse_millidegrees(text: &str) -> Option<f32> {
    let text = text.trim();
    let milli = text.parse::<i64>().map(|v| v as f64).or_else(|_| text.parse::<f64>()).ok()?;
    let celsius = (milli / 1000.0) as f32;
    (celsius.is_finite() && (MIN_CELSIUS..=MAX_CELSIUS).contains(&celsius)).then_some(celsius)
}

/// The label the widgets show for a chip's sensor.
pub fn friendly_label(chip: &str, label: Option<&str>) -> String {
    let label = label.map(str::trim).filter(|l| !l.is_empty());
    match (chip, label) {
        ("k10temp" | "zenpower", Some("Tctl" | "Tdie")) => "CPU".into(),
        ("k10temp" | "zenpower", Some(l)) if l.starts_with("Tccd") => format!("CPU CCD {}", &l[4..]),
        ("coretemp", Some(l)) if l.starts_with("Package id ") => match l[11..].trim().parse::<u32>() {
            Ok(0) => "CPU".into(),
            Ok(n) => format!("CPU {}", n + 1),
            Err(_) => l.to_string(),
        },
        ("amdgpu", Some("edge") | None) => "GPU".into(),
        ("amdgpu", Some("junction")) => "GPU hotspot".into(),
        ("amdgpu", Some("mem")) => "GPU memory".into(),
        ("nvme", Some("Composite") | None) => "SSD".into(),
        ("nvme", Some(l)) => format!("SSD {}", l.to_lowercase()),
        ("coretemp", Some(l)) if l.starts_with("Core ") => match l[5..].trim().parse::<u32>() {
            Ok(n) => format!("CPU core {}", n + 1),
            Err(_) => l.to_string(),
        },
        ("acpitz" | "gigabyte_wmi" | "asus_wmi_sensors" | "dell_smm", _) => "Board".into(),
        (c, _) if c.starts_with("nct6") || c.starts_with("it87") => "Board".into(),
        (c, _) if c.starts_with("iwlwifi") || c.starts_with("mt79") || c.starts_with("ath1") => "Wi-Fi".into(),
        (c, _) if c.starts_with("r8169") || c.starts_with("r8125") || c.starts_with("igc") || c.starts_with("igb") || c.starts_with("e1000e") || c.starts_with("atlantic") => "Network".into(),
        ("cpu_thermal", _) => "CPU".into(),
        (_, Some(l)) => l.to_string(),
        (chip, None) => chip.to_string(),
    }
}

/// Readable sensors, in input order, with friendly labels and unique ids.
pub fn temperatures(inputs: &[HwmonInput]) -> Vec<Temperature> {
    let mut out: Vec<Temperature> = Vec::new();
    for input in inputs {
        let Some(celsius) = parse_millidegrees(&input.input) else { continue };
        let base = format!("{}.temp{}", input.chip_name, input.index);
        let mut id = base.clone();
        let mut n = 2;
        while out.iter().any(|t| t.id == id) {
            id = format!("{base}#{n}");
            n += 1;
        }
        // A label two sensors share is numbered: "Board", "Board 2".
        let friendly = friendly_label(&input.chip_name, input.label.as_deref());
        let mut label = friendly.clone();
        let mut k = 2;
        while out.iter().any(|t| t.label == label) {
            label = format!("{friendly} {k}");
            k += 1;
        }
        out.push(Temperature { id, chip: input.chip_name.clone(), label, celsius });
    }
    out
}

/// The CPU temperature to show: k10temp/zenpower Tctl, coretemp package, else
/// any sensor labelled CPU.
pub fn primary_cpu(temps: &[Temperature]) -> Option<&Temperature> {
    temps
        .iter()
        .filter_map(|t| {
            let rank = match (t.chip.as_str(), t.label.as_str()) {
                ("k10temp" | "zenpower" | "coretemp", "CPU") => 0,
                (_, "CPU") => 1,
                (_, l) if l.starts_with("CPU") => 2,
                _ => return None,
            };
            Some((rank, t))
        })
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, t)| t)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const AMD: &str = include_str!("../tests/fixtures/hwmon_amd.txt");
    pub const INTEL: &str = include_str!("../tests/fixtures/hwmon_intel.txt");

    /// Fixture lines `hwmonN/<file>:<value>` → the records a caller builds.
    pub fn hwmon(text: &str) -> Vec<HwmonInput> {
        let mut names = std::collections::HashMap::new();
        let mut labels = std::collections::HashMap::new();
        let mut inputs = Vec::new();
        for line in text.lines() {
            let Some((path, value)) = line.split_once(':') else { continue };
            let (dir, file) = path.split_once('/').unwrap();
            if file == "name" {
                names.insert(dir.to_string(), value.to_string());
            } else if let Some(n) = file.strip_prefix("temp").and_then(|f| f.strip_suffix("_label")) {
                labels.insert((dir.to_string(), n.parse::<u32>().unwrap()), value.to_string());
            } else if let Some(n) = file.strip_prefix("temp").and_then(|f| f.strip_suffix("_input")) {
                inputs.push((dir.to_string(), n.parse::<u32>().unwrap(), value.to_string()));
            }
        }
        inputs
            .into_iter()
            .map(|(dir, index, input)| HwmonInput {
                chip_name: names[&dir].clone(),
                label: labels.get(&(dir, index)).cloned(),
                input,
                index,
            })
            .collect()
    }

    fn labels(t: &[Temperature]) -> Vec<(&str, &str, f32)> {
        t.iter().map(|t| (t.id.as_str(), t.label.as_str(), t.celsius)).collect()
    }

    #[test]
    fn amd_desktop() {
        let t = temperatures(&hwmon(AMD));
        assert_eq!(
            labels(&t),
            vec![
                ("nvme.temp1", "SSD", 38.85),
                ("nvme.temp2", "SSD sensor 1", 38.85),
                ("nvme.temp3", "SSD sensor 2", 45.85),
                ("k10temp.temp1", "CPU", 48.25),
                ("k10temp.temp3", "CPU CCD 1", 39.5),
                ("amdgpu.temp1", "GPU", 52.0),
                ("amdgpu.temp2", "GPU hotspot", 55.0),
                ("amdgpu.temp3", "GPU memory", 56.0),
                ("acpitz.temp1", "Board", 16.8),
            ]
        );
        assert_eq!(primary_cpu(&t).unwrap().id, "k10temp.temp1");
    }

    #[test]
    fn intel_laptop() {
        let t = temperatures(&hwmon(INTEL));
        assert_eq!(
            labels(&t),
            vec![
                ("acpitz.temp1", "Board", 27.8),
                ("coretemp.temp1", "CPU", 47.0),
                ("coretemp.temp2", "CPU core 1", 44.0),
                ("coretemp.temp6", "CPU core 5", 46.0),
            ]
        );
        assert_eq!(primary_cpu(&t).unwrap().celsius, 47.0);
    }

    #[test]
    fn a_desktops_chips_read_as_parts_and_shared_labels_are_numbered() {
        let input = |chip: &str, index: u32| HwmonInput { chip_name: chip.into(), label: None, input: "30000".into(), index };
        let t = temperatures(&[input("acpitz", 1), input("acpitz", 2), input("r8169_0_700:00", 1), input("gigabyte_wmi", 1), input("iwlwifi_1", 1)]);
        let labels: Vec<&str> = t.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Board", "Board 2", "Network", "Board 3", "Wi-Fi"]);
    }

    #[test]
    fn drops_absurd_and_dedupes_ids() {
        assert_eq!(parse_millidegrees("-128000"), None);
        assert_eq!(parse_millidegrees("255000"), None);
        assert_eq!(parse_millidegrees(""), None);
        assert_eq!(parse_millidegrees(" 41000\n"), Some(41.0));
        let one = HwmonInput { chip_name: "nvme".into(), label: Some("Composite".into()), input: "40000".into(), index: 1 };
        let t = temperatures(&[one.clone(), one]);
        assert_eq!(t[1].id, "nvme.temp1#2");
        assert_eq!(primary_cpu(&t), None);
    }
}
