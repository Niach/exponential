//! The compositor's window list as shell events: the host asks
//! ede-protocol for the whole list on every `window.*` / `workspace.*`
//! event, and [`window_events`] turns the difference from the last list
//! into the [`ShellEvent`]s the reducer takes, so the model never drifts
//! from what the compositor shows.

use ede_protocol::{WindowInfo, WorkspaceInfo};
use uicore_model::{ShellEvent, ShellState};

/// The events that take `model` to the compositor's `next` list (protected
/// windows are not shell windows, nor an agent space's (#EDE-91): they
/// never appear), in an order the reducer accepts: closed, opened, then the
/// changed ones, then the focus. `prev` = the list before `next`: #EDE-277,
/// urgency is Muffin's signal, `window.urgent` goes out only when the
/// compositor's flag CHANGES (a group's focus ends the shell's flash while a
/// sibling window still carries the flag, as grouped-window-list does).
pub fn window_events(model: &ShellState, prev: &[WindowInfo], next: &[WindowInfo]) -> Vec<ShellEvent> {
    let next: Vec<&WindowInfo> = next.iter().filter(|w| !w.protected && w.is_persons()).collect();
    let mut out = Vec::new();
    for w in &model.windows {
        if !next.iter().any(|n| n.id.to_string() == w.id) {
            out.push(ShellEvent::WindowClosed { id: w.id.clone() });
        }
    }
    for n in &next {
        let id = n.id.to_string();
        let title = n.title.clone().unwrap_or_default();
        let app = n.app_id.clone().unwrap_or_default();
        match model.windows.iter().find(|w| w.id == id) {
            None => {
                out.push(ShellEvent::WindowOpened { id: id.clone(), app, title, workspace: n.workspace });
                if n.urgent {
                    out.push(ShellEvent::WindowUrgent { id: id.clone(), urgent: true });
                }
            }
            Some(w) => {
                if w.app != app {
                    out.push(ShellEvent::WindowApp { id: id.clone(), app });
                }
                if w.title != title {
                    out.push(ShellEvent::WindowTitled { id: id.clone(), title });
                }
                if w.workspace != n.workspace {
                    out.push(ShellEvent::WindowMoved { id: id.clone(), workspace: n.workspace as i64 });
                }
                if w.minimized != minimized(n) {
                    out.push(if minimized(n) { ShellEvent::WindowMinimized { id: id.clone() } } else { ShellEvent::WindowRestored { id: id.clone() } });
                }
                let was = prev.iter().find(|p| p.id == n.id).map_or(w.urgent, |p| p.urgent);
                if was != n.urgent {
                    out.push(ShellEvent::WindowUrgent { id: id.clone(), urgent: n.urgent });
                }
            }
        }
    }
    for n in &next {
        let id = n.id.to_string();
        if n.focused && !model.windows.iter().any(|w| w.id == id && w.focused) {
            out.push(ShellEvent::WindowFocused { id });
        }
    }
    out
}

fn minimized(w: &WindowInfo) -> bool {
    w.minimized
}

/// The workspace events that take `model` to the compositor's list.
pub fn workspace_events(model: &ShellState, workspaces: &[WorkspaceInfo]) -> Vec<ShellEvent> {
    let mut out = Vec::new();
    let count = workspaces.len().max(1);
    if model.workspaces.count != count {
        out.push(ShellEvent::WorkspaceCount { count: count as i64 });
    }
    if let Some(active) = workspaces.iter().find(|w| w.active).map(|w| w.index) {
        if model.workspaces.active != active {
            out.push(ShellEvent::WorkspaceSwitched { active: active as i64 });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ede_protocol::WindowId;
    use uicore_model::reduce;

    fn info(id: &str, app: &str, title: &str, focused: bool, workspace: usize) -> WindowInfo {
        WindowInfo { id: WindowId::new(id).unwrap(), title: Some(title.into()), app_id: Some(app.into()), x: 0, y: 0, width: 10, height: 10, focused, fullscreen: false, protected: false, x11: false, workspace, minimized: false, maximized: false, sticky: false, urgent: false, space: None }
    }

    fn apply(model: &ShellState, events: &[ShellEvent]) -> ShellState {
        events.iter().fold(model.clone(), |s, e| reduce(&s, e))
    }

    #[test]
    fn a_fresh_list_opens_every_window_and_focuses_the_focused_one() {
        let model = ShellState::default();
        let list = vec![info("w1", "firefox", "Firefox", false, 0), info("w2", "terminal", "Terminal", true, 0)];
        let events = window_events(&model, &[], &list);
        assert_eq!(events.len(), 3);
        let after = apply(&model, &events);
        assert_eq!(after.windows.len(), 2);
        assert_eq!(after.mru, vec!["w2", "w1"]);
        assert!(after.windows[1].focused);
    }

    #[test]
    fn the_difference_closes_retitles_moves_and_refocuses() {
        let model = apply(&ShellState::default(), &window_events(&ShellState::default(), &[], &[info("w1", "firefox", "A", true, 0), info("w2", "terminal", "T", false, 0)]));
        let model = reduce(&model, &ShellEvent::WorkspaceCount { count: 2 });
        let next = vec![info("w2", "terminal", "T2", true, 1)];
        let events = window_events(&model, &[], &next);
        assert!(matches!(events[0], ShellEvent::WindowClosed { ref id } if id == "w1"));
        assert!(events.iter().any(|e| matches!(e, ShellEvent::WindowTitled { title, .. } if title == "T2")));
        assert!(events.iter().any(|e| matches!(e, ShellEvent::WindowMoved { workspace: 1, .. })));
        assert!(matches!(events.last(), Some(ShellEvent::WindowFocused { id }) if id == "w2"));
        let after = apply(&model, &events);
        assert_eq!(after.windows.len(), 1);
        assert_eq!(after.windows[0].workspace, 1);
        // Nothing changed: no events.
        assert!(window_events(&after, &next, &next).is_empty());
    }

    /// What the window holds is known only after it opened: it changes its app and nothing else.
    #[test]
    fn a_window_joins_the_app_it_turns_out_to_be() {
        let first = vec![info("w1", "at.exponential", "Standup", true, 0)];
        let model = apply(&ShellState::default(), &window_events(&ShellState::default(), &[], &first));
        let next = vec![info("w1", "app-1", "Standup", true, 0)];
        let events = window_events(&model, &first, &next);
        assert_eq!(events, [ShellEvent::WindowApp { id: "w1".into(), app: "app-1".into() }]);
        assert!(apply(&model, &events).windows[0].focused);
    }

    /// #EDE-91: a window in an agent space is not the person's: the shell never shows it.
    #[test]
    fn a_window_in_a_space_is_left_out() {
        let mut agents = info("w2", "firefox", "Agent", true, 0);
        agents.space = Some(ede_protocol::SpaceId::new("sp1").unwrap());
        let model = ShellState::default();
        let after = apply(&model, &window_events(&model, &[], &[info("w1", "terminal", "T", false, 0), agents]));
        assert_eq!(after.windows.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["w1"]);
        assert!(after.mru.iter().all(|id| id != "w2"), "its focus is not the person's");
    }

    /// #EDE-255: the compositor's `urgent` reaches the model; the focus ends it.
    #[test]
    fn urgency_follows_the_compositor() {
        let first = vec![info("w1", "firefox", "A", true, 0), info("w2", "terminal", "T", false, 0)];
        let model = apply(&ShellState::default(), &window_events(&ShellState::default(), &[], &first));
        let mut calling = info("w2", "terminal", "T", false, 0);
        calling.urgent = true;
        let next = vec![info("w1", "firefox", "A", true, 0), calling];
        let after = apply(&model, &window_events(&model, &first, &next));
        assert!(after.windows[1].urgent);
        assert!(window_events(&after, &next, &next).is_empty());
        let answered = apply(&after, &window_events(&after, &next, &[info("w1", "firefox", "A", false, 0), info("w2", "terminal", "T", true, 0)]));
        assert!(!answered.windows[1].urgent);
    }

    /// #EDE-277: the holder's settings window comes forward while its main
    /// window still carries the compositor's flag: the group's focus ended
    /// the flash, and the next list (the flag unchanged) does not start it
    /// again; a new call (the flag set again after it was cleared) does.
    #[test]
    fn a_groups_focus_ends_its_flash_while_a_sibling_keeps_the_flag() {
        let mut main = info("w1", "exponential", "Home", false, 0);
        main.urgent = true;
        let first = vec![info("w0", "terminal", "T", true, 0), main.clone()];
        let model = apply(&ShellState::default(), &window_events(&ShellState::default(), &[], &first));
        assert!(model.windows[1].urgent);
        let next = vec![info("w0", "terminal", "T", false, 0), main.clone(), info("w2", "exponential", "Settings", true, 0)];
        let after = apply(&model, &window_events(&model, &first, &next));
        assert!(!after.windows[1].urgent, "the group's focus answered the call");
        assert!(!uicore_model::taskbar_buttons(&after).iter().any(|b| b.urgent));
        let again = vec![info("w0", "terminal", "T", true, 0), main.clone(), info("w2", "exponential", "Settings", false, 0)];
        let still = apply(&after, &window_events(&after, &next, &again));
        assert!(!still.windows[1].urgent, "an unchanged flag is no new call");
        let mut quiet = main.clone();
        quiet.urgent = false;
        let cleared = vec![info("w0", "terminal", "T", true, 0), quiet, info("w2", "exponential", "Settings", false, 0)];
        let model = apply(&still, &window_events(&still, &again, &cleared));
        let calls = apply(&model, &window_events(&model, &cleared, &again));
        assert!(calls.windows[1].urgent, "a new call flashes again");
    }

    #[test]
    fn workspaces_follow_the_compositor() {
        let model = ShellState::default();
        let list = vec![WorkspaceInfo { index: 0, active: false, windows: vec![] }, WorkspaceInfo { index: 1, active: true, windows: vec![] }];
        let events = workspace_events(&model, &list);
        let after = apply(&model, &events);
        assert_eq!((after.workspaces.count, after.workspaces.active), (2, 1));
        assert!(workspace_events(&after, &list).is_empty());
    }
}
