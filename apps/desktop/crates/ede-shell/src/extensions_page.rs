//! Settings › Extensions (#AOS-5): the packages of our app store
//! ([`app_host::store`]) and those in the apps folder. This keeps what the
//! page knows between two reads and feeds `/extensions`; the network is the
//! shell's (`extensions_open`, `extensions_press` in main.rs), off its loop.

use app_host::store::{self, Package};
use serde_json::{json, Value};

/// The module's id in uicore's `system-settings.json`.
pub const MODULE: &str = "extensions";

#[derive(Debug, Default)]
pub struct Page {
    /// The store as last read; `None` = not yet.
    store: Option<Result<Vec<Package>, String>>,
    /// The store is being read.
    reading: bool,
    /// What is being installed or updated.
    busy: Vec<String>,
    /// What this arcOS turned out too old for.
    too_new: Vec<String>,
    /// What the person is asked about before it goes.
    removing: Option<String>,
}

impl Page {
    /// The page opened, or Try again: `true` = read the store now.
    pub fn open(&mut self) -> bool {
        self.too_new.clear();
        self.removing = None;
        if matches!(self.store, Some(Err(_))) {
            self.store = None;
        }
        !std::mem::replace(&mut self.reading, true)
    }

    pub fn read(&mut self, store: Result<Vec<Package>, String>) {
        self.reading = false;
        self.store = Some(store);
    }

    /// `true` = install `id` now.
    pub fn install(&mut self, id: &str) -> bool {
        let start = self.offered().iter().any(|p| p.id == id) && !self.busy.iter().any(|b| b == id);
        if start {
            self.busy.push(id.to_string());
        }
        start
    }

    /// `id` is in, or why not: what the person is told in a toast (the
    /// app's name, the reason); a package that is too new says so in its row.
    pub fn installed(&mut self, id: &str, done: Result<(), String>) -> Option<(String, String)> {
        self.busy.retain(|b| b != id);
        let why = done.err()?;
        let name = self.offered().iter().find(|p| p.id == id).map_or(id, |p| &p.name).to_string();
        if why == store::too_new(&name) {
            self.too_new.push(id.to_string());
            return None;
        }
        Some((name, why))
    }

    pub fn ask_remove(&mut self, id: Option<&str>) {
        self.removing = id.map(String::from);
    }

    /// The person said yes.
    pub fn take_removing(&mut self) -> Option<String> {
        self.removing.take()
    }

    fn offered(&self) -> &[Package] {
        self.store.as_ref().and_then(|s| s.as_ref().ok()).map_or(&[], Vec::as_slice)
    }

    /// `/extensions`; `there` = the packages in the apps folder, `built_in`
    /// = the apps arcOS brings. Of one app only the newer runs
    /// (`engine::scan_installed`) and has a row, a built-in one only while
    /// the store has an update for it.
    pub fn feed(&self, there: &[Package], built_in: &[Package]) -> Value {
        let there: Vec<&Package> = there.iter().filter(|p| !built_in.iter().any(|b| b.id == p.id && b.is_newer(p))).collect();
        let update = |p: &Package| self.offered().iter().any(|o| o.id == p.id && o.is_newer(p));
        let ours: Vec<&Package> = built_in.iter().filter(|b| !there.iter().any(|p| p.id == b.id)).collect();
        let row = |p: &Package, update: bool, is_there: bool| {
            let (busy, too_new) = (self.busy.contains(&p.id), self.too_new.contains(&p.id));
            json!({
                "id": p.id,
                "name": p.name,
                "text": if too_new { store::too_new(&p.name) } else { p.description.clone() },
                "icon": p.icon.as_deref().filter(|name| crate::assets::icon_path(name).is_some()).unwrap_or("puzzle"),
                "busy": busy,
                "install": !is_there && !busy && !too_new,
                "update": update && !busy && !too_new,
                "remove": is_there && !busy,
            })
        };
        let mut installed: Vec<(&Package, Value)> = there.iter().map(|p| (*p, row(p, update(p), true))).collect();
        installed.extend(ours.iter().filter(|b| update(b)).map(|b| {
            let mut row = row(b, true, true);
            row["remove"] = json!(false);
            (*b, row)
        }));
        installed.sort_by(|(a, _), (b, _)| a.name.cmp(&b.name));
        let installed: Vec<Value> = installed.into_iter().map(|(_, row)| row).collect();
        let available: Vec<Value> = self.offered().iter().filter(|o| !there.iter().chain(&ours).any(|p| p.id == o.id)).map(|p| row(p, false, false)).collect();
        let empty = matches!(self.store, Some(Ok(_))) && installed.is_empty() && available.is_empty();
        let groups = [("Installed", installed), ("Available", available)];
        let error = self.store.as_ref().and_then(|s| s.as_ref().err());
        let removing = self.removing.as_ref().and_then(|id| there.iter().find(|p| &p.id == id));
        json!({
            "loading": self.store.is_none(),
            "error": error.map_or("", String::as_str),
            "empty": empty,
            "groups": groups.into_iter().filter(|(_, rows)| !rows.is_empty()).map(|(title, rows)| json!({"id": title, "title": title, "rows": rows})).collect::<Vec<_>>(),
            "remove": {"open": removing.is_some(), "title": removing.map_or(String::new(), |p| format!("Remove {}?", p.name))},
        })
    }
}

/// `EDE_SHELL_EXTENSIONS=list|busy|update|remove|tooNew|offline|empty` (the
/// goldens): the page with sample packages.
pub fn demo_feed(state: &str) -> Value {
    let sample = |id: &str, name: &str, text: &str, icon: &str| Package { id: id.into(), name: name.into(), description: text.into(), version: "1.0.0".into(), icon: Some(icon.into()) };
    let email = sample("email", "Email", "Read email on arcOS and your ARC.", "mail");
    let mut there = vec![sample("github", "GitHub", "See pull requests waiting for your review.", "git-pull-request"), sample("calendar", "Calendar", "Check when your next meeting starts.", "calendar-days")];
    let mut offered = vec![
        email.clone(),
        sample("linear", "Linear", "View issues assigned to you.", "list-checks"),
        sample("notion", "Notion", "Open pages you recently edited.", "file-text"),
        sample("weather", "Weather", "Check the forecast before you head out.", "cloud"),
    ];
    let mut page = Page::default();
    if ["update", "remove", "offline"].contains(&state) {
        there.insert(0, email);
    }
    match state {
        "update" => offered[0].version = "1.1.0".into(),
        "empty" => (there, offered) = (Vec::new(), Vec::new()),
        _ => {}
    }
    page.read(if state == "offline" { Err(store::UNREACHABLE.into()) } else { Ok(offered) });
    match state {
        "busy" => drop(page.install("email")),
        "remove" => page.ask_remove(Some("email")),
        "tooNew" => drop(page.installed("email", Err(store::too_new("Email")))),
        _ => {}
    }
    page.feed(&there, &[])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(id: &str, version: &str) -> Package {
        Package { id: id.into(), name: id.to_uppercase(), description: format!("About {id}."), version: version.into(), icon: None }
    }

    fn group(feed: &Value, title: &str) -> Vec<Value> {
        feed["groups"].as_array().unwrap().iter().find(|g| g["title"] == title).map_or(Vec::new(), |g| g["rows"].as_array().unwrap().clone())
    }

    /// What a row shows: its text and the controls that are there.
    fn rows(feed: &Value, title: &str) -> Vec<(String, Vec<&'static str>)> {
        let shown = |row: &Value| ["busy", "install", "update", "remove"].into_iter().filter(|key| row[*key] == true).collect();
        group(feed, title).iter().map(|row| (row["text"].as_str().unwrap().to_string(), shown(row))).collect()
    }

    #[test]
    fn a_package_goes_from_available_to_installed_and_back() {
        let mut page = Page::default();
        assert!(page.open() && !page.open(), "one read at a time");
        assert_eq!(page.feed(&[], &[])["loading"], true);
        page.read(Ok(vec![package("mail", "1.1.0"), package("notes", "1.0.0")]));

        let about = |id: &str| format!("About {id}.");
        assert_eq!(rows(&page.feed(&[], &[]), "Available"), [(about("mail"), vec!["install"]), (about("notes"), vec!["install"])]);
        assert!(page.install("mail") && !page.install("mail") && !page.install("other"));
        assert_eq!(rows(&page.feed(&[], &[]), "Available")[0].1, ["busy"]);
        assert_eq!(page.installed("mail", Ok(())), None);

        let old = [package("mail", "1.0.0")];
        assert_eq!(rows(&page.feed(&old, &[]), "Installed"), [(about("mail"), vec!["update", "remove"])]);
        assert_eq!(rows(&page.feed(&old, &[]), "Available").len(), 1);
        assert!(page.install("mail"));
        assert_eq!(rows(&page.feed(&old, &[]), "Installed")[0].1, ["busy"]);
        page.installed("mail", Ok(()));
        let new = [package("mail", "1.1.0")];
        assert_eq!(rows(&page.feed(&new, &[]), "Installed")[0].1, ["remove"]);

        page.ask_remove(Some("mail"));
        assert_eq!(page.feed(&new, &[])["remove"], json!({"open": true, "title": "Remove MAIL?"}));
        assert_eq!(page.take_removing().as_deref(), Some("mail"));
        assert_eq!(page.feed(&new, &[])["remove"]["open"], false);
    }

    #[test]
    fn a_package_that_is_too_new_says_so_in_its_row_and_any_other_failure_in_a_toast() {
        let mut page = Page::default();
        page.read(Ok(vec![package("mail", "1.1.0")]));
        page.install("mail");
        assert_eq!(page.installed("mail", Err("The store can't be read.".into())), Some(("MAIL".into(), "The store can't be read.".into())));
        assert_eq!(rows(&page.feed(&[], &[]), "Available")[0].1, ["install"]);
        page.install("mail");
        assert_eq!(page.installed("mail", Err(store::too_new("MAIL"))), None);
        assert_eq!(rows(&page.feed(&[], &[]), "Available"), [("MAIL needs a newer version of arcOS.".to_string(), vec![])]);
        assert_eq!(rows(&page.feed(&[package("mail", "1.0.0")], &[]), "Installed")[0].1, ["remove"]);
    }

    #[test]
    fn a_built_in_app_has_a_row_only_while_the_store_has_a_newer_one() {
        let mut page = Page::default();
        page.read(Ok(vec![package("notes", "1.2.0"), package("weather", "1.0.0")]));
        let built_in = |notes: &str| [package("notes", notes), package("weather", "1.0.0")];
        let shown = |there: &[Package], notes: &str| {
            let feed = page.feed(there, &built_in(notes));
            assert_eq!(rows(&feed, "Available"), [], "arcOS has both");
            rows(&feed, "Installed").into_iter().map(|(_, shown)| shown).collect::<Vec<_>>()
        };
        assert_eq!(shown(&[], "1.2.0"), Vec::<Vec<&str>>::new());
        assert_eq!(shown(&[], "1.1.0"), [["update"]], "nothing to remove yet");
        assert_eq!(shown(&[package("notes", "1.2.0")], "1.1.0"), [["remove"]]);
        // arcOS brought a newer one since: that one runs.
        assert_eq!(shown(&[package("notes", "1.2.0")], "1.3.0"), Vec::<Vec<&str>>::new());
        assert_eq!(shown(&[package("notes", "1.0.0")], "1.1.0"), [["update"]]);
    }

    #[test]
    fn what_is_installed_stays_when_the_store_cannot_be_reached() {
        let mut page = Page::default();
        page.open();
        page.read(Err(store::UNREACHABLE.into()));
        let feed = page.feed(&[package("mail", "1.0.0")], &[]);
        assert_eq!((feed["error"].as_str(), feed["empty"].as_bool()), (Some(store::UNREACHABLE), Some(false)));
        assert_eq!(rows(&feed, "Installed")[0].1, ["remove"]);
        assert!(page.open(), "Try again");
        assert_eq!(page.feed(&[], &[])["error"], "");
        page.read(Ok(Vec::new()));
        assert_eq!(page.feed(&[], &[])["empty"], true);
    }

    #[test]
    fn an_icon_this_arcos_does_not_have_is_a_puzzle_piece() {
        let with = |icon: Option<&str>| group(&Page::default().feed(&[Package { icon: icon.map(String::from), ..package("mail", "1.0.0") }], &[]), "Installed")[0]["icon"].clone();
        assert_eq!([with(Some("mail")), with(Some("no-such-icon")), with(None)], ["mail", "puzzle", "puzzle"]);
    }

    #[test]
    fn every_icon_of_the_sample_is_one_of_ours() {
        let feed = demo_feed("list");
        for row in [group(&feed, "Installed"), group(&feed, "Available")].concat() {
            assert_ne!(row["icon"], "puzzle", "{row}");
        }
    }
}
