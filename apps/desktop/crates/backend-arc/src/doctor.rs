//! `arcd doctor` and `arcd caps`: what this machine can do as an ARC
//! endpoint, and what is missing.

use std::path::Path;

use device_registry::{Caps, DeviceKind, Status};
use eagent::agent::CodingAgent;
use runner_core::backends::Entry;

use crate::accounts::{self, Choice};
use crate::agent::ready;
use crate::kind::Settings;

/// One doctor row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    /// `None` = unknown (could not tell).
    pub ok: Option<bool>,
    pub detail: String,
}

impl Check {
    fn new(name: impl Into<String>, ok: Option<bool>, detail: impl Into<String>) -> Self {
        Check {
            name: name.into(),
            ok,
            detail: detail.into(),
        }
    }

    pub fn line(&self) -> String {
        let mark = match self.ok {
            Some(true) => "ok  ",
            Some(false) => "FAIL",
            None => "??  ",
        };
        format!("{mark} {:<12} {}", self.name, self.detail)
    }
}

/// The agent CLI's state, on the login a run would spend now.
pub fn agent_check(choice: &Choice) -> Check {
    let name = choice.agent.id();
    let store = accounts::machine_store();
    let (ok, account) = ready(choice, store.as_ref());
    let login = account
        .and_then(|id| {
            store?
                .usage(choice.agent)
                .into_iter()
                .find(|login| login.profile_id == id)
        })
        .map(|login| format!(" as {}", login.name))
        .unwrap_or_default();
    match ok {
        Some(true) => Check::new("agent", Some(true), format!("{name}: installed and signed in{login}")),
        Some(false) => Check::new(
            "agent",
            Some(false),
            format!("{name}: not installed or not signed in (run `{name}` once and sign in)"),
        ),
        None => Check::new("agent", None, format!("{name}: could not tell whether it is signed in")),
    }
}

/// The rows of one ARC backend.
pub fn backend(entry: &Entry, data_dir: &Path, speech_built: bool, now: u64) -> Vec<Check> {
    let mut out = Vec::new();
    let s = match Settings::of(entry, data_dir) {
        Ok(s) => s,
        Err(e) => return vec![Check::new("config", Some(false), e)],
    };
    match s.store.load() {
        Err(e) => out.push(Check::new(
            "pairing",
            Some(false),
            format!("{e} (pair again: `arcd pair`)"),
        )),
        Ok(p) => {
            let caps_ok = p.cert.caps.contains(Caps::RUNNER) && p.cert.is_live(now);
            out.push(Check::new(
                "pairing",
                Some(caps_ok),
                format!(
                    "runner `{}` of user {}…, caps {}{}",
                    p.cert.name,
                    &crate::session::hex(&p.cert.user.0)[..8],
                    p.cert.caps.names().join(","),
                    if p.cert.is_live(now) { "" } else { " (expired)" }
                ),
            ));
            let entries = p.registry.devices(now);
            let current = |k: DeviceKind| {
                entries
                    .iter()
                    .filter(|e| e.cert.kind == k && e.status == Status::Current)
                    .count()
            };
            let revoked =
                p.registry.certs().any(|c| c.device == p.cert.device) && p.registry.is_revoked(&p.cert.device);
            out.push(Check::new(
                "devices",
                Some(!revoked && current(DeviceKind::Phone) > 0),
                format!(
                    "{} phone(s), {} ARC(s){}",
                    current(DeviceKind::Phone),
                    current(DeviceKind::Remote),
                    if revoked { "; THIS RUNNER IS REVOKED" } else { "" }
                ),
            ));
        }
    }
    if let Ok(info) = crate::answers::info(entry, data_dir) {
        let (ok, detail) = crate::answers::describe(&info);
        out.push(Check::new("answers", ok, detail));
    }
    out.push(agent_check(&Choice::load(&s.store.file(accounts::FILE), s.agent)));
    out.push(match (s.speech, speech_built) {
        (false, _) => Check::new("speech", Some(true), "off (replies are text on the ARC)"),
        (true, false) => Check::new(
            "speech",
            Some(false),
            "this build has no speech worker (replies are text)",
        ),
        (true, true) => Check::new(
            "speech",
            None,
            format!(
                "etalk worker ({}), {}",
                s.language,
                speech_models(data_dir, s.store.dir(), now)
            ),
        ),
    });
    out
}

/// Whether speech works here: its models are on disk, or still come.
pub fn voice(dir: &Path, store: &Path, now: u64) -> crate::answers::Voice {
    use crate::answers::Voice;
    if let Some((got, total)) = download(store, now) {
        return Voice::Loading((total > 0).then(|| (got.saturating_mul(100) / total).min(100) as u8));
    }
    let files = models(dir);
    let is = |end: &str| files.iter().any(|(name, _)| name.ends_with(end));
    if is(".gguf") && !is(".part") {
        Voice::Ready
    } else {
        Voice::Loading(None)
    }
}

/// The running download, as the daemon reports it in `store`: bytes so far
/// and in all (0 = unknown).
fn download(store: &Path, now: u64) -> Option<(u64, u64)> {
    std::fs::read_to_string(store.join(crate::speech::DOWNLOAD_FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .filter(|v| now.saturating_sub(v["at"].as_u64().unwrap_or(0)) < 30)
        .map(|v| (v["received"].as_u64().unwrap_or(0), v["total"].as_u64().unwrap_or(0)))
}

/// The speech models' files in the machine's `dir`, with their size.
fn models(dir: &Path) -> Vec<(String, u64)> {
    std::fs::read_dir(dir.join("talk").join("models"))
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| Some((e.file_name().into_string().ok()?, e.metadata().ok()?.len())))
                .filter(|(n, _)| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default()
}

/// Where the speech models in the machine's `dir` stand: downloading (with
/// the progress the daemon reports in `store`), incomplete, on disk, or not
/// fetched yet.
pub fn speech_models(dir: &Path, store: &Path, now: u64) -> String {
    const MB: u64 = 1_000_000;
    if let Some((got, total)) = download(store, now) {
        return if total > 0 {
            format!(
                "downloading models: {}% ({} of {} MB); voice turns work once it is done",
                got * 100 / total,
                got / MB,
                total / MB
            )
        } else {
            format!(
                "downloading models: {} MB so far; voice turns work once it is done",
                got / MB
            )
        };
    }
    let files = models(dir);
    let partial: Vec<&(String, u64)> = files.iter().filter(|(n, _)| n.ends_with(".part")).collect();
    if let Some((name, len)) = partial.first() {
        return format!(
            "models incomplete: {} at {} MB (the download goes on while the daemon runs)",
            name.trim_end_matches(".part"),
            len / MB
        );
    }
    let models: u64 = files.iter().filter(|(n, _)| n.ends_with(".gguf")).map(|(_, l)| l).sum();
    if models > 0 {
        format!("models on disk ({} MB)", models / MB)
    } else {
        "models download on first use".into()
    }
}

/// `arcd caps`: what this build and machine offer.
pub fn caps(speech_built: bool) -> Vec<&'static str> {
    let mut caps = vec!["runner", "voice-text", "show", "tasks", "ci"];
    if speech_built {
        caps.push("voice");
    }
    let store = accounts::machine_store();
    for agent in CodingAgent::ALL {
        let choice = Choice {
            agent,
            account: None,
            model: None,
        };
        if ready(&choice, store.as_ref()).0 == Some(true) {
            caps.push(agent.id());
        }
    }
    caps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_models_reports_the_download() {
        let dir = std::env::temp_dir().join(format!("arcd-doctor-{}", std::process::id()));
        let models = dir.join("talk").join("models");
        std::fs::create_dir_all(&models).unwrap();
        assert_eq!(speech_models(&dir, &dir, 100), "models download on first use");
        use crate::answers::Voice;
        assert_eq!(voice(&dir, &dir, 100), Voice::Loading(None));
        std::fs::write(models.join("stt.gguf.part"), vec![0u8; 3_000_000]).unwrap();
        assert_eq!(
            speech_models(&dir, &dir, 100),
            "models incomplete: stt.gguf at 3 MB (the download goes on while the daemon runs)"
        );
        std::fs::write(
            dir.join(crate::speech::DOWNLOAD_FILE),
            r#"{"received": 337000000, "total": 674000000, "at": 100}"#,
        )
        .unwrap();
        assert_eq!(
            speech_models(&dir, &dir, 110),
            "downloading models: 50% (337 of 674 MB); voice turns work once it is done"
        );
        assert_eq!(voice(&dir, &dir, 110), Voice::Loading(Some(50)));
        // A stale report (the daemon stopped) is not a download.
        assert!(speech_models(&dir, &dir, 200).starts_with("models incomplete"));
        std::fs::remove_file(models.join("stt.gguf.part")).unwrap();
        std::fs::write(models.join("stt.gguf"), vec![0u8; 2_000_000]).unwrap();
        assert_eq!(speech_models(&dir, &dir, 200), "models on disk (2 MB)");
        assert_eq!(voice(&dir, &dir, 200), Voice::Ready);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
