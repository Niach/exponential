//! #ARC-46: whether a game or another big program needs the graphics card:
//! then the speech models stay out of it.

/// A program that holds this much of the card is a big one.
#[cfg(any(target_os = "linux", test))]
const BIG: u64 = 2_000_000_000;
/// Beside a big program the models (3.6 GB together) stay away when less than
/// this is free for them: it may want more. With more there is room for both.
#[cfg(any(target_os = "linux", test))]
const ROOM: u64 = 6_000_000_000;

/// What draws the desktop: its memory is everybody's windows.
#[cfg(any(target_os = "linux", test))]
const DESKTOP: [&str; 9] =
    ["Xorg", "Xwayland", "gnome-shell", "kwin_x11", "kwin_wayland", "cinnamon", "mutter", "plasmashell", "ede-compositor"];

/// Who needs the card now; `None` = nobody we know of. Cheap enough to ask
/// every few seconds.
pub(crate) fn taken() -> Option<String> {
    imp::taken()
}

/// A program on the card.
#[cfg(any(target_os = "linux", test))]
struct User {
    name: String,
    command: String,
    bytes: u64,
}

/// The big program that leaves the models too little of a card with `free`
/// bytes.
#[cfg(any(target_os = "linux", test))]
fn crowded(users: &[User], free: u64) -> Option<&str> {
    // An older version's speech worker still holds its own models.
    let ours = |user: &&User| user.command.split('\0').any(|arg| arg == etalk::ARGV_MARKER || arg == etalk::ENGINE_MARKER);
    // The driver says all ones for "unknown".
    let known = |user: &&User| user.bytes != u64::MAX;
    let held: u64 = users.iter().filter(ours).filter(known).map(|user| user.bytes).sum();
    if free.saturating_add(held) >= ROOM {
        return None;
    }
    users.iter().filter(known).find(|user| user.bytes >= BIG && !ours(user) && !DESKTOP.contains(&user.name.as_str())).map(|user| user.name.as_str())
}

/// Whether this environment is one that Steam, Lutris or Heroic start a game
/// with (Steam's own programs carry 0 or nothing).
#[cfg(any(target_os = "linux", test))]
fn is_game(environ: &[u8]) -> bool {
    const MARKS: [&[u8]; 3] = [b"SteamAppId=", b"LUTRIS_GAME_UUID=", b"HEROIC_APP_NAME="];
    environ
        .split(|byte| *byte == 0)
        .any(|var| MARKS.iter().any(|mark| var.strip_prefix(*mark).is_some_and(|game| !game.is_empty() && game != b"0")))
}

#[cfg(target_os = "linux")]
mod imp {
    use std::ffi::{c_int, c_uint, c_void};
    use std::path::PathBuf;
    use std::sync::OnceLock;

    use super::User;

    fn proc(pid: u32, file: &str) -> Vec<u8> {
        std::fs::read(PathBuf::from("/proc").join(pid.to_string()).join(file)).unwrap_or_default()
    }

    fn name(pid: u32) -> String {
        String::from_utf8_lossy(&proc(pid, "comm")).trim().to_string()
    }

    pub fn taken() -> Option<String> {
        let pids = std::fs::read_dir("/proc").ok()?.flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
        if let Some(game) = pids.into_iter().find(|pid| super::is_game(&proc(*pid, "environ"))) {
            return Some(name(game));
        }
        nvidia()?.cards().into_iter().find_map(|(users, free)| {
            let users: Vec<User> = users
                .into_iter()
                .map(|(pid, bytes)| User { name: name(pid), command: String::from_utf8_lossy(&proc(pid, "cmdline")).into_owned(), bytes })
                .collect();
            super::crowded(&users, free).map(str::to_string)
        })
    }

    /// `nvmlProcessInfo_t` of the `_v3` functions.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Process {
        pid: c_uint,
        used: u64,
        instance: c_uint,
        compute: c_uint,
    }

    /// `nvmlMemory_t`.
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        total: u64,
        free: u64,
        used: u64,
    }

    type Device = *mut c_void;
    type Running = unsafe extern "C" fn(Device, *mut c_uint, *mut Process) -> c_int;

    /// The driver's own library: who uses how much of an NVIDIA card.
    struct Nvml {
        count: unsafe extern "C" fn(*mut c_uint) -> c_int,
        device: unsafe extern "C" fn(c_uint, *mut Device) -> c_int,
        memory: unsafe extern "C" fn(Device, *mut Memory) -> c_int,
        running: [Running; 2],
        _library: libloading::Library,
    }

    fn nvidia() -> Option<&'static Nvml> {
        static NVML: OnceLock<Option<Nvml>> = OnceLock::new();
        NVML.get_or_init(|| {
            // SAFETY: the signatures are nvml.h's.
            unsafe {
                let library = libloading::Library::new("libnvidia-ml.so.1").ok()?;
                let init: unsafe extern "C" fn() -> c_int = *library.get(b"nvmlInit_v2\0").ok()?;
                let nvml = Nvml {
                    count: *library.get(b"nvmlDeviceGetCount_v2\0").ok()?,
                    device: *library.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?,
                    memory: *library.get(b"nvmlDeviceGetMemoryInfo\0").ok()?,
                    running: [
                        *library.get(b"nvmlDeviceGetGraphicsRunningProcesses_v3\0").ok()?,
                        *library.get(b"nvmlDeviceGetComputeRunningProcesses_v3\0").ok()?,
                    ],
                    _library: library,
                };
                (init() == 0).then_some(nvml)
            }
        })
        .as_ref()
    }

    impl Nvml {
        /// Each card's programs (process and bytes) and what is free.
        fn cards(&self) -> Vec<(Vec<(u32, u64)>, u64)> {
            let mut all = Vec::new();
            // SAFETY: `found` holds as many entries as `room` says.
            unsafe {
                let mut cards = 0;
                if (self.count)(&mut cards) != 0 {
                    return all;
                }
                for card in 0..cards {
                    let mut device = std::ptr::null_mut();
                    let mut memory = Memory::default();
                    if (self.device)(card, &mut device) != 0 || (self.memory)(device, &mut memory) != 0 {
                        continue;
                    }
                    let mut users = Vec::new();
                    for running in self.running {
                        let mut found = [Process::default(); 256];
                        let mut room = found.len() as c_uint;
                        if running(device, &mut room, found.as_mut_ptr()) == 0 {
                            users.extend(found[..found.len().min(room as usize)].iter().map(|process| (process.pid, process.used)));
                        }
                    }
                    // One that draws and computes is in both lists.
                    users.sort_unstable();
                    users.dedup_by_key(|(pid, _)| *pid);
                    all.push((users, memory.free));
                }
            }
            all
        }
    }
}

#[cfg(windows)]
mod imp {
    /// Windows itself knows about a game that has the whole screen.
    pub fn taken() -> Option<String> {
        use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
        let mut state = 0;
        // SAFETY: only writes the state.
        let asked = unsafe { SHQueryUserNotificationState(&mut state) };
        (asked == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN).then(|| "a game".to_string())
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    pub fn taken() -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_is_told_by_its_launchers_mark() {
        assert!(is_game(b"A=1\0LUTRIS_GAME_UUID=5e1b\0") && is_game(b"HEROIC_APP_NAME=Quail"));
        assert!(is_game(b"HOME=/home/a\0SteamAppId=570\0PATH=/bin\0"));
        assert!(!is_game(b"HOME=/home/a\0SteamAppId=0\0"));
        assert!(!is_game(b"SteamAppId=\0NOTSteamAppId=570\0"));
        assert!(!is_game(b""));
    }

    #[test]
    fn a_big_program_counts_when_it_leaves_too_little() {
        const GB: u64 = 1_000_000_000;
        let user = |name: &str, command: &str, bytes| User { name: name.into(), command: command.into(), bytes };
        let blender = |bytes| user("blender", "blender\0scene.blend\0", bytes);
        assert_eq!(crowded(&[blender(7 * GB)], 5 * GB), Some("blender"));
        assert_eq!(crowded(&[blender(7 * GB)], 6 * GB), None, "room for both");
        assert_eq!(crowded(&[blender(GB)], GB), None, "a small card, no big program");
        assert_eq!(crowded(&[user("Xorg", "/usr/lib/xorg/Xorg\0:0\0", 3 * GB)], GB), None);
        assert_eq!(crowded(&[user("game", "game\0", u64::MAX)], GB), None, "a driver that doesn't say");
        // What our own models hold is there for them.
        let engine = user("exe", "/proc/self/exe\0__speech-engine\0--data-dir\0/x\0", 3 * GB);
        let older = user("exponential", "exponential\0__speech-worker\0--data-dir\0/x\0", 3 * GB);
        assert_eq!(crowded(&[engine, older], GB), None);
        let engine = user("exe", "/proc/self/exe\0__speech-engine\0", 3 * GB);
        assert_eq!(crowded(&[engine, blender(7 * GB)], 4 * GB), None);
    }
}
