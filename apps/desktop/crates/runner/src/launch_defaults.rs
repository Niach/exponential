//! EXP-481: the launch defaults' two-way convergence, for both hosts: the
//! devices row's `launch_defaults` is canonical (settings.json converges),
//! local saves push up CAS-guarded on the row's stamp, and an offline push
//! queues on the marker's dirty flag for the next beat. The daemon's beat
//! and the desktop's (`ui::device_sync`) both reconcile through here.

use std::path::Path;

/// Where one device's defaults live: its row and its settings file.
pub struct Defaults<'a> {
    pub trpc: &'a api::TrpcClient,
    pub device_id: &'a str,
    pub settings_path: &'a Path,
}

/// Reconcile against an OBSERVED server copy (`server_defaults` with its
/// `server_stamp`; `server_has_defaults` = the row holds a copy, whether
/// or not this beat carried it). `true` = settings.json changed.
pub fn reconcile(
    at: &Defaults<'_>,
    server_defaults: Option<&serde_json::Value>,
    server_stamp: Option<&str>,
    server_has_defaults: bool,
) -> bool {
    let settings = coding::Settings::load(at.settings_path);
    let fingerprint = coding::defaults_fingerprint(&settings);
    let marker = coding::read_marker(at.settings_path, at.device_id);
    match coding::reconcile(&marker, &fingerprint, server_stamp, server_has_defaults) {
        coding::ReconcileAction::Noop => false,
        coding::ReconcileAction::ApplyServer => match server_defaults {
            Some(value) => apply_server(at, value, server_stamp),
            // The stamp moved but no copy rode along (row recreated with a
            // NULL column) — seed it back with a CAS-guarded push.
            None => push(at, &settings, &marker),
        },
        coding::ReconcileAction::PushLocal => push(at, &settings, &marker),
    }
}

/// No fresh server copy this beat — the stamps matched, so reconcile purely
/// against local state (dirty retry, hand-edit drift, first-ever seed).
/// `ApplyServer` is unreachable: the observed stamp IS the marker's.
pub fn reconcile_local(at: &Defaults<'_>) -> bool {
    let settings = coding::Settings::load(at.settings_path);
    let fingerprint = coding::defaults_fingerprint(&settings);
    let marker = coding::read_marker(at.settings_path, at.device_id);
    match coding::reconcile(&marker, &fingerprint, marker.synced_at.as_deref(), marker.synced_at.is_some()) {
        coding::ReconcileAction::PushLocal => push(at, &settings, &marker),
        _ => false,
    }
}

/// Apply the server's copy to settings.json. `true` = it changed.
pub fn apply_server(at: &Defaults<'_>, value: &serde_json::Value, stamp: Option<&str>) -> bool {
    let patch: coding::DefaultsPatch = match serde_json::from_value(value.clone()) {
        Ok(patch) => patch,
        Err(err) => {
            log::warn!("launch defaults: unparsable server copy ignored: {err}");
            return false;
        }
    };
    let mut settings = coding::Settings::load(at.settings_path);
    let changed = coding::apply_defaults_patch(&mut settings, &patch);
    if changed {
        if let Err(err) = settings.save(at.settings_path) {
            log::warn!("launch defaults: save failed: {err}");
            return false;
        }
        log::info!("launch defaults: applied the server copy");
    }
    // Clamped/invalid fields are deliberately NOT pushed back (ping-pong);
    // recording the stamp stops a re-apply loop either way. #FEED-161
    // UPGRADE: a Work screen pick the row never carried queues a push.
    let marker = coding::SyncMarker {
        synced_at: stamp.map(str::to_string),
        dirty: coding::display_push_pending(&settings),
        hash: Some(coding::defaults_fingerprint(&settings)),
    };
    if let Err(err) = coding::write_marker(at.settings_path, at.device_id, &marker) {
        log::debug!("launch defaults: marker write failed: {err}");
    }
    changed
}

/// Push the local defaults up. `true` = settings.json changed (only the
/// conflict arm can: an adopted server copy).
pub fn push(at: &Defaults<'_>, settings: &coding::Settings, marker: &coding::SyncMarker) -> bool {
    // #EXP-2161: a space's defaults are the host's and the member's, not its own.
    if api::member_spaces::active() {
        return false;
    }
    // #EXP-2805 (c): the fingerprint first, so a confirmation landing while
    // the push runs is a change the next reconcile pushes (never a marker
    // naming a value the server does not hold).
    let fingerprint = coding::defaults_fingerprint(settings);
    // #EXP-2805 (c): the switch as it works here; undecidable = wait a beat.
    let Some(wire) = coding::local_defaults_wire(settings) else {
        let queued = coding::SyncMarker { dirty: true, hash: marker.hash.clone(), synced_at: marker.synced_at.clone() };
        let _ = coding::write_marker(at.settings_path, at.device_id, &queued);
        return false;
    };
    let wire = serde_json::to_value(wire).expect("defaults serialize cannot fail");
    let expected = api::devices::ExpectedStamp::Expect(marker.synced_at.as_deref());
    match api::devices::set_launch_defaults(at.trpc, at.device_id, &wire, expected) {
        Ok(result) if result.conflict => {
            // Server wins the offline-concurrent race — adopt its copy.
            log::info!("launch defaults: push conflicted — adopting the server copy");
            match result.launch_defaults.as_ref() {
                Some(value) => apply_server(at, value, result.launch_defaults_updated_at.as_deref()),
                None => false,
            }
        }
        Ok(result) => {
            let marker = coding::SyncMarker {
                synced_at: result.launch_defaults_updated_at,
                dirty: false,
                hash: Some(fingerprint),
            };
            if let Err(err) = coding::write_marker(at.settings_path, at.device_id, &marker) {
                log::debug!("launch defaults: marker write failed: {err}");
            }
            // #FEED-161: the row carries this device's Work screen now.
            if let Err(err) = coding::mark_display_pushed(at.settings_path) {
                log::debug!("launch defaults: pushed-flag save failed: {err}");
            }
            false
        }
        Err(err) => {
            // Offline / transport error: queue the retry (the next beat's
            // local reconcile picks the dirty flag up).
            log::debug!("launch defaults: push failed ({err}) — queued");
            let queued = coding::SyncMarker {
                dirty: true,
                hash: marker.hash.clone(),
                synced_at: marker.synced_at.clone(),
            };
            let _ = coding::write_marker(at.settings_path, at.device_id, &queued);
            false
        }
    }
}
