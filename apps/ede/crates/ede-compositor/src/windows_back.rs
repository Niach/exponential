//! A screen that comes back (#AOS-22: switched on again, plugged in again,
//! a change of Settings › Display that ran out) has its windows again: the
//! ones that left with it and that nobody moved since, as they were on it.

use smithay::{desktop::Window, output::Output, utils::IsAlive};

use crate::{
    layout::Rect,
    state::{set_window_state, window_state, Ede, WindowState},
};

/// A window of a screen that went.
pub(crate) struct Left {
    window: Window,
    /// The screen's name and where it was.
    output: String,
    screen: Rect,
    /// The window on it.
    place: Rect,
    state: WindowState,
    /// Where it went instead.
    now: Option<Stand>,
}

/// How a window stands on the desktop; equal = nobody moved it.
#[derive(Clone, Copy, PartialEq)]
struct Stand {
    at: Option<(i32, i32)>,
    tile: Option<crate::layout::Tile>,
    fullscreen: bool,
}

impl Ede {
    fn stand(&self, window: &Window) -> Stand {
        let st = window_state(window);
        let at = self.desk.space.element_geometry(window).map(|g| g.loc).or(st.parked_at);
        Stand { at: at.map(|p| (p.x, p.y)), tile: st.tile, fullscreen: st.fullscreen.is_some() }
    }

    /// The ones nobody moved since.
    pub(crate) fn windows_still_left(&mut self) -> Vec<Left> {
        let mut left = std::mem::take(&mut self.outputs_off.left);
        left.retain(|l| l.window.alive() && l.now == Some(self.stand(&l.window)));
        left
    }

    /// The windows on `output`, before it goes. One that came from another
    /// screen that is gone still belongs to that one.
    pub(crate) fn windows_leaving(&mut self, output: &Output) -> Vec<Left> {
        let mut known = self.windows_still_left();
        known.retain(|l| l.output != output.name());
        if let Some(screen) = self.desk.space.output_geometry(output) {
            for window in self.all_windows() {
                let state = window_state(&window);
                let Some(at) = self.desk.space.element_geometry(&window).map(|g| g.loc).or(state.parked_at) else { continue };
                let place = Rect::new(at, window.geometry().size);
                // A tiled or fullscreen one that waits has its corner there.
                let probe = if state.tile.is_some() || state.fullscreen.is_some() { at.to_f64() } else { at.to_f64() + place.size.to_f64().to_point().downscale(2.0) };
                if screen.to_f64().contains(probe) && !known.iter().any(|l| l.window == window) {
                    known.push(Left { window, output: output.name(), screen, place, state, now: None });
                }
            }
        }
        known
    }

    /// They stand elsewhere now.
    pub(crate) fn windows_left(&mut self, mut left: Vec<Left>) {
        for l in &mut left {
            l.now = Some(self.stand(&l.window));
        }
        self.outputs_off.left = left;
    }

    /// `output` is there: its windows go back onto it, nobody is raised or
    /// activated.
    pub(crate) fn windows_back(&mut self, output: &Output) {
        let (back, others) = std::mem::take(&mut self.outputs_off.left).into_iter().partition(|l| l.output == output.name());
        self.outputs_off.left = others;
        let back: Vec<Left> = back;
        for l in back {
            if !l.window.alive() || l.now != Some(self.stand(&l.window)) {
                continue;
            }
            let window = &l.window;
            let along = |ede: &Ede, r: Rect| ede.moved_along(window, r, Some(l.screen), output);
            let to = along(self, l.place);
            let mut st = window_state(window);
            st.restore = l.state.restore.map(|r| along(self, r));
            st.fullscreen = l.state.fullscreen.map(|r| along(self, r));
            st.tile = l.state.tile;
            if self.desk.space.element_geometry(window).is_none() {
                // Parked or minimized: it comes back there.
                let corner = self.desk.space.output_geometry(output).map(|g| g.loc);
                st.parked_at = if st.tile.is_some() || st.fullscreen.is_some() { corner } else { Some(to.loc) };
                set_window_state(window, st);
                continue;
            }
            set_window_state(window, st);
            if st.fullscreen.is_some() {
                self.fit_fullscreen(window, output);
            } else if let Some(tile) = st.tile {
                self.tile_on(window, tile, output);
            } else {
                self.relocate_window(window, to.loc);
                if to.size != window.geometry().size {
                    self.resize_floating(window, to);
                }
            }
            self.send_preferred_scale(window);
        }
    }
}
