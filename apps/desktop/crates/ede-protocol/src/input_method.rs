//! Settings › Input Method (#AOS-15, `[input_method] use`): the programs
//! that write Chinese, Japanese, Korean and the like. The compositor starts
//! the chosen one; the apps find it through [`InputMethod::environment`].

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputMethod {
    Ibus,
    Fcitx5,
}

impl InputMethod {
    pub const ALL: [InputMethod; 2] = [InputMethod::Ibus, InputMethod::Fcitx5];

    /// As `[input_method] use` and the page's Select have it.
    pub fn id(self) -> &'static str {
        match self {
            InputMethod::Ibus => "ibus",
            InputMethod::Fcitx5 => "fcitx5",
        }
    }

    pub fn from_id(id: &str) -> Option<InputMethod> {
        InputMethod::ALL.into_iter().find(|m| m.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            InputMethod::Ibus => "IBus",
            InputMethod::Fcitx5 => "Fcitx 5",
        }
    }

    /// Where the packages put it: only the one there is let near the
    /// person's keys (ede-compositor's `handlers::input_method`).
    pub fn program(self) -> &'static str {
        match self {
            InputMethod::Ibus => "/usr/bin/ibus-daemon",
            InputMethod::Fcitx5 => "/usr/bin/fcitx5",
        }
    }

    /// Its own settings: the languages and the key that switches them.
    pub fn settings(self) -> &'static str {
        match self {
            InputMethod::Ibus => "ibus-setup",
            InputMethod::Fcitx5 => "fcitx5-configtool",
        }
    }

    /// What an app is started with. GTK talks to IBus through its module;
    /// to Fcitx through the compositor, its module only in an X11 window.
    pub fn environment(self) -> [(&'static str, &'static str); 3] {
        match self {
            InputMethod::Ibus => [("GTK_IM_MODULE", "ibus"), ("QT_IM_MODULE", "ibus"), ("XMODIFIERS", "@im=ibus")],
            InputMethod::Fcitx5 => [("GTK_IM_MODULE", "wayland:fcitx"), ("QT_IM_MODULE", "fcitx"), ("XMODIFIERS", "@im=fcitx")],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_the_files() {
        for m in InputMethod::ALL {
            assert_eq!(serde_json::to_value(m).unwrap(), m.id());
            assert_eq!(InputMethod::from_id(m.id()), Some(m));
        }
        assert_eq!(InputMethod::from_id("none"), None);
    }
}
