//! How many threads the model gets: the big and middle cores. llama.cpp
//! splits each step evenly and waits for the slowest thread, so one little
//! core holds all the others back.

/// More threads than this gain nothing on a phone and starve UI and audio.
const MAX_THREADS: usize = 6;

/// The model's thread count on this device.
pub fn model_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    fast_cores().unwrap_or(cores).clamp(2, MAX_THREADS).min(cores.max(1))
}

/// The big and middle cores (`None` = the system does not say).
#[cfg(any(target_os = "android", target_os = "linux"))]
fn fast_cores() -> Option<usize> {
    sysfs_fast_cores(std::path::Path::new("/sys/devices/system/cpu"))
}

/// The performance cores (`perflevel0` is the fastest class).
#[cfg(target_vendor = "apple")]
fn fast_cores() -> Option<usize> {
    let mut count: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    let code = unsafe {
        libc::sysctlbyname(
            c"hw.perflevel0.physicalcpu".as_ptr(),
            (&raw mut count).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (code == 0 && count > 0).then_some(count as usize)
}

#[cfg(not(any(target_os = "android", target_os = "linux", target_vendor = "apple")))]
fn fast_cores() -> Option<usize> {
    None
}

/// Physical cores minus the little ones, from the kernel's capacities, else
/// from the maximum frequencies.
#[cfg(any(target_os = "android", target_os = "linux", test))]
fn sysfs_fast_cores(root: &std::path::Path) -> Option<usize> {
    let read = |cpu: usize, file: &str| {
        std::fs::read_to_string(root.join(format!("cpu{cpu}/{file}")))
            .ok()
            .map(|text| text.trim().to_string())
    };
    // One entry per physical core: a hyperthread names its first sibling.
    let cpus: Vec<usize> = (0..256)
        .take_while(|cpu| root.join(format!("cpu{cpu}")).is_dir())
        .filter(|cpu| {
            read(*cpu, "topology/thread_siblings_list")
                .and_then(|list| list.split([',', '-']).next()?.parse::<usize>().ok())
                .is_none_or(|first| first == *cpu)
        })
        .collect();
    let all = |file: &str| -> Option<Vec<u64>> {
        let values: Option<Vec<u64>> = cpus.iter().map(|cpu| read(*cpu, file)?.parse().ok()).collect();
        values.filter(|values| !values.is_empty())
    };
    // Capacity counts work per clock too, so little cores sit far below the
    // biggest; by frequency alone they are much closer.
    all("cpu_capacity")
        .map(|capacities| without_little(&capacities, 50))
        .or_else(|| all("cpufreq/cpuinfo_max_freq").map(|clocks| without_little(&clocks, 80)))
}

/// The cores above the slowest class, when that class is below `percent` of
/// the fastest (else there are no little cores: all of them).
#[cfg(any(target_os = "android", target_os = "linux", test))]
fn without_little(speeds: &[u64], percent: u64) -> usize {
    let slowest = speeds.iter().copied().min().unwrap_or(0);
    let fastest = speeds.iter().copied().max().unwrap_or(0);
    if slowest * 100 < fastest * percent {
        speeds.iter().filter(|speed| **speed > slowest).count()
    } else {
        speeds.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_cores_do_not_count() {
        // Pixel 7 (4 little, 2 middle, 2 big), by capacity and by clock.
        assert_eq!(without_little(&[160, 160, 160, 160, 498, 498, 1024, 1024], 50), 4);
        let clocks = [
            1_803_000, 1_803_000, 1_803_000, 1_803_000, 2_348_000, 2_348_000, 2_850_000, 2_850_000,
        ];
        assert_eq!(without_little(&clocks, 80), 4);
        // No little cores: two fast classes, or one class.
        assert_eq!(without_little(&[800, 800, 800, 800, 800, 800, 1024, 1024], 50), 8);
        assert_eq!(without_little(&[1024; 4], 50), 4);
    }

    #[test]
    fn sysfs_prefers_capacity_and_skips_hyperthreads() {
        let root = std::env::temp_dir().join(format!("phone-runner-cores-{}", std::process::id()));
        let write = |cpu: usize, file: &str, text: &str| {
            let path = root.join(format!("cpu{cpu}/{file}"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        assert_eq!(sysfs_fast_cores(&root), None);
        for cpu in 0..8 {
            write(cpu, "cpufreq/cpuinfo_max_freq", "2000000\n");
        }
        assert_eq!(sysfs_fast_cores(&root), Some(8));
        for cpu in 0..8 {
            write(cpu, "cpu_capacity", if cpu < 4 { "160\n" } else { "1024\n" });
        }
        assert_eq!(sysfs_fast_cores(&root), Some(4));
        write(7, "topology/thread_siblings_list", "6-7\n");
        assert_eq!(sysfs_fast_cores(&root), Some(3));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn this_machine_gets_a_sane_count() {
        assert!((1..=MAX_THREADS).contains(&model_threads()));
    }
}
