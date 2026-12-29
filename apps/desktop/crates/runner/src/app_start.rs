//! #EXP-2939: with "Run in the background" on, the app starts with the
//! computer too, without a window: it draws the tray and has the voice agent.
//!
//! Linux: an entry in the person's autostart folder ([`follow`]); the service
//! may be up before anybody signed in. macOS and Windows: the service, which
//! starts at sign-in there, starts it ([`start`]), so the system lists one
//! thing that opens by itself.

use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Started by the system or a tray: no window comes up.
pub const HIDDEN_ARG: &str = "--background";

/// The switch is at `on`: the autostart entry follows it. Only the app can
/// write one (it knows its program); anybody takes it away.
pub fn follow(on: bool) {
    if !cfg!(target_os = "linux") || api::data_dir_override().is_some() {
        return;
    }
    let Some(file) = dirs::config_dir().map(|dir| dir.join("autostart/at.exponential.desktop")) else { return };
    if let Err(err) = follow_at(&file, on, crate::inside_app::program().as_deref()) {
        log::warn!("{}: {err}", file.display());
    }
}

fn follow_at(file: &Path, on: bool, program: Option<&Path>) -> std::io::Result<()> {
    if !on {
        return match std::fs::remove_file(file) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        };
    }
    let Some(program) = program else { return Ok(()) };
    let exec = format!("Exec={} {HIDDEN_ARG}", exec_escape(program));
    // One the person turned off in their desktop's own list stays off.
    if std::fs::read_to_string(file).is_ok_and(|text| text.lines().any(|line| line == exec)) {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Exponential Desktop has its own.
    std::fs::write(
        file,
        format!("[Desktop Entry]\nType=Application\nName=Exponential\n{exec}\nIcon=at.exponential\nTerminal=false\nNoDisplay=true\nNotShowIn=Exponential;\nX-GNOME-Autostart-enabled=true\n"),
    )
}

/// The service, at sign-in, starts the app: the one it is the program of,
/// else the one that says it is on this computer.
pub fn start(data_dir: &Path) {
    let Some(program) = crate::inside_app::program().or_else(|| told(data_dir)) else { return };
    let mut command = if cfg!(target_os = "macos") {
        let Some(bundle) = bundle(&program) else { return };
        let mut command = terminal::process::background_command("/usr/bin/open");
        // Behind the other windows. Not hidden (`-j`) too: a popup of a hidden
        // app stays off the screen, and the app opens no window anyway.
        command.arg("-g").arg(bundle).args(["--args", HIDDEN_ARG]);
        command
    } else if cfg!(windows) {
        let mut command = terminal::process::background_command(&program);
        command.arg(HIDDEN_ARG);
        command
    } else {
        return;
    };
    log::info!("starting the app for its tray: {}", program.display());
    match command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(err) => log::warn!("start the app: {err}"),
    }
}

/// Where the app is, as it wrote itself (`ui::tray_host::APP_FILE`).
fn told(data_dir: &Path) -> Option<PathBuf> {
    let told: serde_json::Value = serde_json::from_slice(&std::fs::read(data_dir.join("app.json")).ok()?).ok()?;
    Some(PathBuf::from(told["exe"].as_str()?)).filter(|exe| exe.exists())
}

fn bundle(program: &Path) -> Option<PathBuf> {
    program.ancestors().find(|dir| dir.extension().is_some_and(|ext| ext == "app")).map(Path::to_path_buf)
}

/// Render an executable path as ONE Exec argument per the Desktop Entry spec.
/// An unquoted Exec value is split on whitespace, so `~/My Apps/Exp.AppImage`
/// silently resolved to the nonexistent `~/My` and every `exponential://`
/// deep link died with no diagnostic. Quoting rules are the spec's
/// double-escape: inside double quotes, `"` `` ` `` `$` `\` take an escape
/// backslash, and BOTH backslashes then double again for the key-file string
/// layer; literal `%` becomes `%%` so it can't read as a field code.
pub fn exec_escape(path: &Path) -> String {
    let raw = path.display().to_string();
    const NEEDS_QUOTING: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#',
        '(', ')', '`',
    ];
    if !raw.contains(NEEDS_QUOTING) {
        return raw.replace('%', "%%");
    }
    let mut inner = String::with_capacity(raw.len() + 2);
    for c in raw.chars() {
        match c {
            // Literal backslash: `\` → quoting `\\` → key-file `\\\\`.
            '\\' => inner.push_str("\\\\\\\\"),
            // Quoting escape `\<c>`, whose backslash doubles at the
            // key-file layer → `\\<c>`.
            '"' | '`' | '$' => {
                inner.push_str("\\\\");
                inner.push(c);
            }
            '%' => inner.push_str("%%"),
            _ => inner.push(c),
        }
    }
    format!("\"{inner}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_autostart_entry_follows_the_switch() {
        let dir = std::env::temp_dir().join(format!("exp-app-start-{}", std::process::id()));
        let file = dir.join("autostart/at.exponential.desktop");
        let _ = std::fs::remove_dir_all(&dir);
        follow_at(&file, false, None).unwrap();
        follow_at(&file, true, None).unwrap();
        assert!(!file.exists(), "without the app there is nothing to start");
        follow_at(&file, true, Some(Path::new("/home/a/My Apps/E.AppImage"))).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("Exec=\"/home/a/My Apps/E.AppImage\" --background\n"));
        // Turned off in the desktop's own list.
        std::fs::write(&file, text.replace("enabled=true", "enabled=false")).unwrap();
        follow_at(&file, true, Some(Path::new("/home/a/My Apps/E.AppImage"))).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("enabled=false"));
        // The app moved.
        follow_at(&file, true, Some(Path::new("/opt/E.AppImage"))).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("Exec=/opt/E.AppImage --background\n"));
        follow_at(&file, false, None).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_bundle_around_the_program() {
        assert_eq!(bundle(Path::new("/Applications/Exponential.app/Contents/MacOS/exp-desktop")), Some("/Applications/Exponential.app".into()));
        assert_eq!(bundle(Path::new("/usr/bin/exp-desktop")), None);
    }
}
