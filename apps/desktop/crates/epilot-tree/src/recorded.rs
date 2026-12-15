//! A [`TreeBackend`] that serves a recorded [`Snapshot`] (JSON), for tests
//! on every platform: what an AT-SPI snapshot of a real app looked like,
//! played back without the app. Actions are logged and change the record
//! the way a toolkit would (a set text is the node's text; a press of a
//! check box checks it), so a test sees its effect in the next snapshot.

use std::sync::Mutex;

use crate::{ActOutcome, Action, AppInfo, Capability, Cell, EventStream, Guard, Located, Node, NodeRef, Role, Scope, Snapshot, State, Table, TreeBackend, TreeError, WindowNode};

pub struct RecordedBackend {
    tree: Mutex<Node>,
    acted: Mutex<Vec<(NodeRef, Action)>>,
    guard: Guard,
}

impl RecordedBackend {
    pub fn new(snapshot: Snapshot) -> Self {
        Self { tree: Mutex::new(snapshot.root), acted: Mutex::new(Vec::new()), guard: Guard::default() }
    }

    pub fn from_json(json: &str) -> Result<Self, TreeError> {
        Ok(Self::new(Snapshot::from_json(json)?))
    }

    /// Protected apps by name, as the compositor would name them.
    pub fn with_guard(mut self, guard: Guard) -> Self {
        self.guard = guard;
        self
    }

    /// What was done, in order.
    pub fn acted(&self) -> Vec<(NodeRef, Action)> {
        self.acted.lock().unwrap().clone()
    }

    fn tree(&self) -> std::sync::MutexGuard<'_, Node> {
        self.tree.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The application nodes: the root's children of role Application, or
    /// the root itself.
    fn app_nodes(root: &Node) -> Vec<&Node> {
        if root.role == Role::Application {
            return vec![root];
        }
        root.children.iter().filter(|n| n.role == Role::Application).collect()
    }

    fn protected(&self, app: &Node) -> bool {
        app.protected || self.guard.protects(None, &[app.name.as_str()])
    }

    /// The app `node` belongs to, refused when it is protected.
    fn check(&self, root: &Node, node: &NodeRef) -> Result<(), TreeError> {
        for app in Self::app_nodes(root) {
            if app.find(node).is_some() && self.protected(app) {
                return Err(TreeError::Protected { app: app.name.clone() });
            }
        }
        if root.find(node).is_none() {
            return Err(TreeError::Gone);
        }
        Ok(())
    }
}

/// `node` cut `depth` levels down; what is cut counts as unread.
fn pruned(node: &Node, depth: u32) -> Node {
    let mut out = node.clone();
    if node.protected {
        out.children.clear();
        return out;
    }
    if depth == 0 {
        if !out.children.is_empty() {
            out.unread_children = Some(out.child_count() as u32);
        }
        out.children.clear();
        return out;
    }
    out.children = node.children.iter().map(|child| pruned(child, depth - 1)).collect();
    out
}

fn text_of(node: &Node) -> String {
    if !node.name.is_empty() {
        return node.name.clone();
    }
    if node.role == Role::PasswordInput {
        return String::new();
    }
    node.text.clone().unwrap_or_default()
}

impl TreeBackend for RecordedBackend {
    fn apps(&self) -> Result<Vec<AppInfo>, TreeError> {
        let root = self.tree();
        Ok(Self::app_nodes(&root)
            .into_iter()
            .map(|app| {
                let protected = self.protected(app);
                let windows = if protected {
                    Vec::new()
                } else {
                    app.children.iter().filter(|w| w.role.is_window()).map(|w| WindowNode { node: w.node.clone(), role: w.role, name: w.name.clone(), states: w.states.clone() }).collect()
                };
                AppInfo { node: app.node.clone(), name: app.name.clone(), pid: app.attributes.get("pid").and_then(|p| p.parse().ok()), toolkit: app.attributes.get("toolkit").cloned(), protected, windows }
            })
            .collect())
    }

    fn snapshot(&self, scope: &Scope, max_depth: u32) -> Result<Snapshot, TreeError> {
        let root = self.tree();
        let node = match scope {
            Scope::Desktop => {
                let mut desktop = pruned(&root, max_depth);
                // A protected app is listed, nothing of it read.
                for app in desktop.children.iter_mut().filter(|a| a.role == Role::Application) {
                    if self.protected(app) {
                        app.protected = true;
                        app.children.clear();
                        app.unread_children = None;
                    }
                }
                return Ok(Snapshot::new(desktop, false));
            }
            Scope::App(node) | Scope::Node(node) => {
                self.check(&root, node)?;
                root.find(node).ok_or(TreeError::Gone)?
            }
        };
        Ok(Snapshot::new(pruned(node, max_depth), false))
    }

    fn act(&self, node: &NodeRef, action: &Action) -> Result<ActOutcome, TreeError> {
        let mut root = self.tree();
        self.check(&root, node)?;
        let target = root.find_mut(node).ok_or(TreeError::Gone)?;
        let unsupported = |target: &Node| TreeError::Unsupported { action: action.name().to_string(), role: target.role };
        let outcome = match action {
            Action::Press => {
                let name = target.actions.first().cloned().ok_or_else(|| unsupported(target))?;
                if matches!(target.role, Role::CheckBox | Role::Switch | Role::MenuItemCheckBox) {
                    if target.has(State::Checked) {
                        target.states.retain(|s| *s != State::Checked);
                    } else {
                        target.states.push(State::Checked);
                    }
                }
                ActOutcome { accepted: true, via: format!("Action.DoAction({name})") }
            }
            Action::SetText { text } => {
                if !target.supports.contains(&Capability::Text) && !target.has(State::Editable) {
                    return Err(unsupported(target));
                }
                target.text = Some(text.clone());
                ActOutcome { accepted: true, via: "EditableText.SetTextContents".into() }
            }
            Action::Select => {
                if !target.has(State::Selectable) {
                    return Err(unsupported(target));
                }
                if !target.has(State::Selected) {
                    target.states.push(State::Selected);
                }
                ActOutcome { accepted: true, via: "Selection.SelectChild".into() }
            }
            Action::Expand | Action::Collapse => {
                if !target.has(State::Expandable) {
                    return Err(unsupported(target));
                }
                let expand = *action == Action::Expand;
                if target.has(State::Expanded) == expand {
                    ActOutcome { accepted: true, via: format!("none: already {}", if expand { "expanded" } else { "collapsed" }) }
                } else {
                    target.states.retain(|s| !matches!(s, State::Expanded | State::Collapsed));
                    target.states.push(if expand { State::Expanded } else { State::Collapsed });
                    ActOutcome { accepted: true, via: "Action.DoAction(expand or contract)".into() }
                }
            }
            Action::Focus => {
                if !target.has(State::Focusable) {
                    return Err(unsupported(target));
                }
                ActOutcome { accepted: true, via: "Component.GrabFocus".into() }
            }
            Action::ScrollIntoView => ActOutcome { accepted: true, via: "Component.ScrollTo".into() },
        };
        if *action == Action::Focus {
            fn unfocus(node: &mut Node) {
                node.states.retain(|s| *s != State::Focused);
                node.children.iter_mut().for_each(unfocus);
            }
            unfocus(&mut root);
            root.find_mut(node).expect("found above").states.push(State::Focused);
        }
        self.acted.lock().unwrap().push((node.clone(), action.clone()));
        Ok(outcome)
    }

    fn table(&self, node: &NodeRef) -> Result<Table, TreeError> {
        let root = self.tree();
        self.check(&root, node)?;
        let table = root.find(node).ok_or(TreeError::Gone)?;
        if !matches!(table.role, Role::Table | Role::Grid | Role::TreeGrid | Role::ListBox | Role::Tree) {
            return Err(TreeError::Unsupported { action: "read a table".into(), role: table.role });
        }
        let all = table.walk();
        let columns = all.iter().filter(|n| n.role == Role::ColumnHeader).map(|n| n.name.clone()).collect();
        let rows: Vec<Vec<Cell>> = all
            .iter()
            .filter(|n| matches!(n.role, Role::Row | Role::TreeItem | Role::ListBoxOption))
            .map(|row| {
                let cells: Vec<&Node> = row.children.iter().filter(|c| c.role != Role::RowHeader).collect();
                if cells.is_empty() {
                    vec![Cell { text: text_of(row), node: row.node.clone() }]
                } else {
                    cells.into_iter().map(|c| Cell { text: text_of(c), node: c.node.clone() }).collect()
                }
            })
            .collect();
        Ok(Table { columns, row_count: rows.len(), rows, truncated: false })
    }

    fn focus(&self) -> Result<Option<NodeRef>, TreeError> {
        Ok(self.tree().walk().into_iter().find(|n| n.has(State::Focused)).map(|n| n.node.clone()))
    }

    fn events(&self, app: &NodeRef) -> Result<EventStream, TreeError> {
        let root = self.tree();
        self.check(&root, app)?;
        let (_sender, receiver) = std::sync::mpsc::channel();
        Ok(EventStream::new(receiver, Default::default()))
    }

    fn locate(&self, node: &NodeRef) -> Result<Located, TreeError> {
        let root = self.tree();
        self.check(&root, node)?;
        let found = root.find(node).ok_or(TreeError::Gone)?;
        let parent = root.walk().into_iter().find_map(|p| p.children.iter().position(|c| c.node == *node).map(|at| (p.node.clone(), at as u32)));
        Ok(Located { role: found.role, name: found.name.clone(), parent: parent.as_ref().map(|(p, _)| p.clone()), index: parent.map(|(_, at)| at) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small recorded app: a window with an entry, a button and a table.
    pub(crate) fn sample() -> Snapshot {
        let r = |path: &str| NodeRef::new(":1.9", path);
        let node = |path: &str, role: Role, name: &str| Node { node: r(path), role, name: name.into(), ..Node::default() };
        let mut entry = node("/e", Role::TextInput, "Search");
        entry.states = vec![State::Editable, State::Focusable, State::Enabled];
        entry.supports = vec![Capability::Text, Capability::Component];
        entry.text = Some(String::new());
        let mut button = node("/b", Role::Button, "Go");
        button.actions = vec!["click".into()];
        let mut table = node("/t", Role::Table, "Entries");
        table.children = vec![node("/t/h0", Role::ColumnHeader, "Title"), node("/t/h1", Role::ColumnHeader, "User")];
        for (i, (title, user)) in [("Mail", "me"), ("Bank", "you")].into_iter().enumerate() {
            let mut row = node(&format!("/t/r{i}"), Role::Row, "");
            row.states = vec![State::Selectable];
            row.children = vec![node(&format!("/t/r{i}/0"), Role::Cell, title), node(&format!("/t/r{i}/1"), Role::Cell, user)];
            table.children.push(row);
        }
        let mut window = node("/w", Role::Window, "Vault");
        window.states = vec![State::Active];
        window.children = vec![entry, button, table];
        let mut app = node("/app", Role::Application, "vault");
        app.attributes.insert("pid".into(), "4242".into());
        app.children = vec![window];
        let mut locked = node("/root", Role::Application, "keepassxc");
        locked.node = NodeRef::new(":1.10", "/root");
        locked.children = vec![node("/kw", Role::Window, "Passwords.kdbx")];
        locked.children[0].node = NodeRef::new(":1.10", "/kw");
        let desktop = Node { node: NodeRef::new("desktop", "/"), role: Role::GenericContainer, name: "desktop".into(), children: vec![app, locked], ..Node::default() };
        Snapshot::new(desktop, false)
    }

    #[test]
    fn a_snapshot_round_trips_through_json_and_the_backend() {
        let recorded = sample();
        let json = recorded.to_json();
        let backend = RecordedBackend::from_json(&json).unwrap();
        let again = backend.snapshot(&Scope::Desktop, 10).unwrap();
        assert_eq!(again, recorded);
        assert_eq!(Snapshot::from_json(&again.to_json()).unwrap(), recorded);
        assert_eq!(again.nodes, 16);
    }

    #[test]
    fn a_depth_cuts_and_counts_what_it_left() {
        let backend = RecordedBackend::new(sample());
        let window = backend.snapshot(&Scope::Node(NodeRef::new(":1.9", "/w")), 1).unwrap();
        assert_eq!(window.root.children.len(), 3);
        assert_eq!(window.root.children[2].unread_children, Some(4), "the table's headers and rows");
        assert_eq!(backend.snapshot(&Scope::Node(NodeRef::new(":1.9", "/nope")), 1).unwrap_err(), TreeError::Gone);
    }

    #[test]
    fn actions_change_the_record_and_are_logged() {
        let backend = RecordedBackend::new(sample());
        let entry = NodeRef::new(":1.9", "/e");
        assert_eq!(backend.act(&entry, &Action::SetText { text: "bank".into() }).unwrap(), ActOutcome { accepted: true, via: "EditableText.SetTextContents".into() });
        assert_eq!(backend.snapshot(&Scope::Node(entry.clone()), 0).unwrap().root.text.as_deref(), Some("bank"));
        assert_eq!(backend.act(&NodeRef::new(":1.9", "/b"), &Action::Press).unwrap().via, "Action.DoAction(click)");
        assert!(matches!(backend.act(&NodeRef::new(":1.9", "/b"), &Action::SetText { text: "x".into() }), Err(TreeError::Unsupported { .. })));
        backend.act(&entry, &Action::Focus).unwrap();
        assert_eq!(backend.focus().unwrap(), Some(entry.clone()));
        assert_eq!(backend.acted().len(), 3);
    }

    #[test]
    fn a_table_reads_headers_and_rows() {
        let backend = RecordedBackend::new(sample());
        let table = backend.table(&NodeRef::new(":1.9", "/t")).unwrap();
        assert_eq!(table.columns, ["Title", "User"]);
        assert_eq!(table.rows.iter().map(|r| r.iter().map(|c| c.text.as_str()).collect::<Vec<_>>()).collect::<Vec<_>>(), [["Mail", "me"], ["Bank", "you"]]);
    }

    #[test]
    fn a_protected_app_is_listed_and_never_read_or_driven() {
        let guard = Guard { identities: vec!["KeePassXC".into()], ..Guard::default() };
        let backend = RecordedBackend::new(sample()).with_guard(guard);
        let apps = backend.apps().unwrap();
        assert_eq!(apps.iter().map(|a| (a.name.as_str(), a.protected, a.windows.len())).collect::<Vec<_>>(), [("vault", false, 1), ("keepassxc", true, 0)]);
        assert_eq!(apps[0].pid, Some(4242));
        let desktop = backend.snapshot(&Scope::Desktop, 10).unwrap();
        let locked = &desktop.root.children[1];
        assert!(locked.protected && locked.children.is_empty(), "{locked:?}");
        let window = NodeRef::new(":1.10", "/kw");
        assert_eq!(backend.snapshot(&Scope::Node(window.clone()), 3).unwrap_err(), TreeError::Protected { app: "keepassxc".into() });
        assert_eq!(backend.act(&window, &Action::Press).unwrap_err(), TreeError::Protected { app: "keepassxc".into() });
        assert!(backend.acted().is_empty());
    }
}
