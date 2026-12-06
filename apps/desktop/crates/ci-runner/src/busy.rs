//! Pause while busy (#EXP-2174, the gaming hook moved into the runner): with
//! `pauseWhenBusy` on, the runner claims no job while a game runs. A running
//! job goes on (it was claimed when the machine was free); the next one waits
//! for the game to end. #EXP-2377 (Danny 2026-12-06: "only games"): a
//! full-screen app (a browser, a video) no longer pauses it.

/// Why the machine counts as busy right now, or `None`.
pub fn busy_reason() -> Option<&'static str> {
    game_running().then_some("a game is running")
}

/// One process's `/proc/<pid>/cmdline` (NUL-separated) names a game launch:
/// Steam's `reaper SteamLaunch AppId=…`, Lutris' wrapper or gamescope.
pub fn cmdline_is_game(cmdline: &[u8]) -> bool {
    cmdline.split(|b| *b == 0).any(|arg| {
        let name = arg.rsplit(|b| *b == b'/').next().unwrap_or(arg);
        arg == b"SteamLaunch" || name == b"lutris-wrapper" || name == b"gamescope"
    })
}

#[cfg(target_os = "linux")]
fn game_running() -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else { return false };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        name.to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            && std::fs::read(entry.path().join("cmdline")).is_ok_and(|cmdline| cmdline_is_game(&cmdline))
    })
}

#[cfg(not(target_os = "linux"))]
fn game_running() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::cmdline_is_game;

    #[test]
    fn steam_lutris_and_gamescope_launches_are_games() {
        assert!(cmdline_is_game(b"/home/u/.steam/ubuntu12_32/reaper\0SteamLaunch\0AppId=570\0--\0dota2\0"));
        assert!(cmdline_is_game(b"/usr/bin/lutris-wrapper\0Game\0"));
        assert!(cmdline_is_game(b"gamescope\0-f\0--\0game\0"));
    }

    #[test]
    fn the_steam_client_and_other_processes_are_not() {
        assert!(!cmdline_is_game(b"/home/u/.steam/steam/ubuntu12_32/steam\0-silent\0"));
        assert!(!cmdline_is_game(b"cargo\0test\0SteamLaunchpad\0"));
        assert!(!cmdline_is_game(b""));
    }
}
