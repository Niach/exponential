//! A format 7 app where it runs by itself (an exported app on every platform,
//! arcOS's shell): its screens under the host's id, its rows by their format 7
//! names, and one press to the end over them and the host's devices.

use std::sync::Arc;

use eengine::providers::{Failure, RecordEvent, Subscription, WriteAck, WriteBatch};
use eengine::{express_ports, RecordStore, RunnerFailure};
use eui_core::host::package7::{verify_envelope, Verification};
use serde_json::{json, Value};

use crate::{plan, project, Devices, Planned, RunInputs, Step, MAX_PORT_READS};

/// Is `file` a format 7 envelope?
pub fn is_envelope(file: &Value) -> bool {
    file.get("format").and_then(Value::as_str) == Some("exponential-app")
}

/// The screens' package of a format 7 envelope under the host's app id; its
/// address and signature are checked when it carries them.
pub fn view(envelope: &Value, id: &str, devices: &[String]) -> Result<Value, RunnerFailure> {
    if !is_envelope(envelope) {
        return Err(RunnerFailure::Invalid);
    }
    let ed25519 = |key: &[u8], msg: &[u8], sig: &[u8]| ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(msg, sig).is_ok();
    if let Verification::Invalid { code, .. } = verify_envelope(envelope, None, true, &ed25519) {
        log::warn!("the app's envelope: {code}");
        return Err(RunnerFailure::Signature);
    }
    let mut view = project(envelope, devices).map_err(|_| RunnerFailure::Invalid)?.view;
    view["id"] = json!(id);
    Ok(view)
}

/// The `system` port's calls, each `system_<call>` in a screen (#AOS-3).
pub const SYSTEM_CALLS: [&str; 2] = ["pickColor", "ask"];
/// The `mail` port's, each `mail_<call>` (#AOS-5).
pub const MAIL_CALLS: [&str; 14] = ["mark", "archive", "save", "beginAnswer", "keep", "send", "reply", "discard", "find", "connect", "cancel", "remove", "check", "openLink"];

/// Puts the calls of arcOS's own ports `envelope` declares into its `view`:
/// a screen makes them itself.
pub fn add_shell_calls(view: &mut Value, envelope: &Value) {
    let Some(functions) = view["functions"].as_array_mut() else { return };
    for (kind, call) in SYSTEM_CALLS.map(|call| ("system", call)).into_iter().chain(MAIL_CALLS.map(|call| ("mail", call))) {
        let calls = |p: &Value| p["kind"] == kind && p["ops"].as_array().is_some_and(|ops| ops.iter().any(|op| op == call));
        if envelope["body"]["ports"].as_object().is_some_and(|ports| ports.values().any(calls)) {
            functions.push(json!(format!("{kind}_{call}")));
        }
    }
}

/// A format 7 app's rows: every kind by its format 7 name, however the row
/// spells it (`note` and `Note` are one kind); a write keeps the row's.
pub struct Kinds7(pub Arc<dyn RecordStore>);

impl RecordStore for Kinds7 {
    fn rows(&self, app: &str) -> Result<Vec<eui_core::host::RecordRow>, Failure> {
        let mut rows = self.0.rows(app)?;
        for r in &mut rows {
            r.kind = eengine_express::host::kind_name7(&r.kind);
        }
        Ok(rows)
    }

    fn write(&self, app: &str, batch: &WriteBatch, by: Option<&str>) -> Result<WriteAck, Failure> {
        self.0.write(app, batch, by)
    }

    fn history(&self, app: &str, id: &str) -> Result<Vec<RecordEvent>, Failure> {
        self.0.history(app, id)
    }

    fn subscribe(&self, app: &str, on: Box<dyn Fn(eui_core::host::RecordsDelta) + Send + Sync>) -> Subscription {
        self.0.subscribe(app, on)
    }
}

/// The app as its actions run on it.
#[derive(Clone)]
pub struct App {
    pub envelope: Value,
    /// The app's id in its records (the apps row; an exported app's own).
    pub app: String,
    pub storage: Arc<dyn RecordStore>,
    /// The store's name of the app.
    pub stored: String,
    /// This device's uuid.
    pub device: String,
    pub devices: Devices,
}

impl App {
    /// `action`, pressed by `me` now, ready to run; `today` = the day it is there at an instant (epoch ms).
    pub fn action(&self, action: &str, args: &Value, me: String, today: impl FnOnce(i64) -> Option<String>) -> ActionRun {
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        ActionRun {
            app: self.clone(),
            action: action.to_string(),
            args: args.clone(),
            now_ms,
            rand_hex: format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple()),
            today: today(now_ms),
            me,
        }
    }
}

/// One run of a format 7 app's action, off the runner: a device read blocks
/// on its dialog.
pub struct ActionRun {
    app: App,
    action: String,
    args: Value,
    now_ms: i64,
    rand_hex: String,
    today: Option<String>,
    me: String,
}

impl ActionRun {
    /// The app's records as they are now.
    fn rows(&self) -> Result<Vec<Value>, String> {
        let rows = self.app.storage.rows(&self.app.stored).map_err(|e| e.message)?;
        Ok(rows.into_iter().map(|r| json!({"id": r.id, "kind": r.kind, "data": r.data, "createdBy": r.created_by, "authorId": r.author_id})).collect())
    }

    /// One engine run over `rows` with the reads answered so far.
    fn step(&self, rows: &[Value], answers: &[Result<Value, String>]) -> Result<Step, String> {
        let inputs = RunInputs { now_ms: self.now_ms, rand_hex: &self.rand_hex, device: &self.app.device, today: self.today.as_deref(), me: Some(&self.me), devices: self.app.devices.kinds() };
        Ok(plan(&self.app.app, &self.app.envelope, rows, &self.action, &self.args, &inputs, answers)?)
    }

    /// What it lands, its device reads answered by `read`; or why it lands
    /// nothing. A read the person cancelled lands nothing and says nothing.
    /// This host has no way into Exponential: an action that calls there is
    /// refused whole.
    pub fn plan(&self, read: impl Fn(&str, &Value) -> Result<Value, String>) -> Result<Planned, String> {
        let rows = self.rows()?;
        let (mut asked, mut answers) = (Vec::new(), Vec::new());
        let mut planned = loop {
            match self.step(&rows, &answers)? {
                Step::Done(p) => break p,
                Step::Read(_) if answers.len() >= MAX_PORT_READS => return Err("failed".into()),
                Step::Read(call) => {
                    let function = call["function"].as_str().unwrap_or_default();
                    let answer = read(function, &call["args"])?;
                    if express_ports::cancelled(function, &answer) {
                        return Ok(Planned::default());
                    }
                    answers.push(Ok(answer));
                    asked.push(call);
                }
            }
        };
        // The dialogs took their time: what lands is planned over the records
        // as they are now, if the run still asks for the same.
        let now = if answers.is_empty() { rows.clone() } else { self.rows()? };
        if now != rows {
            for (i, call) in asked.into_iter().enumerate() {
                if self.step(&now, &answers[..i])? != Step::Read(call) {
                    return Err("failed".into());
                }
            }
            planned = match self.step(&now, &answers)? {
                Step::Done(p) => p,
                Step::Read(_) => return Err("failed".into()),
            };
        }
        let mut called = planned.calls.iter().filter_map(|c| c["function"].as_str());
        match called.find(|f| !self.app.devices.functions().iter().any(|d| d == f)) {
            Some(f) => Err(format!("{f} was not allowed")),
            None => Ok(planned),
        }
    }

    /// The run with this host's devices; blocks on their dialogs.
    pub fn run(&self) -> Result<Planned, String> {
        self.plan(|function, args| self.app.devices.call(function, args))
    }
}
