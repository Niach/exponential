//! #EDE-273 (#EDE-241 P6.1): System Settings, Mint's cinnamon-settings: ONE
//! window of the shell (`settings.express`, a `window` surface: eDE's frame,
//! its own taskbar entry) with the category grid, the live search and the
//! modules in the same window. What it shows is uicore's
//! `system-settings.json` (the catalogue, `settings_grid`,
//! `settings_navigate`); this keeps the window's place and feeds `/settings`.

use serde_json::{json, Value};
use uicore_model::settings::{settings_grid, settings_modules, settings_navigate, SettingsEvent, SettingsKind, SettingsNavigation, SettingsState};

/// The settings window's document (and the start menu's own entry's id).
pub const DOCUMENT: &str = "settings";

/// The window's app id: the start menu's System Settings entry, so the
/// taskbar names the window's button.
pub const APP_ID: &str = "at.exponential.settings";

/// The grid's categories, in `settings.express`'s `grid` List order.
pub const GRID_CATEGORIES: [&str; 5] = ["appearance", "preferences", "hardware", "exponential", "administration"];

/// The page key of a module without tabs, or of a tab. Coding CLIs under its
/// own name is the setup's, which lists the ARC too (#EXP-2939).
fn page_key(page: &str) -> String {
    format!("settings:{}", if page == "coding-clis" { "clis" } else { page })
}

/// The window's place and the tools found on this machine.
#[derive(Debug, Clone, Default)]
pub struct Nav {
    pub state: SettingsState,
    /// The launch modules whose tool is installed (Mint's root tools, the printers' dialog).
    pub installed: Vec<String>,
    /// #EDE-359: the holder pages a holder module's page opened inside it
    /// (an agent from the Agents index), the last one shown; back pops.
    pub doc_stack: Vec<String>,
    /// #EDE-275: an Exponential account is signed in (the app's pages can
    /// open); #AOS-1: the daemon's pages open without one.
    pub signed_in: bool,
    /// #AOS-4: this computer has a local model to show (Local AI is there).
    pub local_ai: bool,
}

/// #AOS-1: a holder module one of whose pages is the daemon's
/// ([`api::bus::DAEMON_PAGES`]): it opens with no Exponential account.
fn has_daemon_page(module: &uicore_model::settings::SettingsModule) -> bool {
    let key = |page: &str| api::bus::DAEMON_PAGES.contains(&page_key(page).as_str());
    key(&module.id) || module.tabs.iter().any(|tab| key(&tab.value))
}

impl Nav {
    /// The launch modules whose command is on `PATH` (the goldens: none, so
    /// a capture never starts a tool of the machine it runs on).
    pub fn probe(demo: bool) -> Self {
        let installed = settings_modules()
            .iter()
            .filter(|m| m.kind == SettingsKind::Launch)
            .filter(|m| !demo && m.command.as_deref().and_then(|c| c.split_whitespace().next()).is_some_and(on_path))
            .map(|m| m.id.clone())
            .collect::<Vec<_>>();
        let mut installed = installed;
        // #EDE-359: a golden of a holder module draws the app's demo page.
        if demo {
            let opened = crate::settings_pages::demo_module();
            installed.extend(settings_modules().iter().filter(|m| m.kind == SettingsKind::Holder && opened.as_deref() == Some(m.id.as_str())).map(|m| m.id.clone()));
        }
        // #AOS-1: `EDE_SHELL_SIGNED_OUT=1` (the goldens): a desktop with no
        // Exponential account, where only the daemon's pages draw.
        let signed_out = std::env::var_os("EDE_SHELL_SIGNED_OUT").is_some_and(|v| !v.is_empty() && v != "0");
        // #AOS-1: the daemon's pages open before the holder has said
        // anything (it starts later, or keeps dying): `set_holder` follows.
        if !demo {
            installed.extend(settings_modules().iter().filter(|m| m.kind == SettingsKind::Holder && has_daemon_page(m) && !m.when_installed).map(|m| m.id.clone()));
        }
        Self { state: SettingsState::default(), installed, doc_stack: Vec::new(), signed_in: demo && !signed_out, local_ai: false }
    }

    /// One step; the new place is kept, a command to launch handed back.
    /// #EDE-359: back inside a holder module first returns to the page the
    /// shown one was opened from.
    pub fn step(&mut self, event: &SettingsEvent) -> SettingsNavigation {
        if matches!(event, SettingsEvent::Back) && self.doc_stack.pop().is_some() {
            return settings_navigate(&self.state, &SettingsEvent::Other, &self.installed);
        }
        let next = settings_navigate(&self.state, event, &self.installed);
        if next.state.module != self.state.module || next.state.tab != self.state.tab {
            self.doc_stack.clear();
        }
        self.state = next.state.clone();
        next
    }

    /// #EDE-359: where the window is (module, tab, the page opened inside
    /// it): a change opens the body at its top.
    pub fn place(&self) -> (String, String, Option<String>) {
        (self.state.module.clone(), self.state.tab.clone(), self.doc_stack.last().cloned())
    }

    /// #EDE-359: the open holder module's page key (`settings:<tab>`, else
    /// `settings:<module>`; a page opened inside it), `None` elsewhere or
    /// signed out.
    pub fn doc_key(&self) -> Option<String> {
        let open = settings_modules().iter().find(|m| m.id == self.state.module)?;
        if open.kind != SettingsKind::Holder || !self.installed.contains(&open.id) {
            return None;
        }
        let key = match self.doc_stack.last() {
            Some(key) => key.clone(),
            None => page_key(if self.state.tab.is_empty() { &open.id } else { &self.state.tab }),
        };
        // #AOS-1: signed out, only the daemon's pages open.
        (self.signed_in || api::bus::DAEMON_PAGES.contains(&key.as_str())).then_some(key)
    }

    /// #EDE-359: the shown holder page asks for another (`go {key}`): it
    /// opens inside the module (back returns).
    /// `settings:back` (a page done: Change email sent) returns to the one
    /// it was opened from.
    pub fn go(&mut self, key: &str) {
        if key == "settings:back" {
            self.doc_stack.pop();
            return;
        }
        if self.doc_key().is_some_and(|now| now != key) && key.starts_with("settings:") {
            self.doc_stack.push(key.to_string());
        }
    }

    /// #EDE-275: the holder can open its pages (an account is signed in):
    /// the Exponential category's holder modules draw its documents, else
    /// their page in the window says Connect Exponential. #AOS-1: a module
    /// with a page of the daemon's (Agents' Coding CLIs, Computer Use) opens
    /// either way; signed out its other pages say Connect Exponential.
    pub fn set_holder(&mut self, signed_in: bool) {
        self.signed_in = signed_in;
        let holders: Vec<&uicore_model::settings::SettingsModule> = settings_modules().iter().filter(|m| m.kind == SettingsKind::Holder).collect();
        self.installed.retain(|id| !holders.iter().any(|m| &m.id == id));
        self.installed.extend(holders.iter().filter(|m| if m.when_installed { self.local_ai } else { signed_in || has_daemon_page(m) }).map(|m| m.id.clone()));
    }

    /// #AOS-4: whether Local AI is there now (looked up at each feed). Gone
    /// while its page is open (its last model was removed): the grid again.
    pub fn set_local_ai(&mut self, offered: bool) {
        if self.local_ai != offered {
            self.local_ai = offered;
            self.set_holder(self.signed_in);
            if !offered && self.state.module == "local-ai" {
                self.reset();
            }
            if !offered {
                // Opened from Models: back to Models.
                self.doc_stack.retain(|key| key != "settings:local-ai");
            }
        }
    }

    /// #EDE-301: the picked category's row in the grid's List (its five
    /// categories in order, a hidden one still counted), `None` for All.
    pub fn grid_index(&self) -> Option<usize> {
        GRID_CATEGORIES.iter().position(|c| *c == self.state.category)
    }

    /// The window starts again on the grid (it was closed).
    pub fn reset(&mut self) {
        self.state = SettingsState::default();
        self.doc_stack.clear();
    }

    /// `/settings`: the place, the window's title, the grid's categories by
    /// id (each `{title, modules}`; a category the search left out has none).
    pub fn feed(&self) -> Value {
        let nav = settings_navigate(&self.state, &SettingsEvent::Other, &self.installed);
        let open = settings_modules().iter().find(|m| m.id == self.state.module);
        let kind = open.map(|m| match m.kind {
            SettingsKind::Module => "module",
            SettingsKind::Later => "later",
            SettingsKind::Launch => "missing",
            SettingsKind::Holder if self.doc_key().is_some() => "holder",
            SettingsKind::Holder => "signedOut",
        });
        let mut grid = serde_json::Map::new();
        for c in GRID_CATEGORIES {
            grid.insert(c.into(), json!({"modules": []}));
        }
        // #EDE-301: the jump list (All, then each category with its hits;
        // the pick is marked, the grid scrolls to it: `grid_index`).
        let picked = &self.state.category;
        let mut jump = vec![json!({"key": "all", "id": "", "title": "All", "count": "0", "selected": picked.is_empty()})];
        let mut total = 0;
        for category in settings_grid(&self.state.query, &self.installed) {
            total += category.modules.len();
            jump.push(json!({"key": category.id, "id": category.id, "title": category.title, "count": category.modules.len().to_string(), "selected": *picked == category.id}));
            grid.insert(category.id.clone(), json!({"title": category.title, "modules": category.modules}));
        }
        jump[0]["count"] = json!(total.to_string());
        let command = open.and_then(|m| m.command.clone()).unwrap_or_default();
        json!({
            "module": self.state.module,
            "query": self.state.query,
            "tab": self.state.tab,
            "category": self.state.category,
            "jump": jump,
            "title": nav.title,
            "inModule": !self.state.module.is_empty(),
            "doc": self.doc_key().unwrap_or_default(),
            "inDoc": !self.doc_stack.is_empty(),
            "kind": kind.unwrap_or(""),
            "command": command,
            "empty": !self.state.query.trim().is_empty() && grid.values().all(|c| c["modules"].as_array().is_some_and(Vec::is_empty)),
            "grid": grid,
        })
    }
}

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

/// `ede_settings_nav {action: open|back|query|submit|link|tab|category, module?, query?, target?, tab?, category?}`.
pub fn event_of(args: &Value) -> Option<SettingsEvent> {
    let text = |k: &str| args.get(k).and_then(Value::as_str).map(String::from);
    Some(match args.get("action").and_then(Value::as_str)? {
        "open" => SettingsEvent::Open { id: text("module")? },
        "back" => SettingsEvent::Back,
        "query" => SettingsEvent::Query { text: text("query").unwrap_or_default() },
        "submit" => SettingsEvent::Submit,
        "link" => SettingsEvent::Link { target: text("target").unwrap_or_default() },
        "tab" => SettingsEvent::Tab { value: text("tab")? },
        "category" => SettingsEvent::Category { id: text("category").unwrap_or_default() },
        _ => return None,
    })
}

/// Alt+Left in the window: back, as cinnamon-settings' back button.
pub fn is_back_key(key: &str, alt: bool, others: bool) -> bool {
    key == "left" && alt && !others
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_lists_every_category_and_the_place() {
        let mut nav = Nav { installed: vec!["printers".into()], ..Nav::default() };
        let feed = nav.feed();
        assert_eq!(feed["title"], "System Settings");
        assert_eq!(feed["inModule"], false);
        assert!(feed["grid"]["hardware"]["modules"].as_array().unwrap().iter().any(|m| m["id"] == "sound"));
        nav.step(&SettingsEvent::Query { text: "zzz".into() });
        let feed = nav.feed();
        assert_eq!(feed["grid"]["hardware"]["modules"], json!([]), "a category the search leaves out has none");
        assert_eq!(feed["empty"], true);
        nav.step(&SettingsEvent::Link { target: "~/settings/extensions".into() });
        assert_eq!((nav.feed()["kind"].as_str(), nav.feed()["title"].as_str()), (Some("later"), Some("Extensions")));
        nav.step(&SettingsEvent::Open { id: "firewall".into() });
        assert_eq!(nav.feed()["kind"], "missing", "a launch module without its tool");
        assert_eq!(nav.feed()["command"], "gufw");
        nav.set_holder(false);
        nav.step(&SettingsEvent::Open { id: "voice".into() });
        assert_eq!(nav.feed()["kind"], "signedOut", "signed out: Connect Exponential in the window");
        nav.set_holder(true);
        nav.step(&SettingsEvent::Link { target: "~/settings/computer-use".into() });
        assert_eq!((nav.feed()["kind"].as_str(), nav.doc_key().as_deref()), (Some("holder"), Some("settings:computer-use")), "#EDE-359: Computer Use is drawn in the window too");
        // #AOS-1: the daemon serves it, signed in or not.
        nav.set_holder(false);
        assert!(nav.installed.iter().any(|id| id == "computer-use"));
        assert_eq!((nav.feed()["kind"].as_str(), nav.doc_key().as_deref()), (Some("holder"), Some("settings:computer-use")));
        nav.step(&SettingsEvent::Open { id: "voice".into() });
        assert_eq!(nav.feed()["kind"], "signedOut", "voice stays the signed-in holder's");
    }

    /// #AOS-1: with no word from the holder yet, the daemon's pages open
    /// (a holder that starts late or keeps dying never hides them).
    #[test]
    fn the_daemons_pages_open_before_the_holder_answers() {
        let mut nav = Nav::probe(false);
        nav.step(&SettingsEvent::Open { id: "agents".into() });
        nav.step(&SettingsEvent::Tab { value: "coding-clis".into() });
        assert_eq!((nav.feed()["kind"].as_str(), nav.doc_key().as_deref()), (Some("holder"), Some("settings:clis")));
        nav.step(&SettingsEvent::Open { id: "arc".into() });
        assert_eq!((nav.feed()["kind"].as_str(), nav.doc_key().as_deref()), (Some("holder"), Some("settings:arc")));
        nav.step(&SettingsEvent::Link { target: "~/settings/computer-use".into() });
        assert_eq!(nav.doc_key().as_deref(), Some("settings:computer-use"));
    }

    /// #AOS-4: Local AI is there while this computer has a model to show.
    #[test]
    fn local_ai_comes_and_goes_with_its_models() {
        let mut nav = Nav::probe(false);
        let link = SettingsEvent::Link { target: "~/settings/local-ai".into() };
        for (offered, key) in [(false, None), (true, Some("settings:local-ai")), (false, None)] {
            nav.set_local_ai(offered);
            nav.set_holder(true);
            nav.set_holder(false);
            nav.step(&link);
            assert_eq!(nav.doc_key().as_deref(), key);
            nav.step(&SettingsEvent::Back);
            assert_eq!(nav.feed().to_string().contains("local-ai"), offered);
        }
        // Its last model removed while the page is open.
        nav.set_local_ai(true);
        nav.set_holder(true);
        nav.step(&link);
        assert_eq!(nav.doc_key().as_deref(), Some("settings:local-ai"));
        nav.set_local_ai(false);
        assert_eq!((nav.state.module.as_str(), nav.feed()["kind"].as_str()), ("", Nav::probe(false).feed()["kind"].as_str()));
        // Opened from Models: Models again.
        nav.set_local_ai(true);
        nav.step(&SettingsEvent::Link { target: "~/settings/models".into() });
        nav.go("settings:local-ai");
        assert_eq!(nav.doc_key().as_deref(), Some("settings:local-ai"));
        nav.set_local_ai(false);
        assert_eq!(nav.doc_key().as_deref(), Some("settings:models"));
        // Any other page stays open.
        nav.set_local_ai(true);
        nav.step(&SettingsEvent::Link { target: "~/settings/computer-use".into() });
        nav.set_local_ai(false);
        assert_eq!(nav.doc_key().as_deref(), Some("settings:computer-use"));
    }

    /// #EDE-301: the jump list (All + each category with its hits) and the
    /// grid's row the window scrolls to.
    #[test]
    fn the_jump_list_counts_and_picks() {
        let mut nav = Nav::default();
        let feed = nav.feed();
        let jump = feed["jump"].as_array().unwrap();
        assert_eq!((jump[0]["key"].as_str(), jump[0]["selected"].as_bool()), (Some("all"), Some(true)));
        assert_eq!(jump.len(), 6, "All, then the five categories");
        nav.step(&SettingsEvent::Category { id: "hardware".into() });
        let feed = nav.feed();
        assert!(feed["grid"]["appearance"]["modules"].as_array().is_some_and(|m| !m.is_empty()), "the grid keeps every category");
        assert_eq!(feed["jump"][3]["selected"], true);
        assert_eq!(nav.grid_index(), Some(2));
        nav.step(&SettingsEvent::Query { text: "wallpaper".into() });
        let feed = nav.feed();
        assert_eq!(feed["category"], "", "a query searches every category");
        assert_eq!(nav.grid_index(), None);
        assert_eq!(feed["jump"][0]["count"], "1");
        assert_eq!(feed["grid"]["appearance"]["modules"][0]["match"], "wallpaper");
    }

    /// #EDE-359: Agents is the holder's settings page drawn in the window:
    /// its tabs' pages, a page a row opens inside it, back up again.
    #[test]
    fn a_holder_module_follows_its_page() {
        let mut nav = Nav::default();
        nav.step(&SettingsEvent::Open { id: "agents".into() });
        assert_eq!((nav.feed()["kind"].as_str(), nav.doc_key()), (Some("signedOut"), None), "signed out: Connect Exponential");
        nav.set_holder(true);
        assert_eq!((nav.feed()["kind"].as_str(), nav.feed()["doc"].as_str()), (Some("holder"), Some("settings:agents")));
        nav.go("settings:agent:a1");
        assert_eq!((nav.doc_key().as_deref(), nav.feed()["inDoc"].as_bool()), (Some("settings:agent:a1"), Some(true)));
        nav.step(&SettingsEvent::Back);
        assert_eq!((nav.doc_key().as_deref(), nav.state.module.as_str()), (Some("settings:agents"), "agents"), "back returns to the index first");
        nav.step(&SettingsEvent::Tab { value: "coding-clis".into() });
        assert_eq!(nav.doc_key().as_deref(), Some("settings:clis"));
        nav.go("settings:agent:a1");
        nav.step(&SettingsEvent::Tab { value: "agents".into() });
        assert_eq!(nav.doc_key().as_deref(), Some("settings:agents"), "a tab drops the pages opened inside");
        nav.step(&SettingsEvent::Back);
        assert_eq!((nav.doc_key(), nav.state.module.as_str()), (None, ""), "then the grid");
        nav.step(&SettingsEvent::Link { target: "~/settings/online-accounts".into() });
        assert_eq!(nav.doc_key().as_deref(), Some("settings:account"), "#EDE-328: Account is drawn in the window");
        nav.go("settings:change-email");
        nav.go("settings:back");
        assert_eq!(nav.doc_key().as_deref(), Some("settings:account"), "a page done returns to its opener");
        nav.step(&SettingsEvent::Link { target: "~/settings/this-device".into() });
        assert_eq!(nav.doc_key().as_deref(), Some("settings:this-device"), "#EDE-359: This Device is drawn in the window");
        nav.step(&SettingsEvent::Tab { value: "ci-runner".into() });
        assert_eq!(nav.doc_key().as_deref(), Some("settings:ci-runner"));
        let place = nav.place();
        nav.step(&SettingsEvent::Link { target: "~/settings/agents".into() });
        assert_ne!(nav.place(), place, "another module is another place: it opens at its top");
        let place = nav.place();
        nav.go("settings:agent:a1");
        assert_ne!(nav.place(), place, "so is a page opened inside it");
        nav.set_holder(false);
        assert_eq!(nav.doc_key(), None, "signing out drops the page");
    }

    #[test]
    fn the_host_function_reads_its_actions() {
        assert_eq!(event_of(&json!({"action": "open", "module": "sound"})), Some(SettingsEvent::Open { id: "sound".into() }));
        assert_eq!(event_of(&json!({"action": "query", "query": "blu"})), Some(SettingsEvent::Query { text: "blu".into() }));
        assert_eq!(event_of(&json!({"action": "open"})), None);
        assert_eq!(event_of(&json!({"action": "tab", "tab": "input"})), Some(SettingsEvent::Tab { value: "input".into() }));
        assert_eq!(event_of(&json!({"action": "category", "category": "hardware"})), Some(SettingsEvent::Category { id: "hardware".into() }));
        assert_eq!(event_of(&json!({"action": "category"})), Some(SettingsEvent::Category { id: String::new() }));
        assert_eq!(event_of(&json!({"action": "nope"})), None);
        assert!(is_back_key("left", true, false));
        assert!(!is_back_key("left", false, false));
        assert!(!is_back_key("left", true, true));
    }
}
