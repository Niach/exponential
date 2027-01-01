//! #EXP-2308: what GPUs this machine HAS, read without any GPU runtime, so a
//! "no usable GPU" verdict names what was found and why it can't be used
//! (the doctor's `speech` row). Linux reads sysfs (`/sys/class/drm`), the
//! NVIDIA driver's `/proc` model names and the system's `pci.ids`; nothing
//! is loaded onto a GPU. Elsewhere the runtime's own probe (ggml) names the
//! GPU, so this finds nothing.

/// A display controller this machine has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundGpu {
    pub vendor: Vendor,
    /// The marketing name where known (`NVIDIA GeForce RTX 4090`), else the
    /// vendor and the PCI device id (`AMD GPU 744c`).
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

impl Vendor {
    pub fn of_pci(id: u16) -> Vendor {
        match id {
            0x10de => Vendor::Nvidia,
            0x1002 | 0x1022 => Vendor::Amd,
            0x8086 => Vendor::Intel,
            _ => Vendor::Other,
        }
    }

    /// #EXP-2311: Linux runs this vendor's GPUs on the Vulkan build.
    pub fn runs_vulkan(self) -> bool {
        matches!(self, Vendor::Amd | Vendor::Intel)
    }

    fn label(self) -> &'static str {
        match self {
            Vendor::Nvidia => "NVIDIA",
            Vendor::Amd => "AMD",
            Vendor::Intel => "Intel",
            Vendor::Other => "",
        }
    }
}

/// A `0x10de`-style sysfs value.
fn parse_hex(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
}

/// The device's name in a `pci.ids` file: the bracketed marketing name
/// when there is one (`AD102 [GeForce RTX 4090]` → `GeForce RTX 4090`),
/// prefixed with the vendor. Device lines are scoped to their vendor block.
pub fn pci_ids_name(pci_ids: &str, vendor: u16, device: u16) -> Option<String> {
    let vendor_key = format!("{vendor:04x}");
    let device_key = format!("{device:04x}");
    let mut in_vendor = false;
    for line in pci_ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            in_vendor = line.get(..4).is_some_and(|key| key.eq_ignore_ascii_case(&vendor_key));
            continue;
        }
        if !in_vendor || line.starts_with("\t\t") {
            continue;
        }
        let entry = line.trim_start_matches('\t');
        if !entry.get(..4).is_some_and(|key| key.eq_ignore_ascii_case(&device_key)) {
            continue;
        }
        let rest = entry[4..].trim();
        let name = match (rest.rfind('['), rest.rfind(']')) {
            (Some(open), Some(close)) if close > open + 1 => &rest[open + 1..close],
            _ => rest,
        };
        let label = Vendor::of_pci(vendor).label();
        return Some(if label.is_empty() || name.starts_with(label) { name.to_string() } else { format!("{label} {name}") });
    }
    None
}

/// The model line of `/proc/driver/nvidia/gpus/<bus>/information`.
pub fn nvidia_model(information: &str) -> Option<String> {
    information
        .lines()
        .find_map(|line| line.strip_prefix("Model:"))
        .map(|model| model.trim().to_string())
        .filter(|model| !model.is_empty())
}

/// What the doctor says when no GPU build's driver is there (Linux: CUDA
/// for NVIDIA; #EXP-2311: Vulkan for AMD and Intel), from what the machine
/// has and whether the Vulkan loader loads (pure: [`no_driver_reason`]
/// reads the machine).
///
/// [`no_driver_reason`]: crate::platform::no_driver_reason
pub fn linux_no_driver_reason(found: &[FoundGpu], vulkan_loads: bool) -> String {
    if let Some(nvidia) = found.iter().find(|gpu| gpu.vendor == Vendor::Nvidia) {
        return format!("{} found, but its driver (libcuda.so.1) does not load", nvidia.name);
    }
    if found.is_empty() {
        return "no GPU found".to_string();
    }
    if let Some(gpu) = found.iter().find(|gpu| gpu.vendor.runs_vulkan()) {
        return if vulkan_loads {
            format!("{} found, but no voice runtime for it", gpu.name)
        } else {
            format!("{} found, but its Vulkan driver (libvulkan.so.1) does not load", gpu.name)
        };
    }
    let names: Vec<&str> = found.iter().map(|gpu| gpu.name.as_str()).collect();
    format!("{} found: the voice runs on NVIDIA, AMD and Intel GPUs only on Linux", names.join(", "))
}

/// Every display controller (PCI class 0x03), once each.
#[cfg(target_os = "linux")]
pub fn found_gpus() -> Vec<FoundGpu> {
    use std::path::Path;
    let read = |path: &Path| std::fs::read_to_string(path).ok();
    let pci_ids = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids", "/usr/share/pci.ids"]
        .iter()
        .find_map(|path| read(Path::new(path)))
        .unwrap_or_default();
    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else { return found };
    let mut cards: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("card") && !name.contains('-')))
        .collect();
    cards.sort();
    for card in cards {
        let device_dir = card.join("device");
        let Ok(real) = device_dir.canonicalize() else { continue };
        if !seen.insert(real.clone()) {
            continue;
        }
        let class = read(&device_dir.join("class")).as_deref().and_then(parse_hex).unwrap_or(0);
        if class >> 16 != 0x03 {
            continue;
        }
        let (Some(vendor_id), Some(device_id)) = (
            read(&device_dir.join("vendor")).as_deref().and_then(parse_hex),
            read(&device_dir.join("device")).as_deref().and_then(parse_hex),
        ) else {
            continue;
        };
        let (vendor_id, device_id) = (vendor_id as u16, device_id as u16);
        let vendor = Vendor::of_pci(vendor_id);
        let bus = real.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_string();
        let name = (vendor == Vendor::Nvidia)
            .then(|| read(&Path::new("/proc/driver/nvidia/gpus").join(&bus).join("information")).as_deref().and_then(nvidia_model))
            .flatten()
            .or_else(|| pci_ids_name(&pci_ids, vendor_id, device_id))
            .unwrap_or_else(|| {
                let label = vendor.label();
                if label.is_empty() { format!("GPU {vendor_id:04x}:{device_id:04x}") } else { format!("{label} GPU {device_id:04x}") }
            });
        found.push(FoundGpu { vendor, name });
    }
    found
}

#[cfg(not(target_os = "linux"))]
pub fn found_gpus() -> Vec<FoundGpu> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PCI_IDS: &str = "# comment\n10de  NVIDIA Corporation\n\t2684  AD102 [GeForce RTX 4090]\n\t\t1043 889c  ROG Strix\n\t1f82  TU117 [GeForce GTX 1650]\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]\n8086  Intel Corporation\n\t2684  Not a GPU\n\t46d2  Alder Lake-N [UHD Graphics]\n\ta780  Raptor Lake-S GT1 [UHD Graphics 770]\n";

    #[test]
    fn pci_ids_names_are_scoped_to_their_vendor() {
        assert_eq!(pci_ids_name(PCI_IDS, 0x10de, 0x2684).as_deref(), Some("NVIDIA GeForce RTX 4090"));
        assert_eq!(pci_ids_name(PCI_IDS, 0x8086, 0x2684).as_deref(), Some("Intel Not a GPU"));
        assert_eq!(pci_ids_name(PCI_IDS, 0x8086, 0x46d2).as_deref(), Some("Intel UHD Graphics"));
        assert_eq!(pci_ids_name(PCI_IDS, 0x1002, 0x744c).as_deref(), Some("AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M"));
        assert_eq!(pci_ids_name(PCI_IDS, 0x1002, 0x1234), None);
    }

    #[test]
    fn nvidia_model_line() {
        assert_eq!(nvidia_model("Model: \t\t NVIDIA GeForce RTX 4090\nIRQ: 243\n").as_deref(), Some("NVIDIA GeForce RTX 4090"));
        assert_eq!(nvidia_model("IRQ: 243\n"), None);
    }

    #[test]
    fn reasons_name_what_was_found() {
        let gpu = |vendor, name: &str| FoundGpu { vendor, name: name.into() };
        assert_eq!(linux_no_driver_reason(&[], true), "no GPU found");
        assert_eq!(
            linux_no_driver_reason(&[gpu(Vendor::Intel, "Intel UHD Graphics")], false),
            "Intel UHD Graphics found, but its Vulkan driver (libvulkan.so.1) does not load"
        );
        assert_eq!(
            linux_no_driver_reason(&[gpu(Vendor::Intel, "Intel UHD Graphics 770"), gpu(Vendor::Nvidia, "NVIDIA GeForce RTX 4090")], false),
            "NVIDIA GeForce RTX 4090 found, but its driver (libcuda.so.1) does not load"
        );
        assert_eq!(
            linux_no_driver_reason(&[gpu(Vendor::Amd, "AMD Radeon RX 7900 XT")], false),
            "AMD Radeon RX 7900 XT found, but its Vulkan driver (libvulkan.so.1) does not load"
        );
        assert_eq!(
            linux_no_driver_reason(&[gpu(Vendor::Other, "GPU 1af4:1050")], true),
            "GPU 1af4:1050 found: the voice runs on NVIDIA, AMD and Intel GPUs only on Linux"
        );
    }

    #[test]
    fn amd_and_intel_run_vulkan() {
        assert!(Vendor::Amd.runs_vulkan());
        assert!(Vendor::Intel.runs_vulkan());
        assert!(!Vendor::Nvidia.runs_vulkan());
        assert!(!Vendor::Other.runs_vulkan());
    }
}
