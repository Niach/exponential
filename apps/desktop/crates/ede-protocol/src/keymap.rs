//! #AOS-15: the desktop's keyboard shortcuts: what each one is called, where
//! Settings lists it and the keys it has unless the person chose others
//! (`compositor.toml`'s `[shortcuts]`). The compositor runs them, the shell
//! shows and changes them; both read this one table.
//!
//! Keys are written as the compositor's triggers: `CTRL+ALT+SHIFT+LOGO+key`,
//! the modifiers in that order, the key as xkb names it.

/// One thing a shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub keys: &'static [&'static str],
}

const fn command(group: &'static str, id: &'static str, label: &'static str, keys: &'static [&'static str]) -> Command {
    Command { id, group, label, keys }
}

pub const DESKTOP: &str = "Desktop";
pub const WINDOWS: &str = "Windows";
pub const WORKSPACES: &str = "Workspaces";
pub const SCREENSHOTS: &str = "Screenshots";

/// The groups in the order Settings lists them.
pub const GROUPS: [&str; 4] = [DESKTOP, WINDOWS, WORKSPACES, SCREENSHOTS];

/// Every shortcut the person may change.
pub const COMMANDS: &[Command] = &[
    command(DESKTOP, "terminal", "Terminal", &["CTRL+ALT+t"]),
    command(DESKTOP, "agent.toggle", "Assistant", &["LOGO+a"]),
    command(DESKTOP, "spaces.toggle", "Agent spaces", &["LOGO+g"]),
    command(DESKTOP, "clipboard.toggle", "Clipboard history", &["LOGO+v"]),
    command(DESKTOP, "notifications.open", "Notifications", &["LOGO+n"]),
    command(DESKTOP, "notifications.clear", "Clear notifications", &["SHIFT+LOGO+c"]),
    command(DESKTOP, "desktop.show", "Show the desktop", &["LOGO+d"]),
    command(DESKTOP, "layout.next", "Next keyboard layout", &["LOGO+space"]),
    command(DESKTOP, "layout.prev", "Previous keyboard layout", &["SHIFT+LOGO+space"]),
    command(DESKTOP, "lock", "Lock the screen", &["LOGO+l", "CTRL+ALT+l"]),
    command(DESKTOP, "logout", "Log out", &["SHIFT+LOGO+e"]),
    command(WINDOWS, "window.close", "Close", &["ALT+F4"]),
    command(WINDOWS, "window.maximize", "Maximize or restore", &["ALT+F10"]),
    command(WINDOWS, "window.restore", "Restore", &["ALT+F5"]),
    command(WINDOWS, "window.move", "Move", &["ALT+F7"]),
    command(WINDOWS, "window.resize", "Resize", &["ALT+F8"]),
    command(WINDOWS, "window.menu", "Window menu", &["ALT+space"]),
    command(WINDOWS, "window.tile-left", "Tile left", &["LOGO+Left"]),
    command(WINDOWS, "window.tile-right", "Tile right", &["LOGO+Right"]),
    command(WINDOWS, "window.tile-up", "Tile up", &["LOGO+Up"]),
    command(WINDOWS, "window.tile-down", "Tile down", &["LOGO+Down"]),
    command(WINDOWS, "window.display-left", "Move to the display on the left", &["SHIFT+LOGO+Left"]),
    command(WINDOWS, "window.display-right", "Move to the display on the right", &["SHIFT+LOGO+Right"]),
    command(WINDOWS, "window.display-up", "Move to the display above", &["SHIFT+LOGO+Up"]),
    command(WINDOWS, "window.display-down", "Move to the display below", &["SHIFT+LOGO+Down"]),
    command(WORKSPACES, "expo.toggle", "All workspaces", &["CTRL+ALT+Up", "ALT+F1"]),
    command(WORKSPACES, "scale.toggle", "All windows", &["CTRL+ALT+Down"]),
    command(WORKSPACES, "workspace.prev", "Previous workspace", &["CTRL+ALT+Left"]),
    command(WORKSPACES, "workspace.next", "Next workspace", &["CTRL+ALT+Right"]),
    command(WORKSPACES, "window.workspace-prev", "Move window to the previous workspace", &["CTRL+ALT+SHIFT+Left"]),
    command(WORKSPACES, "window.workspace-next", "Move window to the next workspace", &["CTRL+ALT+SHIFT+Right"]),
    command(SCREENSHOTS, "screenshot", "Whole screen", &["Print"]),
    command(SCREENSHOTS, "screenshot.area", "Area", &["SHIFT+Print"]),
    command(SCREENSHOTS, "screenshot.window", "Window", &["ALT+Print"]),
    command(SCREENSHOTS, "screenshot.clip", "Copy the whole screen", &["CTRL+Print"]),
    command(SCREENSHOTS, "screenshot.area-clip", "Copy an area", &["CTRL+SHIFT+Print"]),
    command(SCREENSHOTS, "screenshot.window-clip", "Copy a window", &["CTRL+ALT+Print"]),
];

/// The keys no shortcut may take, with what they do: the switcher and the
/// taskbar's apps (a family of keys each), and the ways out of a session
/// that went wrong.
pub const RESERVED: &[(&str, &[&str])] = &[
    ("Switch windows", &["ALT+Tab", "ALT+SHIFT+Tab"]),
    ("Switch the app's windows", &["ALT+grave", "ALT+SHIFT+grave"]),
    ("Open a panel app", &["LOGO+1", "LOGO+2", "LOGO+3", "LOGO+4", "LOGO+5", "LOGO+6", "LOGO+7", "LOGO+8", "LOGO+9"]),
    ("Start a panel app again", &["SHIFT+LOGO+1", "SHIFT+LOGO+2", "SHIFT+LOGO+3", "SHIFT+LOGO+4", "SHIFT+LOGO+5", "SHIFT+LOGO+6", "SHIFT+LOGO+7", "SHIFT+LOGO+8", "SHIFT+LOGO+9"]),
    ("Restart the shell", &["SHIFT+LOGO+r"]),
    ("Release the pointer", &["CTRL+ALT+Delete", "CTRL+ALT+KP_Delete"]),
    (
        "Text console",
        &["CTRL+ALT+F1", "CTRL+ALT+F2", "CTRL+ALT+F3", "CTRL+ALT+F4", "CTRL+ALT+F5", "CTRL+ALT+F6", "CTRL+ALT+F7", "CTRL+ALT+F8", "CTRL+ALT+F9", "CTRL+ALT+F10", "CTRL+ALT+F11", "CTRL+ALT+F12"],
    ),
    (
        "Magnifier",
        &["ALT+LOGO+8", "ALT+LOGO+KP_8", "ALT+LOGO+equal", "ALT+LOGO+plus", "ALT+LOGO+minus", "ALT+SHIFT+LOGO+equal", "ALT+SHIFT+LOGO+plus", "ALT+SHIFT+LOGO+minus", "ALT+LOGO+KP_Add", "ALT+LOGO+KP_Subtract"],
    ),
    ("Volume", &["XF86AudioRaiseVolume", "XF86AudioLowerVolume", "XF86AudioMute", "XF86AudioMicMute"]),
    ("Brightness", &["XF86MonBrightnessUp", "XF86MonBrightnessDown"]),
    ("Media keys", &["XF86AudioPlay", "XF86AudioNext", "XF86AudioPrev"]),
];

pub fn by_id(id: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.id == id)
}

/// What a reserved `trigger` does.
pub fn reserved(trigger: &str) -> Option<&'static str> {
    RESERVED.iter().find(|(_, keys)| keys.contains(&trigger)).map(|(label, _)| *label)
}

/// `CTRL+ALT+t` as its key caps: `Ctrl`, `Alt`, `T`.
pub fn caps(trigger: &str) -> Vec<String> {
    trigger.split('+').filter(|part| !part.is_empty()).map(cap).collect()
}

fn cap(part: &str) -> String {
    let named = match part {
        "CTRL" => "Ctrl",
        "ALT" => "Alt",
        "SHIFT" => "Shift",
        "LOGO" => "Super",
        "Left" => "←",
        "Right" => "→",
        "Up" => "↑",
        "Down" => "↓",
        "space" => "Space",
        "Return" => "Enter",
        "Escape" => "Esc",
        "BackSpace" => "Backspace",
        "Prior" | "Page_Up" => "Page Up",
        "Next" | "Page_Down" => "Page Down",
        "Print" => "Print",
        "plus" => "+",
        "minus" => "-",
        "comma" => ",",
        "period" => ".",
        "slash" => "/",
        "backslash" => "\\",
        "semicolon" => ";",
        "apostrophe" => "'",
        "grave" => "`",
        "equal" => "=",
        "bracketleft" => "[",
        "bracketright" => "]",
        "numbersign" => "#",
        "less" => "<",
        "ssharp" => "ß",
        "odiaeresis" => "Ö",
        "adiaeresis" => "Ä",
        "udiaeresis" => "Ü",
        "dead_acute" => "´",
        "dead_circumflex" => "^",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    if part.chars().count() == 1 {
        return part.to_uppercase();
    }
    if let Some(key) = part.strip_prefix("XF86") {
        return key.into();
    }
    if let Some(key) = part.strip_prefix("KP_") {
        return format!("Num {key}");
    }
    part.replace('_', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_own_keys_and_a_listed_group() {
        let mut ids = std::collections::BTreeSet::new();
        let mut keys = std::collections::BTreeSet::new();
        for c in COMMANDS {
            assert!(ids.insert(c.id), "{} twice", c.id);
            assert!(GROUPS.contains(&c.group), "{}", c.id);
            for k in c.keys {
                assert!(keys.insert(*k), "{k} twice");
                assert_eq!(reserved(k), None, "{k}");
            }
        }
    }

    #[test]
    fn key_caps_read_as_on_the_keyboard() {
        assert_eq!(caps("CTRL+ALT+t"), ["Ctrl", "Alt", "T"]);
        assert_eq!(caps("SHIFT+LOGO+Left"), ["Shift", "Super", "←"]);
        assert_eq!(caps("CTRL+odiaeresis"), ["Ctrl", "Ö"]);
        assert_eq!(caps("CTRL+Page_Up"), ["Ctrl", "Page Up"]);
        assert_eq!(caps("CTRL+KP_1"), ["Ctrl", "Num 1"]);
        assert_eq!(caps("XF86Calculator"), ["Calculator"]);
        assert!(caps("").is_empty());
        assert_eq!(reserved("ALT+Tab"), Some("Switch windows"));
        assert_eq!(reserved("ALT+F4"), None);
    }
}
