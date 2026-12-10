//! The process's open-file limit (ERR-48).
//!
//! macOS starts a GUI app at a soft `RLIMIT_NOFILE` of 256, Linux at 1024.
//! The app holds a descriptor budget per coding session (its journal, claim
//! lock, the agent's pipes, its MCP loopback sockets) on top of sync, the
//! stores and the GPU, so a busy Mac ran out (EMFILE) and every new socket,
//! file and HTTP client failed. [`raise`] lifts the soft limit to the hard
//! one, capped at [`CAP`], once at start, as most apps on macOS do.

/// The highest soft limit [`raise`] asks for. macOS refuses a soft limit
/// above `kern.maxfilesperproc` (`OPEN_MAX` = 10240 is the value it always
/// accepts) even when the hard limit says `RLIM_INFINITY`.
pub const CAP: u64 = 10_240;

/// What [`raise`] did: the soft limit before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raised {
    pub from: u64,
    pub to: u64,
}

/// The soft limit [`raise`] targets for a `soft`/`hard` pair: the hard limit
/// capped at [`CAP`], never below the current soft limit.
pub fn target(soft: u64, hard: u64) -> u64 {
    soft.max(hard.min(CAP))
}

/// The current soft and hard `RLIMIT_NOFILE`.
#[cfg(unix)]
pub fn current() -> std::io::Result<(u64, u64)> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: a plain syscall filling the struct we own.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((limit.rlim_cur as u64, limit.rlim_max as u64))
}

/// Raise the soft `RLIMIT_NOFILE` to [`target`]. Call once, first thing in
/// `main`. Children inherit the raised limit.
#[cfg(unix)]
pub fn raise() -> std::io::Result<Raised> {
    let (soft, hard) = current()?;
    let to = target(soft, hard);
    if to > soft {
        let limit = libc::rlimit { rlim_cur: to as libc::rlim_t, rlim_max: hard as libc::rlim_t };
        // SAFETY: as above; only the soft half changes.
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(Raised { from: soft, to })
}

/// [`raise`], logged: the outcome goes into the log either way, never fatal.
pub fn raise_and_log() {
    #[cfg(unix)]
    match raise() {
        Ok(Raised { from, to }) if to > from => log::info!("[fd-limit] RLIMIT_NOFILE soft {from} -> {to}"),
        Ok(Raised { from, .. }) => log::info!("[fd-limit] RLIMIT_NOFILE soft stays {from}"),
        Err(err) => log::warn!("[fd-limit] could not raise RLIMIT_NOFILE: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_takes_the_hard_limit_up_to_the_cap() {
        // macOS: soft 256, hard unlimited.
        assert_eq!(target(256, u64::MAX), CAP);
        // Linux desktop: 1024 / 524288.
        assert_eq!(target(1024, 524_288), CAP);
        // A low hard limit is the ceiling.
        assert_eq!(target(256, 4096), 4096);
        // Never lowers what the person already set.
        assert_eq!(target(65_536, 1_048_576), 65_536);
        assert_eq!(target(256, 256), 256);
    }
}
