//! #EDE-92, #AOS-50: the start menu's keyboard (`apps/ede/ui/start-menu.express`),
//! Cinnamon's. The menu is `/shell/startMenu/nav` (uicore shell.json
//! `startMenuNav`): the categories, the rows of the selected one (or the
//! ranked results while the search has text) and the places at the right.
//!
//! - **No text:** one column has the keyboard: the categories (where the
//!   menu opens), the contents or the places. Up and Down in the categories
//!   switch the category at once (as hovering does); elsewhere they move the
//!   selected row, skip rows that open nothing (a folder) and stop at the
//!   ends. Left and Right go over the contents' cells, then to the next
//!   column. Enter on a category goes into its contents; Enter on a row
//!   opens it.
//! - **Text:** one result row is selected, the first by default and again
//!   after every change of the text; Up and Down move it and stop at the
//!   ends; Enter opens it. Left and Right stay the box's (its caret).
//!
//! Every other key (the text, Tab, Escape) is the focused component's.

use serde_json::{json, Value};

/// The column the keyboard is in while the box is empty.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Column {
    #[default]
    Categories,
    Contents,
    Places,
}

/// The keyboard's place in the menu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// The text the place belongs to (a changed text = the first result).
    query: String,
    column: Column,
    /// The selected one of the contents' rows that open something.
    index: usize,
    /// The selected place.
    place: usize,
}

/// A key the menu takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
}

/// What a key did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    /// Switch to this category (the shell dispatches it).
    Category(String),
    /// The keyboard's place moved: redraw, reveal this line of the contents.
    Line(Option<usize>),
}

/// What Enter opens.
#[derive(Debug, Clone, PartialEq)]
pub enum Activation {
    /// A row's `target` (`{page}`, `{app}`, `{settings}`, `{file}`, `{issue, …}`, `{local, board}`).
    Target(Value),
    /// The selected category: the keyboard goes into its contents.
    Contents,
}

fn list<'a>(nav: &'a Value, key: &str) -> &'a [Value] {
    nav[key].as_array().map_or(&[], Vec::as_slice)
}

fn selectable(nav: &Value) -> Vec<usize> {
    list(nav, "rows").iter().enumerate().filter(|(_, r)| r["target"].is_object()).map(|(i, _)| i).collect()
}

/// The contents' rows as they are drawn: `columns` to a line, a heading
/// begins a new one.
fn lines(nav: &Value) -> Vec<Vec<usize>> {
    let columns = nav["columns"].as_u64().unwrap_or(1).max(1) as usize;
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for (i, row) in list(nav, "rows").iter().enumerate() {
        match lines.last_mut() {
            Some(line) if line.len() < columns && !row["heading"].is_string() => line.push(i),
            _ => lines.push(vec![i]),
        }
    }
    lines
}

/// The line and the cell of a row.
fn cell(lines: &[Vec<usize>], row: usize) -> (usize, usize) {
    lines.iter().enumerate().find_map(|(l, line)| line.iter().position(|r| *r == row).map(|c| (l, c))).unwrap_or_default()
}

impl Selection {
    /// The selected row of `nav` (an index into its rows) for the text
    /// `query`: with text the first that opens something by default;
    /// without, only in the contents column.
    pub fn row(&self, nav: &Value, query: &str) -> Option<usize> {
        let picks = selectable(nav);
        let searching = !query.trim().is_empty();
        if picks.is_empty() || (!searching && self.column != Column::Contents) {
            return None;
        }
        let index = if searching && self.query != query { 0 } else { self.index.min(picks.len() - 1) };
        Some(picks[index])
    }

    /// The selected place, while that column has the keyboard.
    fn place(&self, nav: &Value, query: &str) -> Option<usize> {
        let last = list(nav, "places").len().checked_sub(1)?;
        (query.trim().is_empty() && self.column == Column::Places).then(|| self.place.min(last))
    }

    #[cfg(test)]
    pub fn column(&self) -> Column {
        self.column
    }

    fn line(&self, nav: &Value, query: &str) -> Moved {
        Moved::Line(self.row(nav, query).map(|row| cell(&lines(nav), row).0))
    }

    /// A key pressed with `query` in the box over `nav`; `None` = not the
    /// menu's key (it goes on to the focused component).
    pub fn key(&mut self, nav: &Value, query: &str, key: Key) -> Option<Moved> {
        let picks = selectable(nav);
        let last = picks.len().saturating_sub(1);
        if !query.trim().is_empty() {
            let step = match key {
                Key::Up => -1,
                Key::Down => 1,
                Key::Left | Key::Right => return None,
            };
            if picks.is_empty() {
                return None;
            }
            let at = if self.query == query { self.index.min(last) } else { 0 };
            *self = Selection { query: query.to_string(), column: Column::Contents, index: at.saturating_add_signed(step).min(last), place: 0 };
            return Some(self.line(nav, query));
        }
        self.query.clear();
        let places = list(nav, "places").len();
        match (self.column, key) {
            (Column::Categories, Key::Up | Key::Down) => {
                let ids: Vec<&str> = list(nav, "categories").iter().filter_map(|c| c["id"].as_str()).collect();
                let at = ids.iter().position(|id| Some(*id) == nav["category"].as_str())?;
                let next = at.saturating_add_signed(if key == Key::Up { -1 } else { 1 }).min(ids.len() - 1);
                if next != at {
                    return Some(Moved::Category(ids[next].to_string()));
                }
            }
            (Column::Categories, Key::Right) if !picks.is_empty() => (self.column, self.index) = (Column::Contents, 0),
            (Column::Categories, Key::Right) if places > 0 => (self.column, self.place) = (Column::Places, 0),
            (Column::Contents, _) if !picks.is_empty() => {
                let lines = lines(nav);
                let (line, column) = cell(&lines, picks[self.index.min(last)]);
                // The row of a line nearest the column the keyboard is in.
                let nearest = |line: &Vec<usize>| line.iter().enumerate().filter(|(_, r)| picks.contains(r)).min_by_key(|(c, _)| c.abs_diff(column)).map(|(_, r)| *r);
                let to = match key {
                    Key::Up => lines[..line].iter().rev().find_map(nearest),
                    Key::Down => lines[line + 1..].iter().find_map(nearest),
                    Key::Left => lines[line][..column].iter().rev().copied().find(|r| picks.contains(r)),
                    Key::Right => lines[line][column + 1..].iter().copied().find(|r| picks.contains(r)),
                };
                match (to, key) {
                    (Some(row), _) => self.index = picks.iter().position(|r| *r == row).unwrap_or(0),
                    (None, Key::Left) => self.column = Column::Categories,
                    (None, Key::Right) if places > 0 => (self.column, self.place) = (Column::Places, 0),
                    _ => {}
                }
            }
            (Column::Contents, _) => self.column = Column::Categories,
            (Column::Places, Key::Up | Key::Down) => self.place = self.place.saturating_add_signed(if key == Key::Up { -1 } else { 1 }).min(places.saturating_sub(1)),
            (Column::Places, Key::Left) => self.column = if picks.is_empty() { Column::Categories } else { Column::Contents },
            _ => {}
        }
        Some(self.line(nav, query))
    }

    /// Enter in the box.
    pub fn activation(&self, nav: &Value, query: &str) -> Option<Activation> {
        if let Some(row) = self.row(nav, query) {
            return Some(Activation::Target(list(nav, "rows")[row]["target"].clone()));
        }
        if let Some(place) = self.place(nav, query) {
            return Some(Activation::Target(list(nav, "places")[place]["target"].clone()));
        }
        query.trim().is_empty().then_some(Activation::Contents)
    }

    /// Enter on a category: the keyboard goes into its contents (their
    /// first row).
    pub fn enter_contents(&mut self, nav: &Value) -> bool {
        if selectable(nav).is_empty() {
            return false;
        }
        *self = Selection { column: Column::Contents, ..Default::default() };
        true
    }

    /// After the reducer ran `event` on a menu whose text was `before`: the
    /// menu opened, closed or its text really changed = back to the start
    /// (the first result, the categories column); a new category keeps the
    /// column, on its first row. Enter's flush of the same text changes
    /// nothing.
    pub fn follow(&mut self, event: &uicore_model::ShellEvent, before: &str, open: bool) {
        use uicore_model::ShellEvent::*;
        let changed = matches!(event, StartMenuQuery { query } if query != before);
        if !open || changed || matches!(event, StartMenuOpen | StartMenuClose | StartMenuToggle) {
            *self = Selection::default();
        } else if matches!(event, StartMenuCategory { .. }) {
            self.index = 0;
        }
    }
}

/// What the document draws of `nav`: `lines` of the rows, each with its
/// `cells` (an odd last one gets an empty neighbour, so that it keeps half
/// the width), and which row or place is selected. The rows keep only what
/// the keyboard and a press need.
pub fn draw(nav: &mut Value, selection: &Selection, query: &str) {
    let (row, place) = (selection.row(nav, query), selection.place(nav, query));
    let (lines, columns) = (lines(nav), nav["columns"].as_u64().unwrap_or(1) as usize);
    for (i, p) in nav["places"].as_array_mut().into_iter().flatten().enumerate() {
        p["selected"] = json!(place == Some(i));
    }
    let mut rows: Vec<Value> = nav["rows"].as_array_mut().map(std::mem::take).unwrap_or_default();
    let slim: Vec<Value> = rows.iter().map(|r| json!({"id": r["id"], "heading": r["heading"], "target": r["target"]})).collect();
    for (i, r) in rows.iter_mut().enumerate() {
        r["selected"] = json!(row == Some(i));
        r["enter"] = json!(row == Some(i) && !query.trim().is_empty());
        r["plain"] = json!(!r["app"].is_string());
        // The muted words at a row's end: an issue's number, a file's folder.
        let detail = [&r["identifier"], &r["subtitle"]].into_iter().find(|d| d.is_string()).cloned().unwrap_or(Value::Null);
        r["detail"] = detail;
    }
    let mut after_favourites = false;
    let drawn: Vec<Value> = lines
        .iter()
        .map(|line| {
            let first = &rows[line[0]];
            let (id, heading) = (first["id"].as_str().unwrap_or_default(), first["heading"].clone());
            let favourite = id.starts_with("favourite:");
            let separator = after_favourites && !favourite;
            after_favourites = favourite;
            let mut cells: Vec<Value> = line.iter().map(|i| rows[*i].clone()).collect();
            while cells.len() < columns {
                cells.push(json!({"id": format!("{id}:empty"), "plain": false}));
            }
            json!({"id": format!("line:{id}"), "heading": heading, "separator": separator, "cells": cells})
        })
        .collect();
    nav["empty"] = json!(drawn.is_empty());
    nav["lines"] = Value::Array(drawn);
    nav["rows"] = Value::Array(slim);
}

/// The row or the place with this id (a press on it).
pub fn row_target(nav: &Value, id: &str) -> Option<Value> {
    list(nav, "rows").iter().chain(list(nav, "places")).find(|r| r["id"] == id).map(|r| r["target"].clone()).filter(Value::is_object)
}

/// The menu's key among a keystroke: arrows without a modifier.
pub fn key_of(key: &str, modified: bool) -> Option<Key> {
    match key {
        _ if modified => None,
        "down" => Some(Key::Down),
        "up" => Some(Key::Up),
        "left" => Some(Key::Left),
        "right" => Some(Key::Right),
        _ => None,
    }
}

/// #EDE-258, #EDE-273: the Settings modules the search finds: System
/// Settings' catalogue (uicore system-settings.json), every module by its
/// name and keywords; a row opens `~/settings/<id>`.
pub fn settings_modules() -> &'static [uicore_model::StartMenuSetting] {
    static MODULES: std::sync::OnceLock<Vec<uicore_model::StartMenuSetting>> = std::sync::OnceLock::new();
    MODULES.get_or_init(|| {
        uicore_model::settings::settings_modules()
            .iter()
            .map(|m| uicore_model::StartMenuSetting { id: m.id.clone(), title: m.name.clone(), icon: m.icon.clone(), keywords: m.keywords.replace(',', "") })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, heading: Option<&str>, target: bool) -> Value {
        json!({"id": id, "title": id, "heading": heading, "target": if target { json!({"page": id}) } else { Value::Null }})
    }

    /// All apps: three favourites, then two groups of two and one.
    fn all() -> Value {
        json!({"category": "all", "columns": 2, "categories": [{"id": "all"}, {"id": "games"}, {"id": "internet"}],
            "places": [row("place:home", None, true), row("place:music", None, true)],
            "rows": [row("favourite:a", Some("Favourites"), true), row("favourite:b", None, true), row("favourite:c", None, true),
                row("app:a", Some("Accessories"), true), row("app:b", None, true), row("app:c", Some("Games"), true)]})
    }

    /// Exponential: a page, then a team's folder (opens nothing) and board.
    fn tree() -> Value {
        json!({"category": "exponential", "columns": 1, "categories": [{"id": "all"}, {"id": "exponential"}], "places": [],
            "rows": [row("chats", Some("Exponential"), true), row("folder:f1", Some("Acme"), false), row("board:b1", None, true)]})
    }

    fn selected(nav: &Value, s: &Selection, q: &str) -> Option<String> {
        let mut nav = nav.clone();
        draw(&mut nav, s, q);
        let cells = nav["lines"].as_array().unwrap().iter().flat_map(|l| l["cells"].as_array().unwrap());
        cells.chain(nav["places"].as_array().unwrap()).find(|r| r["selected"] == true).map(|r| r["id"].as_str().unwrap().to_string())
    }

    #[test]
    fn the_menu_opens_in_the_categories_and_arrows_switch_them() {
        let nav = all();
        let mut s = Selection::default();
        assert_eq!(selected(&nav, &s, ""), None, "no row while the categories have the keyboard");
        assert_eq!(s.key(&nav, "", Key::Up), Some(Moved::Line(None)), "the first stays");
        assert_eq!(s.key(&nav, "", Key::Down), Some(Moved::Category("games".into())));
        assert_eq!(s.activation(&nav, ""), Some(Activation::Contents), "Enter on the category");
        assert!(s.enter_contents(&nav));
        assert_eq!(selected(&nav, &s, "").as_deref(), Some("favourite:a"));
        assert!(!Selection::default().enter_contents(&json!({"rows": []})));
    }

    #[test]
    fn the_arrows_go_over_the_cells_and_the_columns() {
        let nav = all();
        let mut s = Selection::default();
        let mut go = |key, line: Option<usize>, to: Option<&str>| {
            assert_eq!(s.key(&nav, "", key), Some(Moved::Line(line)), "{key:?}");
            assert_eq!(selected(&nav, &s, "").as_deref(), to, "{key:?}");
        };
        go(Key::Right, Some(0), Some("favourite:a"));
        go(Key::Right, Some(0), Some("favourite:b"));
        go(Key::Down, Some(1), Some("favourite:c")); // the line is shorter
        go(Key::Down, Some(2), Some("app:a"));
        go(Key::Right, Some(2), Some("app:b"));
        go(Key::Down, Some(3), Some("app:c"));
        go(Key::Down, Some(3), Some("app:c")); // the last stays
        go(Key::Right, None, Some("place:home"));
        go(Key::Down, None, Some("place:music"));
        go(Key::Down, None, Some("place:music"));
        go(Key::Left, Some(3), Some("app:c"));
        go(Key::Left, None, None);
        assert_eq!(s.column(), Column::Categories);
    }

    #[test]
    fn a_place_opens_and_a_folder_is_skipped() {
        let mut s = Selection::default();
        for _ in 0..3 {
            s.key(&all(), "", Key::Right);
        }
        assert_eq!(s.activation(&all(), ""), Some(Activation::Target(json!({"page": "place:home"}))));
        let nav = tree();
        let mut s = Selection::default();
        s.key(&nav, "", Key::Right);
        assert_eq!(s.key(&nav, "", Key::Down), Some(Moved::Line(Some(2))));
        assert_eq!(s.activation(&nav, ""), Some(Activation::Target(json!({"page": "board:b1"}))));
        s.key(&nav, "", Key::Right);
        assert_eq!(selected(&nav, &s, "").as_deref(), Some("board:b1"), "no places to go to");
    }

    #[test]
    fn typing_selects_the_first_result_and_enter_opens_it() {
        let nav = json!({"category": "all", "columns": 1, "categories": [{"id": "all"}], "places": [row("place:home", None, true)], "rows": [row("app:x", Some("Apps"), true), row("file:y", Some("Files"), true)]});
        let mut s = Selection::default();
        assert_eq!(selected(&nav, &s, "desk").as_deref(), Some("app:x"));
        assert_eq!(s.activation(&nav, "desk"), Some(Activation::Target(json!({"page": "app:x"}))));
        assert_eq!(s.key(&nav, "desk", Key::Down), Some(Moved::Line(Some(1))));
        assert_eq!(s.key(&nav, "desk", Key::Down), Some(Moved::Line(Some(1))), "the last stays");
        assert_eq!(s.key(&nav, "desk", Key::Left), None, "the caret's");
        assert_eq!(selected(&nav, &s, "deskt").as_deref(), Some("app:x"), "new text: the first again");
    }

    #[test]
    fn no_result_no_enter() {
        let nav = json!({"category": "all", "columns": 1, "categories": [], "places": [], "rows": []});
        assert_eq!(Selection::default().activation(&nav, "zzz"), None);
        assert_eq!(Selection::default().key(&nav, "zzz", Key::Down), None);
    }

    #[test]
    fn the_rows_are_drawn_in_lines_under_their_headings() {
        let mut nav = all();
        nav["rows"][3]["app"] = json!("a");
        nav["rows"][3]["subtitle"] = json!("Tools");
        draw(&mut nav, &Selection::default(), "");
        let lines = nav["lines"].as_array().unwrap();
        let of = |key: &str| lines.iter().map(|l| l[key].clone()).collect::<Vec<_>>();
        assert_eq!(of("heading"), [json!("Favourites"), Value::Null, json!("Accessories"), json!("Games")]);
        assert_eq!(of("separator"), [json!(false), json!(false), json!(true), json!(false)], "a hairline under the favourites");
        assert!(lines.iter().all(|l| l["cells"].as_array().unwrap().len() == 2), "an odd line is filled up");
        assert_eq!((&lines[2]["cells"][0]["plain"], &lines[2]["cells"][0]["detail"]), (&json!(false), &json!("Tools")));
        assert_eq!(nav["empty"], false);
    }

    #[test]
    fn a_press_finds_its_row() {
        let mut nav = tree();
        draw(&mut nav, &Selection::default(), "");
        assert_eq!(row_target(&nav, "board:b1"), Some(json!({"page": "board:b1"})));
        assert_eq!(row_target(&nav, "folder:f1"), None);
        assert_eq!(row_target(&all(), "place:music"), Some(json!({"page": "place:music"})));
    }

    #[test]
    fn every_settings_module_is_a_module_of_the_window() {
        let source = uicore_docs::doc("settings").expect("settings").source;
        for m in settings_modules() {
            let module = uicore_model::settings::settings_modules().iter().find(|x| x.id == m.id).unwrap();
            if module.opens.is_none() && module.kind == uicore_model::settings::SettingsKind::Module {
                assert!(source.contains(&format!("b=\"{}\"", m.id)), "{} is no module of settings.express", m.id);
            }
        }
    }

    #[test]
    fn only_bare_arrows_are_the_menus() {
        assert_eq!(key_of("left", false), Some(Key::Left));
        assert_eq!(key_of("down", true), None);
        assert_eq!(key_of("enter", false), None);
    }
}
