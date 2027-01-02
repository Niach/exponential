//! #AOS-4: ONE MODEL PER JOB, the pure half
//! (`packages/domain-contract/fixtures/model-jobs.json`, whose `$comment`
//! holds the rules; TS reference `src/model-jobs.ts`): the setting and its
//! clamp, the picker rows, what a job runs on here and what the settings
//! before #AOS-4 convert to. Replayed over every case list below.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MODEL_JOBS_JSON: &str = include_str!("../../../../../packages/domain-contract/fixtures/model-jobs.json");

static SPEC: LazyLock<Spec> = LazyLock::new(|| serde_json::from_str(MODEL_JOBS_JSON).expect("model-jobs.json parses"));

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spec {
    jobs: Vec<JobSpec>,
    locals: Vec<LocalModel>,
    local_low_ram: LowRam,
    models: Vec<AccountModel>,
    email_max: usize,
    copy: SpecCopy,
    legacy: LegacySpec,
}

#[derive(Deserialize)]
struct LocalModel {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LowRam {
    model: String,
    instead_of: String,
    below_ram_mb: u64,
}

#[derive(Deserialize)]
struct AccountModel {
    agent: String,
    model: String,
    label: String,
}

#[derive(Deserialize)]
struct SpecCopy {
    title: String,
    off: String,
    local: LocalCopy,
}

#[derive(Deserialize)]
struct LocalCopy {
    here: String,
    elsewhere: String,
    absent: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacySpec {
    model: String,
    small_local: Vec<String>,
}

/// A model's name in a sentence.
fn label(pick: &ModelPick) -> String {
    match pick {
        ModelPick::Off => SPEC.copy.off.clone(),
        ModelPick::Local { id } => SPEC.locals.iter().find(|local| local.id == *id).map_or(id, |local| &local.name).clone(),
        ModelPick::Account { agent, model, .. } => {
            let known = SPEC.models.iter().find(|known| known.agent == *agent && known.model == *model);
            known.map_or(model, |known| &known.label).clone()
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobSpec {
    job: ModelJob,
    title: String,
    subtitle: Option<String>,
    icon: String,
    off: bool,
    local: bool,
    account: bool,
    falls_back: bool,
    when_local: bool,
    preset: ModelPick,
}

impl JobSpec {
    /// Whether the job is there at all: a `whenLocal` one waits for a local
    /// model of ours, unless a pick is stored for it.
    fn shown(&self, jobs: &ModelJobs, locals: &[LocalHere]) -> bool {
        !self.when_local || jobs.get(self.job).is_some() || !locals.is_empty()
    }
}

/// The page's title (`copy.title`).
pub fn title() -> &'static str {
    &SPEC.copy.title
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelJob {
    Interface,
    ComputerUse,
    Fallback,
}

impl ModelJob {
    pub const ALL: [ModelJob; 3] = [ModelJob::Interface, ModelJob::ComputerUse, ModelJob::Fallback];

    pub fn id(self) -> &'static str {
        match self {
            ModelJob::Interface => "interface",
            ModelJob::ComputerUse => "computerUse",
            ModelJob::Fallback => "fallback",
        }
    }

    fn spec(self) -> &'static JobSpec {
        SPEC.jobs.iter().find(|spec| spec.job == self).expect("model-jobs.json lists every job")
    }
}

/// A job's pick. `email` names the account; without one, any signed-in login
/// of the agent does (Computer use never has one: the session's own login).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ModelPick {
    Off,
    Local {
        id: String,
    },
    Account {
        agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        email: Option<String>,
        model: String,
    },
}

impl ModelPick {
    /// `Claude Opus`, `Qwen3.5 4B`, `Off`.
    pub fn label(&self) -> String {
        label(self)
    }
}

/// The stored setting; a job without a pick reads as its preset.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelJobs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<ModelPick>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer_use: Option<ModelPick>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<ModelPick>,
}

/// Reads through [`clamp`]: what this build doesn't know is no pick.
impl<'de> Deserialize<'de> for ModelJobs {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(clamp(&Value::deserialize(d)?))
    }
}

impl ModelJobs {
    pub fn get(&self, job: ModelJob) -> Option<&ModelPick> {
        match job {
            ModelJob::Interface => self.interface.as_ref(),
            ModelJob::ComputerUse => self.computer_use.as_ref(),
            ModelJob::Fallback => self.fallback.as_ref(),
        }
    }

    pub fn set(&mut self, job: ModelJob, pick: Option<ModelPick>) {
        *match job {
            ModelJob::Interface => &mut self.interface,
            ModelJob::ComputerUse => &mut self.computer_use,
            ModelJob::Fallback => &mut self.fallback,
        } = pick;
    }

    /// The job's pick, its preset when none is stored.
    pub fn pick(&self, job: ModelJob) -> ModelPick {
        self.get(job).unwrap_or(&job.spec().preset).clone()
    }
}

fn clamp_pick(spec: &JobSpec, input: &Value) -> Option<ModelPick> {
    match input["kind"].as_str()? {
        "off" => spec.off.then_some(ModelPick::Off),
        "local" => {
            let id = input["id"].as_str()?;
            (spec.local && SPEC.locals.iter().any(|local| local.id == id))
                .then(|| ModelPick::Local { id: id.to_string() })
        }
        "account" => {
            let (agent, model) = (input["agent"].as_str()?, input["model"].as_str()?);
            let model = crate::contract::CODING_MODEL_RETIRED
                .iter()
                .find(|(retired, _)| *retired == model)
                .map_or(model, |(_, successor)| successor);
            SPEC.models.iter().find(|known| known.agent == agent && known.model == model)?;
            let email = input["email"].as_str().filter(|_| spec.account).unwrap_or("").trim();
            (email.chars().count() <= SPEC.email_max).then(|| ModelPick::Account {
                agent: agent.to_string(),
                email: (!email.is_empty()).then(|| email.to_string()),
                model: model.to_string(),
            })
        }
        _ => None,
    }
}

/// The clamp of the server and of every reader: a job or pick it doesn't
/// know is dropped, never an error.
pub fn clamp(input: &Value) -> ModelJobs {
    let mut out = ModelJobs::default();
    for spec in &SPEC.jobs {
        out.set(spec.job, clamp_pick(spec, &input[spec.job.id()]));
    }
    out
}

fn email_key(email: Option<&str>) -> String {
    email.unwrap_or("").trim().to_lowercase()
}

/// The option key a picker holds for a pick.
pub fn pick_key(pick: &ModelPick) -> String {
    match pick {
        ModelPick::Off => "off".to_string(),
        ModelPick::Local { id } => format!("local:{id}"),
        ModelPick::Account { agent, email, model } => format!("account:{agent}:{model}:{}", email_key(email.as_deref())),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLogin {
    pub agent: String,
    #[serde(default)]
    pub email: Option<String>,
    pub signed_in: bool,
}

/// A model of `locals` whose adapter is on a computer (without it the model
/// isn't listed); `installed` = the model is there too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalHere {
    pub id: String,
    pub installed: bool,
}

// ---- the picker rows ------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Context {
    pub jobs: ModelJobs,
    /// The logins of the person's computers (one computer's when `here`).
    pub accounts: Vec<AgentLogin>,
    pub locals: Vec<LocalHere>,
    /// The client is the computer itself.
    pub here: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelOption {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub pick: ModelPick,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelJobRow {
    pub job: ModelJob,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: String,
    pub value: String,
    pub options: Vec<ModelOption>,
}

fn option(pick: ModelPick, ctx: &Context) -> ModelOption {
    let copy = &SPEC.copy;
    let (label, description) = match &pick {
        ModelPick::Off => (label(&pick), None),
        ModelPick::Local { id } => {
            let where_ = if !ctx.locals.iter().any(|local| local.id == *id && local.installed) {
                &copy.local.absent
            } else if ctx.here {
                &copy.local.here
            } else {
                &copy.local.elsewhere
            };
            (label(&pick), Some(where_.clone()))
        }
        ModelPick::Account { email, .. } => (label(&pick), email.clone()),
    };
    ModelOption { key: pick_key(&pick), label, description, pick }
}

/// The rows, in order.
pub fn view(ctx: &Context) -> Vec<ModelJobRow> {
    SPEC.jobs
        .iter()
        .filter(|spec| spec.shown(&ctx.jobs, &ctx.locals))
        .map(|spec| {
            let mut picks = Vec::new();
            if spec.off {
                picks.push(ModelPick::Off);
            }
            for LocalModel { id, .. } in &SPEC.locals {
                if spec.local && ctx.locals.iter().any(|local| local.id == *id) {
                    picks.push(ModelPick::Local { id: id.clone() });
                }
            }
            let account = |known: &AccountModel, email: Option<String>| ModelPick::Account {
                agent: known.agent.clone(),
                email,
                model: known.model.clone(),
            };
            if spec.account {
                for login in ctx.accounts.iter().filter(|login| login.signed_in) {
                    let email = login.email.as_deref().map(str::trim).filter(|email| !email.is_empty());
                    let models = SPEC.models.iter().filter(|known| known.agent == login.agent);
                    picks.extend(models.map(|known| account(known, email.map(str::to_string))));
                }
            } else {
                picks.extend(SPEC.models.iter().map(|known| account(known, None)));
            }
            let stored = ctx.jobs.pick(spec.job);
            let value = pick_key(&stored);
            // A pick no list offers now (its login is gone) stays visible.
            picks.push(stored);
            let mut options: Vec<ModelOption> = Vec::new();
            for next in picks.into_iter().map(|pick| option(pick, ctx)) {
                if !options.iter().any(|known| known.key == next.key) {
                    options.push(next);
                }
            }
            ModelJobRow {
                job: spec.job,
                title: spec.title.clone(),
                subtitle: spec.subtitle.clone(),
                icon: spec.icon.clone(),
                value,
                options,
            }
        })
        .collect()
}

/// The event a row's Select fires: `{job}`, the option's key as its value.
pub const EVENT_PICK: &str = "modelJob";

/// The rows as the ONE genUI document every client and arcOS draw; each
/// Select is bound at `/jobs/<job>` ([`data`]).
pub fn tree(rows: &[ModelJobRow]) -> Value {
    serde_json::json!({ "id": "model_jobs", "component": "Section", "children": rows.iter().map(row_node).collect::<Vec<_>>() })
}

/// The document's data.
pub fn data(rows: &[ModelJobRow]) -> Value {
    let picks: serde_json::Map<String, Value> = rows.iter().map(|row| (row.job.id().to_string(), row.value.clone().into())).collect();
    serde_json::json!({ "jobs": picks })
}

fn row_node(row: &ModelJobRow) -> Value {
    let id = row.job.id();
    let options: Vec<Value> = row
        .options
        .iter()
        .map(|option| {
            let mut node = serde_json::json!({ "label": option.label, "value": option.key });
            if let Some(description) = &option.description {
                node["description"] = description.as_str().into();
                node["selectedLabel"] = format!("{} · {description}", option.label).into();
            }
            node
        })
        .collect();
    // The control's own row: air around the picker, the whole sentence. It
    // never stacks and gives the picker at most 60 % of itself. All pickers
    // are 280 px (or those 60 %), so they line up; on a phone each is as wide
    // as its text, unless the list is wide enough (520 px) for the 280.
    let mut props = serde_json::json!({ "label": row.title });
    if let Some(subtitle) = &row.subtitle {
        props["description"] = subtitle.as_str().into();
    }
    serde_json::json!({
        "id": format!("model_job_{id}"), "component": "Stack", "props": { "direction": "horizontal", "align": "center", "gap": "sm" },
        "style": { "paddingLeft": "$spacing.md" },
        "children": [
            { "id": format!("model_job_{id}_icon"), "component": "Icon", "props": { "name": row.icon, "size": "sm" } },
            { "id": format!("model_job_{id}_row"), "component": "SettingsRow", "props": props,
                "style": { "flexGrow": 1, "flexShrink": 1, "minWidth": 0, "paddingLeft": 0, "paddingRight": "$spacing.md", "paddingTop": "$spacing.sm", "paddingBottom": "$spacing.sm" },
                "children": [{
                    "id": format!("model_job_{id}_pick"), "component": "Select",
                    "style": {
                        "width": 280, "maxWidth": "100%",
                        "@media (form-factor: phone)": { "width": "100%" },
                        "@media (min-width: 520px)": { "minWidth": 280, "maxWidth": 280 },
                    },
                    "props": { "name": format!("model_job_{id}"), "value": { "@path": format!("/jobs/{id}") }, "options": options },
                    "on": { "change": { "event": { "name": EVENT_PICK, "context": { "job": id } } } },
                }] },
        ],
    })
}

// ---- a person's computers --------------------------------------------------

/// The logins and local models of the person's own computers, for a client
/// that is none of them: each device's (`agent_accounts`, `models`) as synced.
pub fn fleet<'a>(devices: impl IntoIterator<Item = (Option<&'a Value>, Option<&'a Value>)>) -> (Vec<AgentLogin>, Vec<LocalHere>) {
    let devices: Vec<_> = devices.into_iter().collect();
    let mut accounts: Vec<AgentLogin> = Vec::new();
    for known in &SPEC.models {
        if accounts.iter().any(|login| login.agent == known.agent) {
            continue;
        }
        let mut emails = std::collections::BTreeSet::new();
        for account in devices.iter().filter_map(|(accounts, _)| accounts.as_ref()?.get(&known.agent)) {
            let profiles = account["profiles"].as_array().filter(|profiles| !profiles.is_empty());
            let logins = profiles.map_or(std::slice::from_ref(account), Vec::as_slice);
            for login in logins {
                if login["signedIn"] == true && !matches!(login["health"].as_str(), Some("signed_out" | "needs_relogin")) {
                    emails.insert(email_key(login["email"].as_str()));
                }
            }
        }
        accounts.extend(emails.into_iter().map(|email| AgentLogin {
            agent: known.agent.clone(),
            email: (!email.is_empty()).then_some(email),
            signed_in: true,
        }));
    }
    let items: Vec<&Value> = devices.iter().filter_map(|(_, models)| models.as_ref()?["items"].as_array()).flatten().filter(|item| item["kind"] == "ui").collect();
    let locals = SPEC.locals.iter().filter_map(|LocalModel { id, .. }| {
        let mut reports = items.iter().filter(|item| item["id"] == id.as_str()).peekable();
        reports.peek()?;
        Some(LocalHere { id: id.clone(), installed: reports.any(|item| item["state"] == "installed") })
    });
    (accounts, locals.collect())
}

// ---- what a job runs on ---------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub accounts: Vec<AgentLogin>,
    pub locals: Vec<LocalHere>,
    /// The llama.cpp runtime is installed.
    pub local_runtime: bool,
    /// Total RAM in MiB; `None` = unknown.
    #[serde(default)]
    pub ram_mb: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ModelRun {
    Local {
        id: String,
    },
    Account {
        agent: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        email: Option<String>,
        model: String,
    },
}

impl ModelRun {
    /// `Claude Opus`, `Qwen3.5 4B`.
    pub fn label(&self) -> String {
        label(&match self.clone() {
            ModelRun::Local { id } => ModelPick::Local { id },
            ModelRun::Account { agent, email, model } => ModelPick::Account { agent, email, model },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SkipReason {
    NoLogin,
    NotDownloaded,
    NoAdapter,
    NoRuntime,
}

impl SkipReason {
    /// Its key in the contract.
    pub fn id(self) -> &'static str {
        match self {
            SkipReason::NoLogin => "noLogin",
            SkipReason::NotDownloaded => "notDownloaded",
            SkipReason::NoAdapter => "noAdapter",
            SkipReason::NoRuntime => "noRuntime",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub pick: ModelPick,
    pub reason: SkipReason,
}

impl Skipped {
    pub fn label(&self) -> String {
        label(&self.pick)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ModelChain {
    /// The job isn't Off.
    pub on: bool,
    /// The usable models, in the order they are tried.
    pub chain: Vec<ModelRun>,
    /// What was passed over and why.
    pub skipped: Vec<Skipped>,
}

/// `None` = Off.
fn resolve(spec: &JobSpec, pick: &ModelPick, a: &Availability) -> Option<Result<ModelRun, SkipReason>> {
    match pick {
        ModelPick::Off => None,
        ModelPick::Account { agent, email, model } => {
            let want = email_key(email.as_deref());
            let signed_in = !spec.account
                || a.accounts.iter().any(|login| {
                    login.signed_in && login.agent == *agent && (want.is_empty() || email_key(login.email.as_deref()) == want)
                });
            Some(if signed_in {
                Ok(ModelRun::Account { agent: agent.clone(), email: email.clone(), model: model.clone() })
            } else {
                Err(SkipReason::NoLogin)
            })
        }
        ModelPick::Local { id } => {
            let installed = |id: &str| a.locals.iter().any(|local| local.id == id && local.installed);
            let low = &SPEC.local_low_ram;
            let small = a.ram_mb.is_some_and(|mb| mb < low.below_ram_mb);
            let id = if small && *id == low.instead_of && installed(&low.model) { &low.model } else { id };
            Some(if !a.locals.iter().any(|local| local.id == *id) {
                Err(SkipReason::NoAdapter)
            } else if !installed(id) {
                Err(SkipReason::NotDownloaded)
            } else if !a.local_runtime {
                Err(SkipReason::NoRuntime)
            } else {
                Ok(ModelRun::Local { id: id.clone() })
            })
        }
    }
}

/// Two entries of a chain are the same model.
fn same_run(a: &ModelRun, b: &ModelRun) -> bool {
    match (a, b) {
        (
            ModelRun::Account { agent, email, model },
            ModelRun::Account { agent: agent_b, email: email_b, model: model_b },
        ) => agent == agent_b && model == model_b && email_key(email.as_deref()) == email_key(email_b.as_deref()),
        _ => a == b,
    }
}

/// What `job` runs on here: its pick, then (when it falls back) the
/// Emergency fallback.
pub fn chain(jobs: &ModelJobs, job: ModelJob, a: &Availability) -> ModelChain {
    let spec = job.spec();
    let pick = jobs.pick(job);
    let mut out = ModelChain { on: pick != ModelPick::Off, ..Default::default() };
    if !out.on {
        return out;
    }
    let mut tries = vec![(spec, pick)];
    if spec.falls_back && ModelJob::Fallback.spec().shown(jobs, &a.locals) {
        tries.push((ModelJob::Fallback.spec(), jobs.pick(ModelJob::Fallback)));
    }
    for (spec, pick) in tries {
        match resolve(spec, &pick, a) {
            None => {}
            Some(Err(_)) if out.skipped.iter().any(|known| pick_key(&known.pick) == pick_key(&pick)) => {}
            Some(Err(reason)) => out.skipped.push(Skipped { pick, reason }),
            Some(Ok(run)) if out.chain.iter().any(|known| same_run(known, &run)) => {}
            Some(Ok(run)) => out.chain.push(run),
        }
    }
    out
}

// ---- a client's picks on their way ------------------------------------------

/// The last saved picks and the sent ones, in the order they were made
/// (`saveCases`).
#[derive(Clone, Debug, Default)]
pub struct ModelSaves {
    saved: ModelJobs,
    sent: Vec<(u64, ModelJob, ModelPick)>,
    last: u64,
}

impl ModelSaves {
    pub fn new(saved: ModelJobs) -> Self {
        ModelSaves { saved, ..Default::default() }
    }

    /// What the server has, read again; picks on their way stay on top.
    pub fn reload(&mut self, saved: ModelJobs) {
        self.saved = saved;
    }

    /// A pick made now: its number.
    pub fn pick(&mut self, job: ModelJob, pick: ModelPick) -> u64 {
        self.last += 1;
        self.sent.push((self.last, job, pick));
        self.last
    }

    /// The answer to pick `n`; one a newer save overtook changes nothing.
    pub fn answered(&mut self, n: u64, saved: bool) {
        let Some(at) = self.sent.iter().position(|sent| sent.0 == n) else { return };
        let (_, job, pick) = self.sent.remove(at);
        if saved {
            self.saved.set(job, Some(pick));
            self.sent.retain(|sent| sent.1 != job || sent.0 > n);
        }
    }

    pub fn shown(&self) -> ModelJobs {
        let mut jobs = self.saved.clone();
        for (_, job, pick) in &self.sent {
            jobs.set(*job, Some(pick.clone()));
        }
        jobs
    }
}

// ---- the settings before #AOS-4 -------------------------------------------

/// The old values, as their files hold them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Legacy {
    pub computer_use_model: Option<String>,
    pub genui_model: Option<String>,
    pub genui_fallback: Option<String>,
}

/// What a computer chose before #AOS-4, or nothing when it never chose: the
/// old files write their defaults out too, so a default is no choice; the
/// default fallback goes along only with a local interface model. They named
/// no login, so neither do the picks.
pub fn from_legacy(old: &Legacy) -> ModelJobs {
    let LegacySpec { model: haiku, small_local } = &SPEC.legacy;
    let set = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    let is_local = |value: &str| value == "local" || value.starts_with("local:");
    let pick = |value: &str| {
        if value == "off" {
            serde_json::json!({ "kind": "off" })
        } else if is_local(value) {
            let small = small_local.iter().any(|suffix| value.ends_with(suffix.as_str()));
            let low = &SPEC.local_low_ram;
            serde_json::json!({ "kind": "local", "id": if small { &low.model } else { &low.instead_of } })
        } else {
            serde_json::json!({ "kind": "account", "agent": "claude", "model": value })
        }
    };
    let (model, computer) = (set(&old.genui_model), set(&old.computer_use_model));
    let fallback = set(&old.genui_fallback).unwrap_or_else(|| haiku.clone());
    let mut jobs = serde_json::Map::new();
    if model.as_deref().is_some_and(is_local) || fallback != *haiku {
        jobs.insert("fallback".into(), pick(&fallback));
    }
    if let Some(model) = &model {
        jobs.insert("interface".into(), pick(model));
    }
    if let Some(computer) = computer.filter(|computer| computer != haiku) {
        jobs.insert("computerUse".into(), pick(&computer));
    }
    clamp(&Value::Object(jobs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay(key: &str, run: impl Fn(&Value) -> Value) {
        let fixture: Value = serde_json::from_str(MODEL_JOBS_JSON).unwrap();
        let cases = fixture[key].as_array().expect(key);
        assert!(!cases.is_empty(), "{key}");
        for case in cases {
            assert_eq!(run(case), case["expect"], "{key}: {}", case["name"]);
        }
    }

    fn read<T: serde::de::DeserializeOwned>(value: &Value) -> T {
        serde_json::from_value(value.clone()).expect("case reads")
    }

    fn json(value: impl Serialize) -> Value {
        serde_json::to_value(value).unwrap()
    }

    #[test]
    fn replays_the_clamp_cases() {
        replay("clampCases", |case| json(clamp(&case["input"])));
    }

    #[test]
    fn replays_the_view_cases() {
        replay("viewCases", |case| json(view(&read(&case["ctx"]))));
    }

    #[test]
    fn replays_the_tree_cases() {
        replay("treeCases", |case| {
            let rows = view(&read(&case["ctx"]));
            serde_json::json!({ "tree": tree(&rows), "data": data(&rows) })
        });
    }

    #[test]
    fn replays_the_fleet_cases() {
        replay("fleetCases", |case| {
            let devices = case["devices"].as_array().unwrap().iter();
            let (accounts, locals) = fleet(devices.map(|device| (device.get("agentAccounts"), device.get("models"))));
            serde_json::json!({ "accounts": accounts, "locals": locals })
        });
    }

    #[test]
    fn replays_the_save_cases() {
        replay("saveCases", |case| {
            let mut saves = ModelSaves::new(clamp(&case["saved"]));
            for step in case["steps"].as_array().unwrap() {
                if let Some(pick) = step.get("pick") {
                    saves.pick(read(&pick["job"]), read(&pick["pick"]));
                } else {
                    let saved = step.get("saved");
                    saves.answered(saved.or(step.get("failed")).unwrap().as_u64().unwrap(), saved.is_some());
                }
            }
            json(saves.shown())
        });
    }

    #[test]
    fn replays_the_chain_cases() {
        replay("chainCases", |case| json(chain(&read(&case["jobs"]), read(&case["job"]), &read(&case["availability"]))));
    }

    #[test]
    fn replays_the_legacy_cases() {
        replay("legacyCases", |case| json(from_legacy(&read(&case["old"]))));
    }

    #[test]
    fn every_job_is_in_the_fixture_under_its_id() {
        assert_eq!(SPEC.jobs.iter().map(|spec| spec.job).collect::<Vec<_>>(), ModelJob::ALL);
        for job in ModelJob::ALL {
            assert_eq!(json(job), job.id());
        }
        assert_eq!(title(), "Models");
    }
}
