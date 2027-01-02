//! Screens the person switched off (#AOS-22): `[[outputs]] enabled = false`
//! in the config, and `set_output`'s `enabled` live. An off screen is out of
//! the space as an unplugged one is: its windows, the panel and the pointer
//! go where they go then.
//!
//! The desktop is never left without a picture: a screen stays off only
//! while another one the person did not switch off is on. Unplug that one
//! (or it fails to come up) and the off ones are lit again.

use std::{collections::HashMap, sync::Mutex};

use smithay::{
    output::Output,
    reexports::wayland_server::backend::GlobalId,
    utils::{Logical, Point},
};

use crate::{layout::Rect, state::Ede};

/// A connected screen that is off.
struct Off {
    /// Its modes and name, for Settings; clients never see it.
    output: Output,
    /// The GPU it hangs on (udev), `None` = the other backends'.
    device: Option<u64>,
}

/// Brings the backend's screens in line with [`Ede::stays_off`].
pub type Settle = Box<dyn FnMut(&mut Ede) -> Result<(), String>>;

#[derive(Default)]
pub struct OutputsOff {
    /// What `set_output` asked since the last config reload, before the
    /// config's own `enabled`.
    live: HashMap<String, bool>,
    off: Vec<Off>,
    /// Whose windows come back with their screen ([`crate::windows_back`]).
    pub(crate) left: Vec<crate::windows_back::Left>,
    /// udev's: a scan of every GPU's connectors. Without one the outputs
    /// are switched here (headless, nested).
    pub settle: Option<Settle>,
}

impl OutputsOff {
    /// A config reload: the file says what is off again.
    pub(crate) fn forget_live(&mut self) {
        self.live.clear();
    }

    pub(crate) fn output(&self, name: &str) -> Option<&Output> {
        self.off.iter().map(|o| &o.output).find(|o| o.name() == name)
    }

    /// Whether a screen of the GPU `device` is off.
    pub fn any_of(&self, device: u64) -> bool {
        self.off.iter().any(|o| o.device == Some(device))
    }
}

/// The `wl_output` global of an output, while it is announced.
#[derive(Default)]
struct Global(Mutex<Option<GlobalId>>);

impl Ede {
    /// Announces `output` to the person's clients.
    pub fn announce_output(&self, output: &Output) {
        let global = self.person_output_global(output);
        output.user_data().insert_if_missing_threadsafe(Global::default);
        let before = output.user_data().get::<Global>().unwrap().0.lock().unwrap().replace(global);
        if let Some(before) = before {
            self.display_handle.disable_global::<Ede>(before);
        }
    }

    /// Takes `output` back from the clients. Disabled, not removed: a bind
    /// that is on its way is no protocol error.
    pub fn withdraw_output(&self, output: &Output) {
        if let Some(global) = output.user_data().get::<Global>().and_then(|g| g.0.lock().unwrap().take()) {
            self.display_handle.disable_global::<Ede>(global);
        }
    }

    /// The person switched `name` off (it may be on all the same:
    /// [`Self::stays_off`]).
    pub fn wants_off(&self, name: &str) -> bool {
        let on = self.outputs_off.live.get(name).copied().or_else(|| self.config.output(name).and_then(|s| s.enabled));
        on == Some(false)
    }

    /// Whether a screen is on that the person did not switch off.
    pub fn a_wanted_output_is_on(&self) -> bool {
        self.desk.space.outputs().any(|o| !self.wants_off(&o.name()))
    }

    /// Whether `name` is off now: switched off, and not needed as the only
    /// picture.
    pub fn stays_off(&self, name: &str) -> bool {
        self.wants_off(name) && self.a_wanted_output_is_on()
    }

    /// An off screen's scale and rotation, as [`Self::add_output`] gives
    /// them.
    pub fn configure_off_output(&self, output: &Output) {
        let scale = self.initial_scale(output).map(smithay::output::Scale::Fractional);
        let transform = self.config.output(&output.name()).and_then(|s| s.parsed_transform());
        output.change_current_state(None, transform, scale, None);
    }

    /// The screens of the GPU `device` that are off now (a scan's result).
    pub fn set_off_outputs(&mut self, device: Option<u64>, now: Vec<Output>) {
        let before: Vec<String> = self.outputs_off.off.iter().filter(|o| o.device == device).map(|o| o.output.name()).collect();
        let names: Vec<String> = now.iter().map(|o| o.name()).collect();
        self.outputs_off.off.retain(|o| o.device != device);
        self.outputs_off.off.extend(now.into_iter().map(|output| Off { output, device }));
        // One that came or went while it is off: Settings lists them anew.
        for name in before.iter().filter(|n| !names.contains(n)).chain(names.iter().filter(|n| !before.contains(n))) {
            self.output_changed(name.clone());
        }
    }

    /// An off screen without a GPU was unplugged (the headless backend's).
    pub(crate) fn forget_off_output(&mut self, output: &Output) {
        self.outputs_off.off.retain(|o| o.output != *output);
        self.output_changed(output.name());
    }

    /// Switches every screen on or off as the person wants it now.
    pub fn settle_outputs_off(&mut self) -> Result<(), String> {
        if let Some(mut settle) = self.outputs_off.settle.take() {
            let done = settle(self);
            self.outputs_off.settle = Some(settle);
            return done;
        }
        let (mut off, others): (Vec<Off>, Vec<Off>) = std::mem::take(&mut self.outputs_off.off).into_iter().partition(|o| o.device.is_none());
        self.outputs_off.off = others;
        // On first, so there is always one to move to.
        let back: Vec<Off> = off.extract_if(.., |o| !self.wants_off(&o.output.name())).collect();
        for o in &back {
            self.light(&o.output);
        }
        if self.a_wanted_output_is_on() {
            for output in self.desk.space.outputs().filter(|o| self.wants_off(&o.name())).cloned().collect::<Vec<_>>() {
                crate::outputs::unmark_primary(&output);
                self.remove_output(&output);
                self.withdraw_output(&output);
                off.push(Off { output, device: None });
            }
        } else {
            for o in off.drain(..) {
                self.light(&o.output);
            }
        }
        self.outputs_off.off.extend(off);
        Ok(())
    }

    fn light(&mut self, output: &Output) {
        self.announce_output(output);
        self.add_output(output);
    }

    /// `set_output`'s `enabled`: switches `name` and says when it could not.
    pub(crate) fn switch_output(&mut self, name: &str, on: bool) -> Result<(), String> {
        let lit = self.output_named(name).is_some();
        if !lit && self.outputs_off.output(name).is_none() {
            return Err(format!("no output {name}"));
        }
        if !on && lit && !self.desk.space.outputs().any(|o| o.name() != name && !self.wants_off(&o.name())) {
            return Err(format!("{name} is the only screen that is on"));
        }
        let before = self.outputs_off.live.insert(name.to_string(), on);
        let settled = self.settle_outputs_off();
        let done = match settled {
            Ok(()) if self.output_named(name).is_some() == on => return Ok(()),
            Ok(()) => Err(format!("{name} could not be switched {}", if on { "on" } else { "off" })),
            Err(e) => Err(e),
        };
        match before {
            Some(b) => self.outputs_off.live.insert(name.to_string(), b),
            None => self.outputs_off.live.remove(name),
        };
        let _ = self.settle_outputs_off();
        done
    }

    /// Where the off screen `name` comes back: its own place, or right of
    /// the others when one of them has it now.
    pub(crate) fn place_when_on(&self, name: &str) -> Option<Rect> {
        let output = self.outputs_off.output(name)?;
        let size = output.current_transform().transform_size(output.current_mode()?.size).to_f64().to_logical(output.current_scale().fractional_scale()).to_i32_ceil();
        let taken: Vec<Rect> = self.desk.space.outputs().filter_map(|o| self.desk.space.output_geometry(o)).collect();
        let own = self.pinned_position(output).map(|at| Rect::new(at, size)).filter(|r| !taken.iter().any(|t| t.overlaps(*r)));
        Some(own.unwrap_or_else(|| {
            let x = taken.iter().map(|t| t.loc.x + t.size.w).max().unwrap_or(0);
            Rect::new(Point::<i32, Logical>::from((x, 0)), size)
        }))
    }

    /// [`ede_protocol::Request::ListOffOutputs`].
    pub fn off_output_infos(&self) -> Vec<ede_protocol::OutputInfo> {
        let mut infos: Vec<_> = self.outputs_off.off.iter().filter_map(|o| Some(crate::ipc::output_info(&o.output, self.place_when_on(&o.output.name())?, false))).collect();
        infos.sort_by(|a, b| a.name.cmp(&b.name));
        infos
    }
}
