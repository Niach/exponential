//! arcOS's directory (`arcos`) under the XDG config, state, data and cache
//! homes, and how a person's `exponential-desktop` becomes it (#AOS-2,
//! #AOS-62), in two steps:
//!
//! 1. The upgrade lands in a running session. Its compositor stays the old
//!    one and keeps using the old name, while every program that restarts is
//!    a new one. Each of those calls [`link_at_start`] before it opens
//!    anything: `arcos` becomes a link to the person's own directory, so old
//!    and new programs share the same files. Nothing is renamed under open
//!    files, watches or a running git, and making the link is atomic, so
//!    programs starting together cannot get in each other's way.
//! 2. The next login ([`migrate_legacy_dirs`], `arcos-session`) turns it
//!    round before any program runs: the directory is `arcos`, the old name
//!    links to it.

use std::path::{Path, PathBuf};

/// The directory under the XDG config, state, data and cache homes (#AOS-2).
pub const DIR: &str = "arcos";
/// What the homes' directory was called before: Exponential Desktop's
/// (left behind as a link to the new one for one release, so an older
/// exponential-app still finds it), then the 0.1.x `ede` package's.
pub const LEGACY_DIRS: [&str; 2] = ["exponential-desktop", "ede"];

/// The XDG config, state, data and cache homes (`$XDG_*_HOME`, else under `$HOME`).
pub fn xdg_homes() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    [("XDG_CONFIG_HOME", ".config"), ("XDG_STATE_HOME", ".local/state"), ("XDG_DATA_HOME", ".local/share"), ("XDG_CACHE_HOME", ".cache")]
        .iter()
        .filter_map(|(var, rel)| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home.as_ref().map(|h| h.join(rel))))
        .collect()
}

/// The old name in `home` that holds the person's files: a directory, or a
/// person's link to one (a dotfile manager's; it moves as the link itself).
/// The link a move leaves behind (to `arcos`) is not one.
fn legacy_dir(home: &Path) -> Option<&'static str> {
    LEGACY_DIRS.into_iter().find(|name| {
        let old = home.join(name);
        match std::fs::symlink_metadata(&old) {
            Ok(m) if m.is_symlink() => std::fs::read_link(&old).is_ok_and(|to| to != Path::new(DIR)) && old.is_dir(),
            Ok(m) => m.is_dir(),
            Err(_) => false,
        }
    })
}

/// Whether `new` is [`link_legacy_dirs`]'s link.
fn is_our_link(new: &Path) -> bool {
    std::fs::read_link(new).is_ok_and(|to| LEGACY_DIRS.iter().any(|name| to == Path::new(name)))
}

/// Until the login that moves it, `arcos` is a link to the person's old
/// directory, in each home where nothing has that name yet. An `arcos` that
/// is there stays as it is (whoever comes second finds the first one's link).
pub fn link_legacy_dirs(homes: &[PathBuf]) {
    for home in homes {
        if let Some(old) = legacy_dir(home) {
            // Fails when `arcos` exists, whatever it is.
            let _ = std::os::unix::fs::symlink(old, home.join(DIR));
        }
    }
}

/// [`link_legacy_dirs`] over this process's homes: the first thing an arcOS
/// program does. Only an installed one: a build run from a checkout (tests,
/// a nested dev session) never touches the person's directories.
pub fn link_at_start() {
    if std::env::current_exe().is_ok_and(|exe| exe.starts_with("/usr")) {
        link_legacy_dirs(&xdg_homes());
    }
}

/// The upgrades from Exponential Desktop and from the `ede` package: each
/// home's old directory (the shell's documents with their git history,
/// compositor.toml, the crash count, the MCP audit, the secrets) becomes
/// `arcos`, once; the first old name that is a directory (or a person's
/// link to one) moves, and Exponential Desktop's name stays as a link to
/// the new one. An `arcos` that is there already stays when the old one is
/// `ede`'s; next to Exponential Desktop's it was made by 0.2.66's programs
/// between the upgrade and this login (later ones link instead,
/// [`link_legacy_dirs`]), so it goes aside as `arcos.before-move-<seconds>`,
/// never deleted, and the person's own moves in. Only at a login
/// (`arcos-session`), when no program uses them. Returns the directories
/// that moved.
pub fn migrate_legacy_dirs(homes: &[PathBuf]) -> Vec<PathBuf> {
    homes
        .iter()
        .filter_map(|home| {
            let new = home.join(DIR);
            let old = home.join(legacy_dir(home)?);
            let from_desktop = old.file_name().is_some_and(|n| n == LEGACY_DIRS[0]);
            if is_our_link(&new) {
                std::fs::remove_file(&new).ok()?;
            } else if std::fs::symlink_metadata(&new).is_ok() {
                if !from_desktop {
                    return None;
                }
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
                std::fs::rename(&new, home.join(format!("{DIR}.before-move-{secs}"))).ok()?;
            }
            std::fs::rename(&old, &new).ok()?;
            if from_desktop {
                let _ = std::os::unix::fs::symlink(DIR, &old);
            }
            Some(new)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_directories_move_once() {
        let root = std::env::temp_dir().join(format!("arcos-session-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (config, state, data, cache) = (root.join("config"), root.join("state"), root.join("data"), root.join("cache"));
        // config: Exponential Desktop's (and a stale ede beside it); state:
        // ede's only; data: an arcos the old session's helpers made after
        // the upgrade; cache: a dotfile manager's link to a directory elsewhere.
        std::fs::create_dir_all(config.join("exponential-desktop/ui")).unwrap();
        std::fs::write(config.join("exponential-desktop/ui/panel.json"), "{}").unwrap();
        std::fs::create_dir_all(config.join("ede")).unwrap();
        std::fs::create_dir_all(state.join("ede")).unwrap();
        std::fs::write(state.join("ede/crashes"), "1\n").unwrap();
        std::fs::create_dir_all(data.join("arcos")).unwrap();
        std::fs::write(data.join("arcos/factory"), "").unwrap();
        std::fs::create_dir_all(data.join("exponential-desktop")).unwrap();
        std::fs::write(data.join("exponential-desktop/theirs"), "").unwrap();
        std::fs::create_dir_all(cache.join("dotfiles/desktop")).unwrap();
        std::fs::write(cache.join("dotfiles/desktop/kept"), "").unwrap();
        std::os::unix::fs::symlink("dotfiles/desktop", cache.join("exponential-desktop")).unwrap();
        let homes = [config.clone(), state.clone(), data.clone(), cache.clone()];
        let moved = migrate_legacy_dirs(&homes);
        assert_eq!(moved, [config.join(DIR), state.join(DIR), data.join(DIR), cache.join(DIR)]);
        assert!(cache.join("arcos/kept").exists(), "a linked directory moves as its link");
        assert!(config.join("arcos/ui/panel.json").exists());
        assert_eq!(std::fs::read_link(config.join("exponential-desktop")).unwrap(), Path::new(DIR), "the old name links to the new one");
        assert!(config.join("exponential-desktop/ui/panel.json").exists(), "an older app still finds its files");
        assert!(config.join("ede").is_dir(), "only the newest old directory moves");
        assert!(state.join("arcos/crashes").exists() && !state.join("ede").exists() && !state.join("exponential-desktop").exists(), "ede's leaves no link");
        assert!(data.join("arcos/theirs").exists(), "the person's directory wins over one made after the upgrade");
        let aside: Vec<_> = std::fs::read_dir(&data).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("arcos.before-move-")).collect();
        assert_eq!(aside.len(), 1, "the one made after the upgrade goes aside: {aside:?}");
        assert!(data.join(&aside[0]).join("factory").exists());
        // ede's beside an arcos: the arcos stays.
        let only_ede = root.join("ede-only");
        std::fs::create_dir_all(only_ede.join("arcos")).unwrap();
        std::fs::create_dir_all(only_ede.join("ede")).unwrap();
        assert!(migrate_legacy_dirs(&[only_ede.clone()]).is_empty());
        assert!(only_ede.join("ede").is_dir());
        assert!(migrate_legacy_dirs(&homes).is_empty(), "once");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("arcos-dirs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn aside(home: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(home).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("arcos.before-move-")).collect()
    }

    /// #AOS-62: what a new program writes between the upgrade and the next
    /// login is in the person's own directory, before and after that login.
    #[test]
    fn a_change_before_the_next_login_is_kept() {
        let home = scratch("kept");
        let (old, new) = (home.join("exponential-desktop"), home.join("arcos"));
        std::fs::create_dir_all(old.join("secrets")).unwrap();
        std::fs::write(old.join("compositor.toml"), "margin = 1").unwrap();
        let homes = [home.clone()];
        link_legacy_dirs(&homes);
        assert_eq!(std::fs::read_to_string(new.join("compositor.toml")).unwrap(), "margin = 1", "theirs at once");
        // As the programs write: a temporary file and a rename.
        std::fs::write(new.join("tmp"), "margin = 2").unwrap();
        std::fs::rename(new.join("tmp"), new.join("compositor.toml")).unwrap();
        std::fs::write(old.join("secrets/store"), "from the old compositor's path").unwrap();
        assert_eq!(std::fs::read_to_string(old.join("compositor.toml")).unwrap(), "margin = 2", "the running compositor reads it");
        assert_eq!(migrate_legacy_dirs(&homes), [new.clone()]);
        assert!(std::fs::symlink_metadata(&new).unwrap().is_dir(), "a directory after the login");
        assert_eq!(std::fs::read_link(&old).unwrap(), Path::new(DIR));
        assert_eq!(std::fs::read_to_string(new.join("compositor.toml")).unwrap(), "margin = 2");
        assert!(new.join("secrets/store").exists());
        assert!(aside(&home).is_empty(), "nothing went aside");
        link_legacy_dirs(&homes);
        assert!(migrate_legacy_dirs(&homes).is_empty() && new.join("secrets/store").exists(), "once");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Programs starting together: one directory, nothing set aside, every
    /// program's first write in it.
    #[test]
    fn programs_starting_together_share_one_directory() {
        let root = scratch("together");
        for round in 0..50 {
            let home = root.join(round.to_string());
            std::fs::create_dir_all(home.join("exponential-desktop")).unwrap();
            let start = std::sync::Barrier::new(8);
            std::thread::scope(|s| {
                for n in 0..8 {
                    let (home, start) = (&home, &start);
                    s.spawn(move || {
                        start.wait();
                        link_legacy_dirs(std::slice::from_ref(home));
                        std::fs::create_dir_all(home.join("arcos/ui")).unwrap();
                        std::fs::write(home.join(format!("arcos/ui/{n}")), "").unwrap();
                    });
                }
            });
            assert_eq!(std::fs::read_dir(home.join("exponential-desktop/ui")).unwrap().count(), 8);
            assert!(aside(&home).is_empty());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Someone on 0.2.66 who has not logged in since the upgrade has both
    /// directories: theirs is left alone while programs run; the login
    /// moves the old one in and keeps the other beside it.
    #[test]
    fn an_arcos_made_by_0_2_66_goes_aside_at_the_login_only() {
        let home = scratch("0-2-66");
        std::fs::create_dir_all(home.join("exponential-desktop")).unwrap();
        std::fs::write(home.join("exponential-desktop/theirs"), "").unwrap();
        std::fs::create_dir_all(home.join("arcos")).unwrap();
        std::fs::write(home.join("arcos/since"), "").unwrap();
        let homes = [home.clone()];
        link_legacy_dirs(&homes);
        assert!(home.join("arcos/since").exists() && home.join("exponential-desktop/theirs").exists() && aside(&home).is_empty());
        migrate_legacy_dirs(&homes);
        assert!(home.join("arcos/theirs").exists());
        assert!(aside(&home)[0].join("since").exists(), "kept beside it");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Nothing to link to: no `arcos` appears (a new install, a moved one).
    #[test]
    fn no_link_without_an_old_directory() {
        let home = scratch("none");
        link_legacy_dirs(std::slice::from_ref(&home));
        std::os::unix::fs::symlink(DIR, home.join("exponential-desktop")).unwrap();
        link_legacy_dirs(std::slice::from_ref(&home));
        assert!(std::fs::symlink_metadata(home.join(DIR)).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }
    /// Every program that opens the directories calls [`link_at_start`]
    /// before its diagnostics (they make the cache's). Not `arcos-secrets`:
    /// the compositor hands it its paths; not `arcos-ctl`: it opens none.
    /// The shell and the sealed surfaces: ede-shell's own test.
    #[test]
    fn every_program_links_first() {
        for (program, source) in [
            ("arcos-compositor", include_str!("../../ede-compositor/src/main.rs")),
            ("arcos-session", include_str!("../../ede-session/src/main.rs")),
            ("arcos-services", include_str!("../../ede-services/src/main.rs")),
            ("arcos-theme", include_str!("../../ede-theme/src/main.rs")),
            ("arcos-ui", include_str!("../../ede-ui/src/main.rs")),
            ("the portal", include_str!("../../ede-portal/src/main.rs")),
        ] {
            let main = &source[source.find("\nfn main(").expect("a main")..];
            let link = main.find("ede_dirs::link_at_start();").unwrap_or_else(|| panic!("{program} does not link"));
            let before = &main[..link];
            assert!(!before.contains("ede_observability::init") && !before.contains("Paths::from_env"), "{program} opens the directories before it links");
        }
    }
}
