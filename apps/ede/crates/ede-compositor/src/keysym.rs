//! `InputEvent::Keysym` (#EDE-22): a key named by what it types. ePilot
//! speaks X keysyms (`Return`, `a`, `A`, `€`); the compositor owns the
//! layout, so it finds the key that makes the keysym and the Shift or
//! AltGr its level needs, holds those around the key on press and lets go
//! of them with its release. A keysym only another of the configured
//! layouts makes (`v` while the Russian one is active) is pressed in that
//! layout, which is switched to for the length of the stroke (#EXP-1907).
//! A keysym no configured layout makes (`é` or `😀` on a US layout) is
//! typed through a throwaway keymap that binds it to a spare keycode, sent
//! to the focused client alone and replaced by the seat's again right
//! after the tap (what `wtype` does): the seat's own keymap and xkb state
//! are never touched, so the person's keys mean what they meant, and its
//! other clients hear neither keymap (smithay's `inject_text_keysyms`
//! sends both to every keyboard on the seat) (#EDE-85). Its press types it; its release
//! does nothing. A keysym xkb has no name for = `Ok(false)`, which the
//! socket answers as `not_found`.

use smithay::{
    backend::input::KeyState,
    input::keyboard::{xkb, KeymapFile, Keycode, Keysym, Layout},
    reexports::wayland_server::{protocol::wl_keyboard, Resource},
    utils::SERIAL_COUNTER,
};

use crate::{desk::DeskId, protected::Refused, state::Ede};

#[derive(Debug, Default)]
pub struct Keysyms {
    /// Per key a keysym press holds: the modifier keys it added, released
    /// with it, and the layout it switched away from, restored with it.
    mods: Vec<(Keycode, Vec<Keycode>, Option<Layout>)>,
}

impl Keysyms {
    /// The keys of a connection that went: their modifiers went with them.
    /// The layout the first of them switched away from comes back, for the
    /// caller to restore.
    pub(crate) fn forget(&mut self, keys: &[(u64, Keycode)]) -> Option<Layout> {
        let mut restore = None;
        self.mods.retain(|(key, _, layout)| {
            let gone = keys.iter().any(|(_, k)| k == key);
            if gone {
                restore = restore.or(*layout);
            }
            !gone
        });
        restore
    }
}

impl Ede {
    /// The key making `keysym` and the modifier keys its level needs
    /// (Shift, AltGr), found by trying each on a trial xkb state that has
    /// the seat's locked and latched modifiers (Caps Lock); the plainest
    /// wins. The active layout first, then the others: `Some(layout)` = the
    /// key is that layout's, not the active one's.
    pub fn key_for_keysym(&mut self, desk: DeskId, keysym: u32) -> Option<(Keycode, Vec<Keycode>, Option<Layout>)> {
        let keyboard = self.desk(desk).seat.get_keyboard().unwrap();
        keyboard.with_xkb_state(self, |ctx| {
            let xkb = ctx.xkb().lock().unwrap();
            let active = xkb.active_layout().0;
            // SAFETY: the keymap and the state are only borrowed inside this callback.
            let (keymap, seat) = unsafe { (xkb.keymap(), xkb.state()) };
            // Under a held Ctrl, Alt or Super the key is a shortcut's: it is
            // pressed as the person would, Caps Lock or not (Shift would
            // turn ctrl+z into ctrl+shift+z).
            let chord = [xkb::MOD_NAME_CTRL, xkb::MOD_NAME_ALT, xkb::MOD_NAME_LOGO].iter().any(|name| seat.mod_name_is_active(name, xkb::STATE_MODS_DEPRESSED));
            let (latched, locked) = if chord { (0, 0) } else { (seat.serialize_mods(xkb::STATE_MODS_LATCHED), seat.serialize_mods(xkb::STATE_MODS_LOCKED)) };
            let (min, max) = (keymap.min_keycode().raw(), keymap.max_keycode().raw());
            for layout in std::iter::once(active).chain((0..keymap.num_layouts()).filter(|layout| *layout != active)) {
                let level0 = |sym: u32| (min..=max).map(Keycode::new).find(|kc| keymap.key_get_syms_by_level(*kc, layout, 0).iter().any(|s| s.raw() == sym));
                let shift = level0(xkb::keysyms::KEY_Shift_L);
                let altgr = level0(xkb::keysyms::KEY_ISO_Level3_Shift);
                let combos: Vec<Vec<Keycode>> = [vec![], vec![shift], vec![altgr], vec![shift, altgr]]
                    .into_iter()
                    .filter_map(|mods| mods.into_iter().collect::<Option<Vec<_>>>())
                    .collect();
                for kc in (min..=max).map(Keycode::new) {
                    let levels = keymap.num_levels_for_key(kc, layout);
                    if !(0..levels).any(|l| keymap.key_get_syms_by_level(kc, layout, l).iter().any(|s| s.raw() == keysym)) {
                        continue;
                    }
                    for mods in &combos {
                        let mut state = xkb::State::new(keymap);
                        state.update_mask(0, latched, locked, 0, 0, layout);
                        for m in mods {
                            state.update_key(*m, xkb::KeyDirection::Down);
                        }
                        if state.key_get_one_sym(kc).raw() == keysym {
                            return Some((kc, mods.clone(), (layout != active).then_some(Layout(layout))));
                        }
                    }
                }
            }
            None
        })
    }

    /// Make `layout` the active one; the one it replaces comes back.
    pub fn swap_layout(&mut self, desk: DeskId, layout: Layout) -> Layout {
        let keyboard = self.desk(desk).seat.get_keyboard().unwrap();
        keyboard.with_xkb_state(self, |mut ctx| {
            let was = ctx.xkb().lock().unwrap().active_layout();
            ctx.set_layout(layout);
            was
        })
    }

    /// `InputEvent::Keysym`: `Ok(false)` = no key makes it. `bindings` =
    /// the person's path (the root grant), otherwise an agent's, refused on
    /// protected surfaces and the lock like any driven key.
    pub fn drive_keysym(&mut self, desk: DeskId, keysym: u32, pressed: bool, bindings: bool, time: u32) -> Result<bool, Refused> {
        // #EDE-136: `ipc_input` refuses the bindings on any other desk.
        debug_assert!(!bindings || desk == DeskId::PERSON, "the bindings are the person's desk alone");
        // A Unicode keysym (`0x10020ac`) is on a key by its legacy one
        // (`EuroSign`) when it has one.
        let legacy = xkb::utf32_to_keysym(xkb::keysym_to_utf32(Keysym::new(keysym))).raw();
        let found = self.key_for_keysym(desk, keysym).or_else(|| (legacy != 0 && legacy != keysym).then(|| self.key_for_keysym(desk, legacy)).flatten());
        let Some((key, mods, layout)) = found else { return self.inject_keysym(desk, keysym, pressed, bindings, time) };
        let send = |ede: &mut Ede, keycode: Keycode, state: KeyState| -> Result<(), Refused> {
            if bindings {
                ede.arm.driven = true;
                ede.keyboard_key(keycode, state, time);
                ede.arm.driven = false;
                Ok(())
            } else {
                ede.drive_key(desk, keycode, state, time, false)
            }
        };
        if pressed {
            let down = self.desk(desk).seat.get_keyboard().unwrap().pressed_keys();
            let added: Vec<Keycode> = mods.into_iter().filter(|m| !down.contains(m)).collect();
            // Another layout's key: that layout for the length of the stroke.
            let restore = layout.map(|layout| self.swap_layout(desk, layout));
            let sent = added.iter().chain([&key]).try_for_each(|k| send(self, *k, KeyState::Pressed));
            if let Err(refused) = sent {
                if let Some(layout) = restore {
                    self.swap_layout(desk, layout);
                }
                return Err(refused);
            }
            // The key is down already (another connection types the same
            // character): what its first press added is still to be let go.
            let mods = &mut self.desk_mut(desk).keysyms.mods;
            let (mut held, mut before) = (Vec::new(), None);
            if let Some(i) = mods.iter().position(|(k, _, _)| *k == key) {
                (_, held, before) = mods.remove(i);
            }
            held.extend(added);
            mods.push((key, held, before.or(restore)));
        } else {
            send(self, key, KeyState::Released)?;
            let at = self.desk_mut(desk).keysyms.mods.iter().position(|(k, _, _)| *k == key);
            let (_, added, restore) = at.map(|i| self.desk_mut(desk).keysyms.mods.remove(i)).unwrap_or((key, Vec::new(), None));
            if let Some(layout) = restore {
                self.swap_layout(desk, layout);
            }
            for m in added.iter().rev() {
                send(self, *m, KeyState::Released)?;
            }
        }
        Ok(true)
    }

    /// A keysym no key makes: tapped on its press through a throwaway
    /// keymap for the focused client (see the module). The agent's is
    /// refused on the lock and protected surfaces like any driven key; the
    /// person's (`bindings`) stops while their input is held.
    fn inject_keysym(&mut self, desk: DeskId, keysym: u32, pressed: bool, bindings: bool, time: u32) -> Result<bool, Refused> {
        let name = xkb::keysym_get_name(Keysym::new(keysym));
        // xkb names an unknown keysym by its number (`0x…`): not a character.
        let unknown = name.starts_with("0x") && xkb::keysym_to_utf32(Keysym::new(keysym)) == 0;
        if keysym == 0 || unknown || name.is_empty() || name == "NoSymbol" {
            return Ok(false);
        }
        if !pressed {
            return Ok(true);
        }
        if bindings {
            self.note_activity();
            if self.person_input_held() {
                return Ok(true);
            }
        } else if self.desk_locked(desk) {
            return Err(Refused::Locked);
        } else if self.keyboard_focus_protected(desk) {
            return Err(Refused::Protected);
        }
        let Some(keyboard) = self.try_desk(desk).and_then(|d| d.seat.get_keyboard()) else { return Ok(false) };
        let Some(client) = keyboard.current_focus().and_then(|surface| surface.client()) else { return Ok(true) };
        // The keysym on keycode 9 (evdev 1), nothing else.
        let text = format!(
            "xkb_keymap {{\n\
             xkb_keycodes \"ede\" {{ minimum = 8; maximum = 255; <K9> = 9; }};\n\
             xkb_types \"ede\" {{ include \"complete\" }};\n\
             xkb_compatibility \"ede\" {{ include \"complete\" }};\n\
             xkb_symbols \"ede\" {{ key <K9> {{ [ {name} ] }}; }};\n\
             }};\n"
        );
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let Some(keymap) = xkb::Keymap::new_from_string(&context, text, xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS) else { return Ok(false) };
        let (throwaway, seat_keymap, mods) = (KeymapFile::new(&keymap), keyboard.keymap_file(), keyboard.modifier_state().serialized);
        let send = |kbd: &wl_keyboard::WlKeyboard, file: &KeymapFile| {
            if let Err(error) = file.with_fd(kbd.version() >= 7, |fd, size| kbd.keymap(wl_keyboard::KeymapFormat::XkbV1, fd, size as u32)) {
                tracing::warn!(?error, "a keymap did not reach the focused client");
            }
        };
        for kbd in keyboard.client_keyboards(&client) {
            send(&kbd, &throwaway);
            kbd.modifiers(SERIAL_COUNTER.next_serial().into(), 0, 0, 0, 0);
            kbd.key(SERIAL_COUNTER.next_serial().into(), time, 1, wl_keyboard::KeyState::Pressed);
            kbd.key(SERIAL_COUNTER.next_serial().into(), time, 1, wl_keyboard::KeyState::Released);
            send(&kbd, &seat_keymap);
            kbd.modifiers(SERIAL_COUNTER.next_serial().into(), mods.depressed, mods.latched, mods.locked, mods.layout_effective);
        }
        if desk != DeskId::PERSON {
            self.space_active(desk);
        }
        Ok(true)
    }
}
