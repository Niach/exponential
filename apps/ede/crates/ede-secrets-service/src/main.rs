//! `exponential-secrets serve`: started by the compositor as its helper,
//! never by hand and never by a unit (see the crate docs for the chain).
//! Off unless `[secrets] enabled = true` in `compositor.toml`: then the
//! compositor does not start it, and started anyway it ends at once and
//! touches no file.

use std::process::ExitCode;

use ede_secrets_service::{
    channel, harden,
    paths::Paths,
    prompter::NoPrompter,
    service::{Options, Service},
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("serve") || args.len() != 1 {
        eprintln!("usage: exponential-secrets serve   (started by the compositor, never by hand)");
        return ExitCode::from(2);
    }
    if let Err(e) = harden::process() {
        eprintln!("exponential-secrets: hardening failed ({e}); not starting");
        return ExitCode::FAILURE;
    }
    // Logs go to stderr (the journal, through the compositor); no reports
    // are sent. The filter is fixed here, never read from the environment.
    tracing_subscriber::fmt().with_writer(std::io::stderr).with_env_filter(tracing_subscriber::EnvFilter::new("info")).init();
    let paths = Paths::from_env();
    if !paths.enabled() {
        eprintln!("exponential-secrets: off ([secrets] enabled = true in compositor.toml turns it on)");
        return ExitCode::SUCCESS;
    }
    // The parent, held from here until its `helper_hello` answered.
    let parent = match channel::Parent::take() {
        Ok(parent) => parent,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::from(2);
        }
    };
    // Both descriptors, each made by the parent (the compositor), or nothing.
    let taken = |variable: &str, what: &str| match channel::take(variable) {
        Some(Ok(fd)) => match channel::check_peer_is(&fd, parent.pid) {
            Ok(()) => Ok(fd),
            Err(e) => Err(format!("refused its {what}: {e}")),
        },
        Some(Err(e)) => Err(format!("its {what}: {e}")),
        None => Err(format!("no {what}: the compositor starts it, never a person or a unit")),
    };
    let (control, intake) = match (taken(ede_protocol::CONTROL_FD_ENV, "control channel"), taken(channel::LINK_FD_ENV, "link intake")) {
        (Ok(control), Ok(intake)) => (control, intake),
        (Err(e), _) | (_, Err(e)) => {
            tracing::error!("{e}");
            return ExitCode::from(2);
        }
    };
    // The parent must be the compositor, not a process that made plausible
    // descriptors: the compositor answers `helper_hello` only on the channel
    // it started one of its helpers with, naming the helper and its pid.
    // Nothing under the state folder is touched before this answer. What
    // this proves and what it does not: the crate docs ("The chain").
    let control = match ede_protocol::Client::from_fd(control).and_then(|mut client| client.helper_hello().map(|answer| (client, answer))) {
        Ok((client, (name, pid))) if name == channel::HELPER && pid == std::process::id() => client,
        Ok((_, (name, pid))) => {
            tracing::error!("the control channel answered as helper {name:?} (pid {pid}), not this one: not started by the compositor");
            return ExitCode::from(2);
        }
        Err(e) => {
            tracing::error!("the control channel did not prove the compositor started it: {e}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = parent.still() {
        tracing::error!("{e} after it answered: not starting");
        return ExitCode::from(2);
    }
    // #EDE-316: no sealed prompt yet: merges and confirmations answer "prompt not available".
    let service = match Service::open(Options { paths, prompter: NoPrompter::seat(), cli: None, associations: None }) {
        Ok(service) => service,
        Err(e) => {
            tracing::error!("the state folder: {e}");
            return ExitCode::FAILURE;
        }
    };
    // The control channel is held for the sealed prompt alone (#253); until
    // then nothing is sent on it.
    let _control = control;
    match channel::serve_links(&intake, &service) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("the link intake: {e}");
            ExitCode::FAILURE
        }
    }
}
