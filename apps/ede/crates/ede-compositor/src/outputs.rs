//! Outputs (#EDE-18): the mode, scale and position an output runs at,
//! from `[[outputs]]` in the config at start and reload, and live through
//! ede-protocol's `set_output` (the Displays page, #EDE-14). A mode change
//! goes through the backend's [`crate::state::Ede::set_mode`] (udev: a
//! modeset; headless and nested: the virtual output's size); scale and
//! position change here. Fractional scale (wp-fractional-scale-v1 +
//! wp-viewporter) reaches every surface as its preferred scale.

use std::sync::Mutex;

use smithay::{
    desktop::{layer_map_for_output, LayerSurface, Window},
    output::{Mode, Output, Scale},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Logical, Point, Rectangle, Transform},
    wayland::{compositor::with_states, fractional_scale::{with_fractional_scale, FractionalScaleHandler}},
};

use crate::{
    layout::Rect,
    state::{set_window_state, window_state, Ede},
};

/// A change asked of one output; `None` = keep.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputChange {
    pub mode: Option<(i32, i32, i32)>,
    pub scale: Option<f64>,
    pub position: Option<(i32, i32)>,
    /// #EDE-317: its rotation; the space lays it out turned (a 90° output
    /// is as wide as its mode is high).
    pub transform: Option<Transform>,
    /// #EDE-318: `true` makes it the primary output, `false` hands that
    /// back to the first one.
    pub primary: Option<bool>,
    /// #AOS-22: switched on or off ([`crate::outputs_off`]).
    pub enabled: Option<bool>,
}

/// An output whose transform is the backend's own (the winit window's GL
/// flip): it does not rotate, and says it is upright (#EDE-317).
pub struct FixedTransform;

/// A layer surface that named no output: it lives on the primary output
/// and moves with it (the shell's taskbar, #EDE-318).
pub struct OnPrimary;

/// The output the person made primary ([`Ede::primary_output`]).
#[derive(Default)]
struct Primary(Mutex<bool>);

/// `output` goes off (#AOS-22): one that comes back is the primary one only
/// when it is made so again, which moves the taskbar with it.
pub(crate) fn unmark_primary(output: &Output) {
    if let Some(p) = output.user_data().get::<Primary>() {
        *p.0.lock().unwrap() = false;
    }
}

fn is_marked_primary(output: &Output) -> bool {
    output.user_data().get::<Primary>().is_some_and(|p| *p.0.lock().unwrap())
}

/// Takes the layer surfaces that named no output off `output`.
fn take_primary_layers(output: &Output) -> Vec<LayerSurface> {
    let mut map = layer_map_for_output(output);
    let layers: Vec<_> = map.layers().filter(|l| l.user_data().get::<OnPrimary>().is_some()).cloned().collect();
    for l in &layers {
        map.unmap_layer(l);
    }
    layers
}

/// `output`'s rotation as `set_output` names it, `None` = upright (and the
/// winit window's, whose flip is its own).
pub fn transform_of(output: &Output) -> Option<&'static str> {
    if output.user_data().get::<FixedTransform>().is_some() {
        return None;
    }
    Some(output.current_transform()).filter(|t| *t != Transform::Normal).map(crate::config::transform_name)
}

/// The mode `refresh` (mHz) means among those of one size. Settings and the
/// file write "60" for 59.94 and 60.00 alike: the screen's `preferred` one
/// is meant where both fit, else the nearest.
pub(crate) fn nearest_mode(modes: Vec<Mode>, preferred: Option<Mode>, refresh: i32) -> Option<Mode> {
    let off = |m: &Mode| (m.refresh - refresh).abs();
    modes.into_iter().filter(|m| off(m) < 500).min_by_key(|m| (Some(*m) != preferred, off(m)))
}

impl Ede {
    pub fn output_named(&self, name: &str) -> Option<Output> {
        self.desk.space.outputs().find(|o| o.name() == name).cloned()
    }

    /// The mode of `output` matching `(w, h, refresh mHz)`; refresh 0 = the
    /// highest refresh of that size.
    pub fn find_mode(output: &Output, (w, h, refresh): (i32, i32, i32)) -> Option<Mode> {
        let mut modes: Vec<Mode> = output.modes().into_iter().filter(|m| m.size.w == w && m.size.h == h).collect();
        modes.sort_by_key(|m| std::cmp::Reverse(m.refresh));
        if refresh == 0 {
            return modes.first().copied();
        }
        nearest_mode(modes, output.preferred_mode(), refresh)
    }

    /// Applies `change` to the output called `name`.
    pub fn set_output(&mut self, name: &str, change: &OutputChange) -> Result<(), String> {
        // Before anything changes: a refused request changes nothing.
        if change.scale.is_some_and(|s| !(0.5..=4.0).contains(&s)) {
            return Err("scale must be between 0.5 and 4".into());
        }
        let off = self.outputs_off.output(name).cloned();
        if let (Some(output), Some(mode), Some(true)) = (&off, change.mode, change.enabled) {
            Self::known_mode(output, mode)?;
        }
        // #AOS-22: on first, then the rest applies to it. One that is off
        // takes nothing else.
        let place = change.enabled.filter(|on| *on).and_then(|_| self.place_when_on(name)).map(|r| (r.loc.x, r.loc.y));
        if let Some(on) = change.enabled {
            self.switch_output(name, on)?;
            if !on {
                return Ok(());
            }
        }
        let done = self.change_output(name, &OutputChange { position: change.position.or(place), ..change.clone() });
        if done.is_err() && off.is_some() && change.enabled == Some(true) {
            let _ = self.switch_output(name, false);
        }
        done
    }

    fn known_mode(output: &Output, wanted: (i32, i32, i32)) -> Result<Mode, String> {
        Self::find_mode(output, wanted).ok_or_else(|| format!("{} has no mode {}x{}@{}", output.name(), wanted.0, wanted.1, wanted.2 as f64 / 1000.0))
    }

    /// The output is on.
    fn change_output(&mut self, name: &str, change: &OutputChange) -> Result<(), String> {
        let position = change.position;
        let output = self.output_named(name).ok_or_else(|| format!("no output {name}"))?;
        // The winit window's output says it is upright: upright is no
        // change, any rotation is refused.
        let fixed = output.user_data().get::<FixedTransform>().is_some();
        let transform = change.transform.filter(|t| !(fixed && *t == Transform::Normal));
        if fixed && transform.is_some() {
            return Err(format!("{name} cannot rotate (a nested window)"));
        }
        let sealed = self.sealed_places();
        let before = self.laid_out();
        if let Some(wanted) = change.mode {
            let mode = Self::known_mode(&output, wanted)?;
            if output.current_mode() != Some(mode) {
                match self.set_mode.as_mut() {
                    Some(set) => set(&output, mode)?,
                    None => output.change_current_state(Some(mode), None, None, None),
                }
            }
        }
        if let Some(scale) = change.scale {
            output.change_current_state(None, None, Some(Scale::Fractional(scale)), None);
        }
        if let Some(t) = transform.filter(|t| *t != output.current_transform()) {
            output.change_current_state(None, Some(t), None, None);
        }
        if let Some(at) = position {
            pin_position(&output, at.into());
        }
        let at = position.map(Into::into).or_else(|| self.desk.space.output_geometry(&output).map(|g| g.loc)).unwrap_or_default();
        self.desk.space.map_output(&output, at);
        // #EDE-139: the rest close ranks and every window stays on its
        // output (tiled and fullscreen ones fill it again); all of them
        // learn their output's scale.
        self.relayout(&before);
        for l in layer_map_for_output(&output).layers() {
            set_surface_scale(l.wl_surface(), output.current_scale().fractional_scale());
        }
        self.update_x11_scale();
        if let Some(primary) = change.primary {
            self.set_primary(&output, primary);
        }
        self.pointer_onto_outputs();
        self.sealed_prompts_moved(&sealed);
        self.output_changed(name.to_string());
        Ok(())
    }

    /// #EDE-318: the primary output: the one made so (`[[outputs]]
    /// primary`, `set_output`), else the first in the space. The taskbar's
    /// output (layer surfaces that name none), the hot corners', where
    /// windows of an output that went away reopen, and where absolute
    /// pointer motion lands.
    pub fn primary_output(&self) -> Option<Output> {
        self.desk.space.outputs().find(|o| is_marked_primary(o)).or_else(|| self.desk.space.outputs().next()).cloned()
    }

    /// Makes `output` the primary one (`on`; the others stop being it) or
    /// hands that back to the first output; the layer surfaces that named
    /// no output move to the new primary.
    pub fn set_primary(&mut self, output: &Output, on: bool) {
        let was = self.primary_output();
        for o in self.desk.space.outputs() {
            let mark = if o == output { on } else { !on && is_marked_primary(o) };
            o.user_data().insert_if_missing_threadsafe(Primary::default);
            *o.user_data().get::<Primary>().unwrap().0.lock().unwrap() = mark;
        }
        let Some(now) = self.primary_output() else { return };
        if was.as_ref() != Some(&now) {
            self.rehome_primary_layers(&now);
        }
    }

    /// The layer surfaces that named no output ([`OnPrimary`]) move onto
    /// `to`; the outputs they left and `to` re-arrange.
    fn rehome_primary_layers(&mut self, to: &Output) {
        let mut moved = Vec::new();
        let mut left = Vec::new();
        for o in self.desk.space.outputs().filter(|o| *o != to).cloned().collect::<Vec<_>>() {
            let layers = take_primary_layers(&o);
            if layers.is_empty() {
                continue;
            }
            layer_map_for_output(&o).arrange();
            moved.extend(layers);
            left.push(o);
        }
        // The shell's, from before the last output went away.
        moved.extend(std::mem::take(&mut self.homeless_layers).into_iter().filter(|l| l.alive()));
        if moved.is_empty() {
            return;
        }
        let mut map = layer_map_for_output(to);
        for l in &moved {
            set_surface_scale(l.wl_surface(), to.current_scale().fractional_scale());
            if let Err(e) = map.map_layer(l) {
                tracing::warn!("a layer surface did not move to {}: {e}", to.name());
            }
        }
        map.arrange();
        drop(map);
        for o in left.iter().chain(std::iter::once(to)) {
            self.refit_tiles(o);
        }
    }

    /// `output` is gone (out of the space already): the layer surfaces that
    /// named none go to the primary one, or wait for the next output (a
    /// monitor switched off takes the only one away); those that chose it
    /// hear `closed`.
    pub(crate) fn layers_off(&mut self, output: &Output) {
        self.homeless_layers.extend(take_primary_layers(output));
        let chose_it: Vec<_> = layer_map_for_output(output).layers().cloned().collect();
        for layer in chose_it {
            layer.layer_surface().send_close();
        }
        if let Some(now) = self.primary_output() {
            self.rehome_primary_layers(&now);
        }
    }

    /// The first output after none: the shell's layers come back, and every
    /// window fits it (it may be smaller than the one before).
    pub(crate) fn first_output_back(&mut self, output: &Output) {
        self.rehome_primary_layers(output);
        // What another screen takes back is still its own (#AOS-22).
        let left = self.windows_still_left();
        self.relayout(&[]);
        self.windows_left(left);
    }

    /// The pointer never stays where no output is (its screen went away or
    /// shrank): it comes to the nearest point of one.
    pub(crate) fn pointer_onto_outputs(&mut self) {
        let Some(at) = self.desk.seat.get_pointer().map(|p| p.current_location()) else { return };
        let to = self.clamp_to_outputs(at);
        if to != at {
            self.pointer_motion_to(to, crate::ipc::now_ms() as u32);
        }
    }

    /// The backend changed `output`'s mode under it (hotplug: a VM window
    /// resized, a monitor's new EDID): [`Self::relayout`].
    pub fn output_resized(&mut self, output: &Output) {
        let sealed = self.sealed_places();
        let before = self.laid_out();
        self.relayout(&before);
        self.pointer_onto_outputs();
        self.sealed_prompts_moved(&sealed);
        self.output_changed(output.name());
    }

    /// Where each output was last laid out, in the space's order: what
    /// [`Self::relayout`] moves windows along from (the backend may have
    /// changed a mode under it already).
    pub(crate) fn laid_out(&self) -> Vec<(Output, Rect)> {
        self.desk
            .space
            .outputs()
            .filter_map(|o| {
                let laid = o.user_data().get::<LaidOut>().and_then(|l| *l.0.lock().unwrap());
                Some((o.clone(), laid.or_else(|| self.desk.space.output_geometry(o))?))
            })
            .collect()
    }

    /// Maps `output` at `at` in the space and remembers where it went.
    pub(crate) fn place_output(&mut self, output: &Output, at: Point<i32, Logical>) {
        self.desk.space.map_output(output, at);
        // #EDE-250: clients learn where it is too (wl_output geometry,
        // xdg_output's logical position). Space::map_output keeps the place
        // to itself, so every output said (0, 0): Xwayland laid a second
        // monitor over the first, and GTK and Chromium placed popups and
        // fullscreen windows on the wrong one.
        if output.current_location() != at {
            output.change_current_state(None, None, None, Some(at));
        }
        let laid = self.desk.space.output_geometry(output);
        output.user_data().insert_if_missing_threadsafe(LaidOut::default);
        *output.user_data().get::<LaidOut>().unwrap().0.lock().unwrap() = laid;
    }

    /// After a display change (`before` = [`Self::laid_out`] until then):
    /// the outputs without a configured or set position close ranks left
    /// to right, every output's layers re-arrange, and each window stays
    /// on its output (#EDE-139): it goes along as the output moves, a tiled
    /// or fullscreen one fills it again, one it no longer holds (it shrank)
    /// comes back inside it. The windows of an output that went away (or on
    /// none) reopen on the first one. Nobody is raised or activated.
    pub(crate) fn relayout(&mut self, before: &[(Output, Rect)]) {
        let mut outputs: Vec<Output> = self.desk.space.outputs().cloned().collect();
        outputs.sort_by_key(|o| self.desk.space.output_geometry(o).map(|g| g.loc.x).unwrap_or(0));
        let mut x = 0;
        for o in &outputs {
            let at = self.pinned_position(o).unwrap_or_else(|| (x, 0).into());
            self.place_output(o, at);
            layer_map_for_output(o).arrange();
            if let Some(g) = self.desk.space.output_geometry(o) {
                x = x.max(g.loc.x + g.size.w);
            }
        }
        let mut lost = Vec::new();
        for w in self.desk.space.elements().cloned().collect::<Vec<_>>() {
            let Some(geo) = self.desk.space.element_geometry(&w) else { continue };
            let Some((output, from)) = self.output_before(before, geo) else {
                lost.push(w);
                continue;
            };
            let mut st = window_state(&w);
            st.restore = st.restore.map(|r| self.place_after(&w, r, before, &output));
            st.fullscreen = st.fullscreen.map(|r| self.place_after(&w, r, before, &output));
            set_window_state(&w, st);
            if st.fullscreen.is_some() {
                self.fit_fullscreen(&w, &output);
            } else if let Some(tile) = st.tile {
                self.tile_on(&w, tile, &output);
            } else {
                let to = self.moved_along(&w, geo, from, &output);
                if to.loc != geo.loc {
                    self.relocate_window(&w, to.loc);
                }
                if to.size != geo.size {
                    self.resize_floating(&w, to);
                }
            }
        }
        // Parked (another workspace) and minimized windows keep their place
        // on their output as it moves; a tiled or fullscreen one waits at
        // its output's corner and fills it as it comes back
        // ([`Ede::map_parked`]). On an output that went away they have no
        // place: they reopen on the first one.
        for w in self.desk.workspaces.parked.iter().chain(&self.desk.minimized).cloned().collect::<Vec<_>>() {
            let mut st = window_state(&w);
            let Some(at) = st.parked_at else { continue };
            let was = Rectangle::new(at, w.geometry().size);
            st.parked_at = self.output_before(before, was).and_then(|(output, from)| {
                st.restore = st.restore.map(|r| self.place_after(&w, r, before, &output));
                st.fullscreen = st.fullscreen.map(|r| self.place_after(&w, r, before, &output));
                if st.tile.is_some() || st.fullscreen.is_some() {
                    return self.desk.space.output_geometry(&output).map(|g| g.loc);
                }
                let to = self.moved_along(&w, was, from, &output);
                if to.size != was.size {
                    self.resize_floating(&w, to);
                }
                Some(to.loc)
            });
            set_window_state(&w, st);
        }
        self.rehome_lost_windows(&lost);
        for w in self.desk.space.elements().cloned().collect::<Vec<_>>() {
            self.send_preferred_scale(&w);
        }
    }

    /// The output `r`'s centre was on before the change, when it is still
    /// there, and where that was.
    fn output_before(&self, before: &[(Output, Rect)], r: Rect) -> Option<(Output, Option<Rect>)> {
        let center = r.loc.to_f64() + r.size.to_f64().to_point().downscale(2.0);
        match before.iter().find(|(_, g)| g.to_f64().contains(center)) {
            Some((output, was)) => self.desk.space.output_geometry(output).map(|_| (output.clone(), Some(*was))),
            // On no output as they were laid out (a backend resized one
            // and never said so): the one it is on now.
            None => self.desk.space.output_under(center).next().map(|o| (o.clone(), None)),
        }
    }

    /// Where `r`, a place `window` goes back to (leaving a tile or
    /// fullscreen), is after the change: along with its own output, or a
    /// free spot on `home` (the window's output) when that one went away.
    fn place_after(&self, window: &Window, r: Rect, before: &[(Output, Rect)], home: &Output) -> Rect {
        match self.output_before(before, r) {
            Some((output, from)) => self.moved_along(window, r, from, &output),
            None => self.reopened(window, r, home),
        }
    }

    /// Where `output` stays whatever the others do: the one
    /// `set_output` gave it last (a config reload gives it the file's), else
    /// `[[outputs]]` `position`.
    pub(crate) fn pinned_position(&self, output: &Output) -> Option<Point<i32, Logical>> {
        let set = output.user_data().get::<SetPosition>().and_then(|p| *p.0.lock().unwrap());
        set.or_else(|| self.config.output(&output.name()).and_then(|s| s.position).map(|[x, y]| Point::from((x, y))))
    }

    /// Re-applies every `[[outputs]]` entry (a config reload).
    pub fn apply_output_settings(&mut self) {
        let names: Vec<String> = self.desk.space.outputs().map(|o| o.name()).collect();
        for name in names {
            let Some(settings) = self.config.output(&name).cloned() else { continue };
            let change = OutputChange {
                mode: settings.parsed_mode(),
                scale: settings.scale,
                position: settings.position.map(|[x, y]| (x, y)),
                // The nested window keeps its own (said once at start).
                transform: settings.parsed_transform().filter(|_| self.output_named(&name).is_some_and(|o| o.user_data().get::<FixedTransform>().is_none())),
                primary: settings.primary.then_some(true),
                enabled: None,
            };
            if let Err(e) = self.set_output(&name, &change) {
                tracing::warn!("output {name}: {e}");
            }
        }
    }

    /// `(w, h, refresh)` the config asks for `name`, if a mode is set.
    pub fn configured_mode(&self, name: &str) -> Option<(i32, i32, i32)> {
        self.config.output(name)?.parsed_mode()
    }
}

/// Where an output was last laid out ([`Ede::laid_out`]).
#[derive(Default)]
struct LaidOut(Mutex<Option<Rect>>);

/// A position `set_output` gave an output: it stays there as the others
/// change, as a configured one does.
#[derive(Default)]
struct SetPosition(Mutex<Option<Point<i32, Logical>>>);

fn pin_position(output: &Output, at: Point<i32, Logical>) {
    output.user_data().insert_if_missing_threadsafe(SetPosition::default);
    *output.user_data().get::<SetPosition>().unwrap().0.lock().unwrap() = Some(at);
}

pub fn set_surface_scale(surface: &WlSurface, scale: f64) {
    with_states(surface, |states| with_fractional_scale(states, |f| f.set_preferred_scale(scale)));
}

impl FractionalScaleHandler for Ede {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        // #EDE-126: a space's surface gets its own output's scale, never
        // the person's first output's (1 once its space is gone).
        if let Some(id) = crate::spaces::space_of_surface(&surface) {
            let scale = self.spaces.get(id).map_or(1.0, |space| space.output.current_scale().fractional_scale());
            return set_surface_scale(&surface, scale);
        }
        // A layer surface (the taskbar, a popup, the OSD): the output it is
        // on, never the first one (a panel on a 200 % monitor drew at the
        // other's 100 %).
        if let Some(output) = self.desk.space.outputs().find(|o| layer_map_for_output(o).layer_for_surface(&surface, smithay::desktop::WindowSurfaceType::ALL).is_some()).cloned() {
            return set_surface_scale(&surface, output.current_scale().fractional_scale());
        }
        // The output under the window, else the first one.
        let scale = self
            .window_for_surface(&surface)
            .and_then(|w| self.desk.space.element_geometry(&w))
            .and_then(|g| self.output_at(g.loc.to_f64() + g.size.to_f64().to_point().downscale(2.0)))
            .or_else(|| self.primary_output())
            .map(|o| o.current_scale().fractional_scale())
            .unwrap_or(1.0);
        set_surface_scale(&surface, scale);
    }
}
