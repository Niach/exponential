//! EXP-746 (D9): the caps a device advertises — ONE list for both hosts,
//! owned by [`coding::doctor::DEVICE_CAPS`] + [`coding::doctor::RUN_CAPS`]
//! plus what the host itself serves ([`Host`]). They used to be
//! hand-synced copies in the daemon and the desktop, and a one-sided edit
//! silently made one host un-targetable for the new feature.

/// What a host serves beyond the shared list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// #EXP-1628: it answers the web Update click (`update_check`), so
    /// "nothing installable" is an error toast, not a silent clear. The CLI
    /// daemon only: the desktop app updates through its own updater.
    pub update_check: bool,
    /// #EXP-1617: it runs `ci_job` commands, and #EXP-1616 / #EXP-2304
    /// eCode's git jobs (`ecode_job`).
    pub ci_runner: bool,
    /// #EXP-1617 (Q6): it also serves GitHub Actions for opted-in repos.
    pub actions_runner: bool,
    /// #EXP-2919: the desktop app is on this computer too ([`crate::computer`]).
    pub desktop_app: bool,
}

impl Host {
    /// The CLI daemon: the update click, the CI runner (the server
    /// dispatches only to a device whose owner enabled it), and Actions
    /// where a runner release exists for this machine.
    pub fn daemon() -> Self {
        Self {
            desktop_app: false,
            update_check: true,
            ci_runner: true,
            actions_runner: crate::actions_runner::platform_asset().is_some(),
        }
    }
}

/// #EXP-1628: the cap of a host that answers the web Update click.
pub const UPDATE_CHECK_CAP: &str = "update-check";

/// The caps this process advertises now ([`device_caps_with`] by whether
/// it has a key holder).
pub fn device_caps(advertised: &coding::AgentAdvertisement, host: Host) -> Vec<String> {
    device_caps_with(advertised, coding::sealing::service().is_some(), host)
}

/// [`device_caps`] by whether this process has a key holder NOW. #EXP-1941:
/// `call-seal` is advertised only while it has one: a host without one would
/// end every sealing call `no_key`, and a cap that outlived its holder would
/// make a sealing caller ring for 20 s and read `dropped`. The cap reaches
/// the server only inside `devices.register`, so a change of this list is a
/// register trigger.
pub fn device_caps_with(advertised: &coding::AgentAdvertisement, key_holder: bool, host: Host) -> Vec<String> {
    let mut caps = coding::device_caps(advertised);
    if key_holder {
        caps.push(etalk::call::VOICE_CALL.seal.cap.clone());
    }
    if host.update_check {
        caps.push(UPDATE_CHECK_CAP.to_string());
    }
    // #FEED-295: it sends and receives files between its owner's machines.
    caps.push(steer::file_transfer::CAP.to_string());
    if host.ci_runner {
        caps.push(ci_runner::ECODE_JOBS_CAP.to_string());
        caps.push(ci_runner::CI_RUNNER_CAP.to_string());
    }
    if host.actions_runner {
        caps.push(crate::actions_runner::ACTIONS_RUNNER_CAP.to_string());
    }
    if host.desktop_app {
        caps.push(crate::computer::DESKTOP_APP_CAP.to_string());
    }
    // #FEED-244: it paints app screens (`app_screenshot`) when a renderer
    // is here or released for this machine.
    if updater::app_shot::capable() {
        caps.push(updater::app_shot::CAP.to_string());
    }
    caps
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runner serves eCode's jobs wherever it serves CI jobs, and only a
    /// host that answers the update click says so.
    #[test]
    fn a_host_advertises_what_it_serves() {
        let advert = coding::AgentAdvertisement::default();
        let desktop = device_caps_with(&advert, false, Host { ci_runner: true, ..Host::default() });
        assert!(desktop.contains(&ci_runner::CI_RUNNER_CAP.to_string()));
        assert!(desktop.contains(&ci_runner::ECODE_JOBS_CAP.to_string()));
        assert!(!desktop.contains(&UPDATE_CHECK_CAP.to_string()));
        let bare = device_caps_with(&advert, false, Host::default());
        assert!(!bare.contains(&ci_runner::CI_RUNNER_CAP.to_string()));
        assert!(!bare.contains(&ci_runner::ECODE_JOBS_CAP.to_string()));
        let daemon = device_caps_with(&advert, false, Host::daemon());
        assert!(daemon.contains(&UPDATE_CHECK_CAP.to_string()));
        let app = crate::computer::DESKTOP_APP_CAP.to_string();
        assert!(!daemon.contains(&app));
        assert!(device_caps_with(&advert, false, Host { desktop_app: true, ..Host::daemon() }).contains(&app));
    }
}
