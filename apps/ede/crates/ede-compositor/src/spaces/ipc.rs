//! #EDE-125: the `ede-protocol` ops of agent spaces. A space grant makes
//! its session's one space; the space is found again through the session,
//! never through a connection (ePilot connects per call).

use ede_protocol::{CaptureTarget, ErrorCode, Failure, OutputInfo, Request, SessionId, SpaceAccessibility, SpaceId, SpaceInfo, SpaceWindow, WindowId, WindowInfo};
use smithay::desktop::Window;

use super::{
    scope::{Caller, Reply},
    AgentSpace,
};
use crate::{
    desk::DeskId,
    ipc::{window_id, window_title},
    state::Ede,
};

/// Every space is a desk with a software renderer behind it. Where launches
/// run in systemd scopes the person's `[spaces] max` (or the memory) says
/// how many (#EDE-138, [`super::slice::max_spaces`]); elsewhere this many.
pub const MAX_SPACES: usize = 4;

fn info(space: &AgentSpace) -> SpaceInfo {
    let size = space.output.current_mode().map(|m| m.size).unwrap_or_default();
    SpaceInfo {
        id: space.id.clone(),
        session_id: space.owner.clone(),
        output: space.output.name(),
        width: size.w,
        height: size.h,
        wayland_display: space.socket().to_string_lossy().into_owned(),
        control: space.control,
        service: space.service.clone(),
        memory_current: None,
    }
}

impl Ede {
    /// `create_space` of a space connection: the session's space, made
    /// now unless it has one (then that one, whatever size is asked for).
    /// `bound` = the caller's grant's service binding (app-wrappers.md
    /// 17.1): a service's space needs one of that key, and a bound grant
    /// makes its service's space alone.
    pub(crate) fn space_create(&mut self, session: &SessionId, width: i32, height: i32, service: Option<ede_protocol::ServiceOwner>, bound: Option<&ede_protocol::ServiceGrant>) -> Result<SpaceInfo, Failure> {
        if !super::size_ok(width, height) {
            return Err(super::size_refused());
        }
        // #EDE-272: Stop parked this session's computer use.
        self.space_parked_refused(session)?;
        // App-wrappers.md 17: a service's space, beside the agents' count.
        match (service, bound) {
            (Some(service), Some(bound)) if bound.key == service.key => return self.service_create(session, width, height, bound),
            (Some(_), _) => return Err(Failure::new(ErrorCode::Forbidden, &format!("{}: a service's space is made by a grant bound to that service (mint_grant with `service`, the root principal's)", ede_protocol::WRAPPER_SPACE))),
            (None, Some(_)) => return Err(Failure::new(ErrorCode::Forbidden, &format!("{}: a grant bound to a service makes that service's space alone", ede_protocol::WRAPPER_SPACE))),
            (None, None) => {}
        }
        if let Some(space) = self.spaces.iter().find(|s| &s.owner == session) {
            if space.service.is_some() {
                return Err(Failure::new(ErrorCode::Forbidden, &format!("{}: this session's space is a service's", ede_protocol::WRAPPER_SPACE)));
            }
            return Ok(self.space_info_own(space));
        }
        // The count, and the stronger fence, room under 90 % of the slice's
        // `MemoryMax`: a full desktop gives way (#EXP-1514, D 10).
        self.space_make_room(self.space_max(), session)?;
        let desk = self.create_space(session.clone(), width, height)?;
        Ok(self.space_info_own(self.spaces.get(desk).expect("just made")))
    }

    /// A space as its own grant sees it: with what its slice holds now
    /// (app-wrappers.md 17.2, read on this request, never polled).
    pub(crate) fn space_info_own(&self, space: &AgentSpace) -> SpaceInfo {
        let memory_current = self.spaces.units.as_ref().and_then(|units| super::service::memory_current(&units.space_cgroup(space.desk.id.number())));
        SpaceInfo { memory_current, ..info(space) }
    }

    /// How many spaces this desktop holds at most.
    pub(crate) fn space_max(&self) -> usize {
        self.spaces.units.as_ref().map_or(MAX_SPACES, |units| super::slice::max_spaces(&self.config.spaces, units.machine) as usize)
    }

    /// `list_spaces`: one session's (a space connection), or all (`system`).
    pub(crate) fn space_infos(&self, owner: Option<&SessionId>) -> Vec<SpaceInfo> {
        match owner {
            Some(owner) => self.spaces.iter().filter(|s| &s.owner == owner).map(|s| self.space_info_own(s)).collect(),
            None => self.spaces.iter().map(info).collect(),
        }
    }

    /// `destroy_space`: `owner` = a space connection, which closes only
    /// its own; `None` = `system`.
    pub(crate) fn space_destroy(&mut self, owner: Option<&SessionId>, space: &SpaceId) -> Result<(), Failure> {
        let Some((desk, its)) = self.spaces.iter().find(|s| &s.id == space).map(|s| (s.desk.id, s.owner.clone())) else {
            return Err(Failure::new(ErrorCode::NotFound, "no such space"));
        };
        if owner.is_some_and(|o| *o != its) {
            return Err(Failure::new(ErrorCode::Forbidden, "another session's space"));
        }
        self.close_space(desk);
        Ok(())
    }

    /// The ops a space connection asks about its own space `desk`: lists,
    /// focus, close and capture. It searches that space only: a window id
    /// or an output name of another desk is `not_found`.
    pub(crate) fn space_call(&mut self, desk: DeskId, request: Request, caller: Caller) -> Reply {
        let json = |v: serde_json::Value| Ok(Some((v, None)));
        let Some(space) = self.spaces.get(desk) else { return Err(Failure::new(ErrorCode::NotFound, "this grant has no space")) };
        let (id, output) = (space.id.clone(), space.output.clone());
        match request {
            Request::ListWindows => {
                let focus = space.desk.seat.get_keyboard().and_then(|k| k.current_focus());
                let windows: Vec<WindowInfo> = space
                    .desk
                    .space
                    .elements()
                    // A menu or a tooltip of an X11 app is no window of its own.
                    .filter(|w| !crate::ipc::x11_override_redirect(w))
                    .filter_map(|w| {
                        let g = space.desk.space.element_geometry(w)?;
                        let protected = self.is_protected_window(w);
                        let (title, app_id) = window_title(w);
                        let focused = focus.is_some() && smithay::wayland::seat::WaylandFocus::wl_surface(w).map(|s| s.into_owned()) == focus;
                        Some(WindowInfo { id: window_id(w), title: title.filter(|_| !protected), app_id, x: g.loc.x, y: g.loc.y, width: g.size.w, height: g.size.h, focused, fullscreen: false, protected, x11: crate::ipc::is_x11(w), workspace: 0, minimized: false, maximized: false, sticky: false, urgent: false, space: Some(id.clone()) })
                    })
                    .collect();
                json(serde_json::to_value(windows).unwrap())
            }
            Request::ListOutputs => {
                let size = output.current_mode().map(|m| m.size).unwrap_or_default();
                let modes = vec![ede_protocol::ModeInfo { width: size.w, height: size.h, refresh: 60_000, preferred: true, current: true }];
                let p = output.physical_properties();
                let info = OutputInfo { name: output.name(), x: 0, y: 0, width: size.w, height: size.h, scale: 1.0, modes, make: p.make, model: p.model, physical_mm: [0, 0], space: Some(id), transform: None, primary: false, calibrates: false };
                json(serde_json::to_value(vec![info]).unwrap())
            }
            Request::FocusWindow { window } => {
                let window = self.space_window_by_id(desk, &window)?;
                self.space_focus(desk, Some(window));
                json(serde_json::Value::Null)
            }
            Request::CloseWindow { window } => {
                let window = self.space_window_by_id(desk, &window)?;
                self.close_window(&window);
                json(serde_json::Value::Null)
            }
            Request::Capture { target, since } => {
                match target {
                    CaptureTarget::Output { name } if name == output.name() => {}
                    CaptureTarget::Output { .. } => return Err(Failure::new(ErrorCode::NotFound, "no such output")),
                    CaptureTarget::Space { space } if space == id => {}
                    CaptureTarget::Space { .. } => return Err(Failure::new(ErrorCode::Forbidden, "another session's space")),
                    CaptureTarget::Window { .. } => return Err(Failure::new(ErrorCode::Forbidden, "not an op of an agent space")),
                }
                self.space_capture(desk, since, caller, true)
            }
            _ => Err(Failure::new(ErrorCode::Forbidden, "not an op of an agent space")),
        }
    }

    /// #EDE-27: `space_accessibility` of a space connection, its own space
    /// `desk`: its bus (once something was launched there and while no
    /// protected app is there, [`super::a11y`]), its processes classified,
    /// and its windows with their processes.
    pub(crate) fn space_accessibility(&self, desk: DeskId) -> Result<SpaceAccessibility, Failure> {
        let space = self.spaces.get(desk).ok_or_else(|| Failure::new(ErrorCode::NotFound, "this grant has no space"))?;
        if space.a11y.closed {
            return Err(Failure::new(ErrorCode::Unavailable, "a protected app is open in this space, so it has no accessibility bus: once it is closed, relaunch an app to read it"));
        }
        if !space.session.started() || std::os::unix::net::UnixStream::connect(space.dir.join("bus")).is_err() {
            return Err(Failure::new(ErrorCode::Unavailable, "the space has no bus yet: launch an app in it first"));
        }
        let focus = space.desk.seat.get_keyboard().and_then(|k| k.current_focus());
        let windows = space
            .desk
            .space
            .elements()
            .filter(|w| !crate::ipc::x11_override_redirect(w))
            .filter_map(|w| {
                let g = space.desk.space.element_geometry(w)?;
                let protected = self.is_protected_window(w);
                let (title, app_id) = window_title(w);
                let focused = focus.is_some() && smithay::wayland::seat::WaylandFocus::wl_surface(w).map(|s| s.into_owned()) == focus;
                // The surface's origin: the geometry's place less the geometry's offset in it.
                let surface = g.loc - smithay::desktop::space::SpaceElement::geometry(w).loc;
                Some(SpaceWindow { id: window_id(w), pid: crate::protected::window_pid(self, w), app_id, title: title.filter(|_| !protected), x: g.loc.x, y: g.loc.y, width: g.size.w, height: g.size.h, surface_x: surface.x, surface_y: surface.y, focused, protected })
            })
            .collect();
        Ok(SpaceAccessibility { bus: space.session.address(&space.dir), processes: self.space_processes(desk), windows })
    }

    fn space_window_by_id(&self, desk: DeskId, id: &WindowId) -> Result<Window, Failure> {
        let found = self.try_desk(desk).and_then(|d| d.space.elements().find(|w| &window_id(w) == id).cloned());
        found.ok_or_else(|| Failure::new(ErrorCode::NotFound, "no such window"))
    }
}
