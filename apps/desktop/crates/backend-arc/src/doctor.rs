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
        (true, true) if deaf(s.store.dir()).is_some() => Check::new(
            "speech",
            Some(false),
            format!(
                "this computer can't hear: {} (it keeps trying)",
                deaf(s.store.dir()).unwrap_or_default()
            ),
        ),
        (true, true) => Check::new(
            "speech",
            None,
            format!(
                "etalk worker ({}), {}{}",
                s.language,
                speech_models(data_dir, s.store.dir(), now),
                unspoken(s.store.dir()).map(|why| format!("; the last answer wasn't spoken to its end: {why}")).unwrap_or_default()
            ),
        ),
    });
    out
}

/// Why this computer can't hear, as the daemon found out; `None` = it can,
/// or may soon.
pub fn deaf(store: &Path) -> Option<String> {
    why(store, crate::speech::DEAF_FILE)
}

/// Why the last answer was only text, or broke off.
fn unspoken(store: &Path) -> Option<String> {
    why(store, crate::speech::UNSPOKEN_FILE)
}

fn why(store: &Path, file: &str) -> Option<String> {
    let told = std::fs::read_to_string(store.join(file)).ok()?;
    let why = serde_json::from_str::<serde_json::Value>(&told).ok()?;
    Some(why["why"].as_str().unwrap_or_default().to_string())
}

/// Ask the daemon to try again what made this computer deaf.
pub fn hear_again(store: &Path) {
    let _ = std::fs::remove_file(store.join(crate::speech::DEAF_FILE));
}

/// Whether speech works here: what it needs is on disk, still comes, or
/// can't be had.
pub fn voice(dir: &Path, store: &Path, now: u64) -> crate::answers::Voice {
    voice_of(store, now, || etalk_crispasr::hearing_on_disk(dir))
}

/// What the answers' own voice still needs, on a computer that hears.
pub fn speaks(dir: &Path, store: &Path, now: u64) -> crate::answers::Speaks {
    use crate::answers::Speaks;
    if let Some(missing) = deaf(store).and_then(|_| etalk_crispasr::windows_parts::missing()) {
        return Speaks::Needs(missing);
    }
    if let Some(need) = room(store) {
        return Speaks::NoRoom(need);
    }
    // Only once its download runs: without a suitable graphics card none does.
    match download(store, now) {
        Some((got, total)) if total > 0 && !etalk_crispasr::voice_on_disk(dir) => {
            Speaks::Coming { percent: (got.saturating_mul(100) / total).min(100) as u8, bytes: total }
        }
        _ => Speaks::Settled,
    }
}

/// The free space a download here waits for.
fn room(store: &Path) -> Option<String> {
    let told = std::fs::read_to_string(store.join(crate::speech::ROOM_FILE)).ok()?;
    Some(serde_json::from_str::<serde_json::Value>(&told).ok()?["need"].as_str()?.to_string())
}

fn voice_of(store: &Path, now: u64, on_disk: impl FnOnce() -> bool) -> crate::answers::Voice {
    use crate::answers::Voice;
    if deaf(store).is_some() {
        return Voice::Deaf;
    }
    // It hears while the voice of its answers still downloads.
    if on_disk() {
        return Voice::Ready;
    }
    let part = download(store, now).filter(|(_, total)| *total > 0);
    Voice::Loading(part.map(|(got, total)| (got.saturating_mul(100) / total).min(100) as u8))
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
    let then = if etalk_crispasr::hearing_on_disk(dir) {
        "it hears; answers are text until its voice is here"
    } else {
        "voice turns work once it is done"
    };
    if let Some((got, total)) = download(store, now) {
        return if total > 0 {
            format!(
                "downloading models: {}% ({} of {} MB); {then}",
                got * 100 / total,
                got / MB,
                total / MB
            )
        } else {
            format!(
                "downloading models: {} MB so far; {then}",
                got / MB
            )
        };
    }
    if let Some(need) = room(store) {
        return format!("models wait for {need} of free space");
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
        assert_eq!(voice_of(&dir, 100, || true), Voice::Ready);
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
        assert_eq!(voice_of(&dir, 110, || true), Voice::Ready, "only the answers' voice still comes");
        // A stale report (the daemon stopped) is not a download.
        assert!(speech_models(&dir, &dir, 200).starts_with("models incomplete"));
        std::fs::remove_file(models.join("stt.gguf.part")).unwrap();
        std::fs::write(models.join("stt.gguf"), vec![0u8; 2_000_000]).unwrap();
        assert_eq!(speech_models(&dir, &dir, 200), "models on disk (2 MB)");
        // The answers' voice alone doesn't hear.
        assert_eq!(voice(&dir, &dir, 200), Voice::Loading(None));
        use crate::answers::Speaks;
        assert_eq!(speaks(&dir, &dir, 110), Speaks::Coming { percent: 50, bytes: 674_000_000 });
        assert_eq!(speaks(&dir, &dir, 200), Speaks::Settled);
        std::fs::write(dir.join(crate::speech::ROOM_FILE), r#"{"need": "2.7 GB"}"#).unwrap();
        assert_eq!(speaks(&dir, &dir, 110), Speaks::NoRoom("2.7 GB".into()));
        assert_eq!(speech_models(&dir, &dir, 200), "models wait for 2.7 GB of free space");
        std::fs::remove_file(dir.join(crate::speech::ROOM_FILE)).unwrap();
        // It could not be fetched or loaded; then the person tries again.
        std::fs::write(dir.join(crate::speech::DEAF_FILE), r#"{"why": "no network"}"#).unwrap();
        assert_eq!(deaf(&dir).as_deref(), Some("no network"));
        assert_eq!(voice_of(&dir, 110, || true), Voice::Deaf);
        hear_again(&dir);
        assert_eq!(voice_of(&dir, 200, || true), Voice::Ready);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
