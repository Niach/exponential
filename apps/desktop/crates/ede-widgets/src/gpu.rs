//! #EDE-314: GPU readings from amdgpu sysfs, `nvidia-smi` CSV and Intel
//! i915/xe sysfs. Unsupported readings stay None and the feeds omit them.

use crate::temp::parse_millidegrees;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuVendor {
    Amd,
    Nvidia,
    Intel,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuReading {
    pub id: String,
    pub name: String,
    pub vendor: GpuVendor,
    /// Busy percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load: Option<f32>,
    /// Bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_used: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub celsius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freq_mhz: Option<u32>,
}

/// The texts of `/sys/class/drm/<card>/device/*` an amdgpu exposes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AmdGpuInput {
    pub id: String,
    pub name: String,
    pub busy_percent: Option<String>,
    pub vram_used: Option<String>,
    pub vram_total: Option<String>,
    /// The card's hwmon `temp1_input` (edge), millidegrees.
    pub temp_input: Option<String>,
}

/// What i915/xe expose without root: the current GT frequency. A frequency is
/// not load, so `load` stays None.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntelGpuInput {
    pub id: String,
    pub name: String,
    /// `gt_cur_freq_mhz` (i915) or `tile0/gt0/freq0/cur_freq` (xe).
    pub cur_freq_mhz: Option<String>,
    pub temp_input: Option<String>,
}

fn num<T: std::str::FromStr>(text: Option<&String>) -> Option<T> {
    text.and_then(|t| t.trim().parse::<T>().ok())
}

pub fn amdgpu(input: &AmdGpuInput) -> GpuReading {
    let vram_total = num::<u64>(input.vram_total.as_ref()).filter(|t| *t > 0);
    GpuReading {
        id: input.id.clone(),
        name: input.name.clone(),
        vendor: GpuVendor::Amd,
        load: num::<f32>(input.busy_percent.as_ref()).filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0)),
        vram_used: num::<u64>(input.vram_used.as_ref()).map(|u| vram_total.map_or(u, |t| u.min(t))),
        vram_total,
        celsius: input.temp_input.as_deref().and_then(parse_millidegrees),
        freq_mhz: None,
    }
}

pub fn intel(input: &IntelGpuInput) -> GpuReading {
    GpuReading {
        id: input.id.clone(),
        name: input.name.clone(),
        vendor: GpuVendor::Intel,
        load: None,
        vram_used: None,
        vram_total: None,
        celsius: input.temp_input.as_deref().and_then(parse_millidegrees),
        freq_mhz: num::<u32>(input.cur_freq_mhz.as_ref()).filter(|f| *f > 0),
    }
}

/// The `nvidia-smi` arguments whose output `parse_nvidia_smi` reads.
pub const NVIDIA_SMI_ARGS: [&str; 2] = [
    "--query-gpu=index,name,utilization.gpu,memory.used,memory.total,temperature.gpu",
    "--format=csv,noheader,nounits",
];

/// Parses `nvidia-smi` [`NVIDIA_SMI_ARGS`] output, one GPU a line (MiB →
/// bytes; `[N/A]`/`[Not Supported]` → None).
pub fn parse_nvidia_smi(text: &str) -> Vec<GpuReading> {
    let mut out = Vec::new();
    for line in text.lines() {
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        if fields.len() < 6 {
            continue;
        }
        let n = fields.len();
        let Ok(index) = fields[0].parse::<u32>() else { continue };
        // A name with commas spans the middle fields.
        let name = fields[1..n - 4].join(", ");
        let value = |s: &str| -> Option<f64> {
            if s.is_empty() || s.starts_with('[') || s.eq_ignore_ascii_case("N/A") {
                return None;
            }
            s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
        };
        let mib = |s: &str| value(s).map(|v| (v * 1024.0 * 1024.0) as u64);
        let vram_total = mib(fields[n - 2]).filter(|t| *t > 0);
        out.push(GpuReading {
            id: format!("nvidia{index}"),
            name,
            vendor: GpuVendor::Nvidia,
            load: value(fields[n - 4]).map(|v| v.clamp(0.0, 100.0) as f32),
            vram_used: mib(fields[n - 3]),
            vram_total,
            celsius: value(fields[n - 1])
                .map(|v| v as f32)
                .filter(|c| (crate::temp::MIN_CELSIUS..=crate::temp::MAX_CELSIUS).contains(c)),
            freq_mhz: None,
        });
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const NVIDIA: &str = include_str!("../tests/fixtures/nvidia_smi.csv");
    const AMD: &str = include_str!("../tests/fixtures/amdgpu_card0.txt");

    pub fn amd_input() -> AmdGpuInput {
        let get = |k: &str| AMD.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(':')).map(String::from));
        AmdGpuInput {
            id: "card0".into(),
            name: "Radeon RX 6600".into(),
            busy_percent: get("gpu_busy_percent"),
            vram_used: get("mem_info_vram_used"),
            vram_total: get("mem_info_vram_total"),
            temp_input: get("hwmon/temp1_input"),
        }
    }

    #[test]
    fn amd_sysfs() {
        let g = amdgpu(&amd_input());
        assert_eq!(g.vendor, GpuVendor::Amd);
        assert_eq!(g.load, Some(17.0));
        assert_eq!(g.vram_used, Some(3328599654));
        assert_eq!(g.vram_total, Some(8 << 30));
        assert_eq!(g.celsius, Some(52.0));
        assert_eq!(g.freq_mhz, None);
    }

    #[test]
    fn amd_missing_files_are_none() {
        let g = amdgpu(&AmdGpuInput { id: "card1".into(), name: "APU".into(), busy_percent: Some("garbage".into()), ..Default::default() });
        assert_eq!((g.load, g.vram_used, g.vram_total, g.celsius), (None, None, None, None));
    }

    #[test]
    fn nvidia_two_gpus_with_na() {
        let g = parse_nvidia_smi(NVIDIA);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].id, "nvidia0");
        assert_eq!(g[0].name, "NVIDIA GeForce RTX 3080");
        assert_eq!(g[0].load, Some(17.0));
        assert_eq!(g[0].vram_used, Some(3172 << 20));
        assert_eq!(g[0].vram_total, Some(10240 << 20));
        assert_eq!(g[0].celsius, Some(48.0));
        assert_eq!(g[1].name, "NVIDIA GeForce GTX 1050 Ti");
        assert_eq!(g[1].load, None);
        assert_eq!(g[1].celsius, None);
        assert_eq!(g[1].vram_total, Some(4096 << 20));
    }

    #[test]
    fn nvidia_odd_lines() {
        let g = parse_nvidia_smi("No devices were found\n  3 ,  Quadro, Ada , 5 , [N/A] , [N/A] , 40  \n");
        assert_eq!(g.len(), 1);
        assert_eq!((g[0].id.as_str(), g[0].name.as_str()), ("nvidia3", "Quadro, Ada"));
        assert_eq!((g[0].vram_used, g[0].vram_total), (None, None));
    }

    #[test]
    fn intel_is_frequency_only() {
        let g = intel(&IntelGpuInput { id: "card0".into(), name: "Intel Iris Xe".into(), cur_freq_mhz: Some("1300\n".into()), temp_input: None });
        assert_eq!(g.freq_mhz, Some(1300));
        assert_eq!(g.load, None);
        let json = serde_json::to_value(&g).unwrap();
        assert_eq!(json, serde_json::json!({"id": "card0", "name": "Intel Iris Xe", "vendor": "intel", "freqMhz": 1300}));
    }
}
