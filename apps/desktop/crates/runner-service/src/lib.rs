//! The runner's Windows service (#EXP-2808): the launcher's rules
//! ([`Keeper`]) and, on Windows, what stands in for SIGTERM, `waitpid` and
//! the terminal's echo switch ([`win`]).

use std::time::Duration;

/// The launcher, beside `exponential.exe`.
pub const EXE: &str = "exponential-service.exe";
/// #EXP-2939: `exp-desktop.exe __service <log file> …` is the launcher too.
pub const SERVICE_ARG: &str = "__service";
/// What the daemon gets from its launcher: it may exit with
/// [`EXIT_RESTART`] to be started again ([`supervised`]).
pub const SUPERVISED_FLAG: &str = "--supervised";
/// `runner_core::backends::EXIT_RESTART`.
pub const EXIT_RESTART: i32 = 75;

const BACKOFF: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(5 * 60);
const HEALTHY_RUN: Duration = Duration::from_secs(10 * 60);

/// Whether the process with these arguments (without its own name) is started
/// again when it exits with [`EXIT_RESTART`]: by the launcher, or a backend's
/// worker by its host.
pub fn supervised(args: &[String]) -> bool {
    args.first().is_some_and(|command| command == "daemon")
        && args.iter().any(|arg| arg == SUPERVISED_FLAG || arg == "--backend")
}

/// What the launcher does once the daemon ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// A clean end (`exponential daemon uninstall`): the launcher goes too.
    Stop,
    StartIn(Duration),
}

/// The launcher's memory: failures in a row.
#[derive(Default)]
pub struct Keeper {
    failures: u32,
}

impl Keeper {
    /// `status` = the daemon's exit code (`None` = it never started), `ran`
    /// = for how long it did.
    pub fn ended(&mut self, status: Option<i32>, ran: Duration) -> Next {
        match status {
            Some(0) => Next::Stop,
            Some(EXIT_RESTART) => {
                self.failures = 0;
                Next::StartIn(Duration::ZERO)
            }
            _ => {
                if ran >= HEALTHY_RUN {
                    self.failures = 0;
                }
                let wait = BACKOFF.saturating_mul(1 << self.failures.min(8)).min(BACKOFF_MAX);
                self.failures += 1;
                Next::StartIn(wait)
            }
        }
    }
}

#[cfg(windows)]
pub mod win;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launcher_restarts_what_failed_and_lets_a_clean_end_be() {
        let mut keeper = Keeper::default();
        let secs = Duration::from_secs;
        assert_eq!(keeper.ended(Some(1), secs(1)), Next::StartIn(secs(5)));
        assert_eq!(keeper.ended(None, secs(0)), Next::StartIn(secs(10)));
        for _ in 0..40 {
            keeper.ended(Some(-1), secs(1));
        }
        assert_eq!(keeper.ended(Some(1), secs(1)), Next::StartIn(BACKOFF_MAX));
        assert_eq!(keeper.ended(Some(1), HEALTHY_RUN), Next::StartIn(secs(5)));
        assert_eq!(keeper.ended(Some(EXIT_RESTART), secs(1)), Next::StartIn(secs(0)));
        assert_eq!(keeper.ended(Some(1), secs(1)), Next::StartIn(secs(5)));
        assert_eq!(keeper.ended(Some(0), secs(1)), Next::Stop);
    }

    #[test]
    fn only_a_daemon_under_a_launcher_or_a_host_is_supervised() {
        let args = |line: &str| line.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert!(supervised(&args("daemon --supervised")));
        assert!(supervised(&args("daemon --backend arc")));
        assert!(!supervised(&args("daemon --foreground")));
        assert!(!supervised(&args("run --backend arc")));
    }
}
