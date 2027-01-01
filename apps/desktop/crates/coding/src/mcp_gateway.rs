//! EXP-1458: the device MCP gateway's TRANSFORM (the loopback route itself
//! is `codemode::gateway`). A launched session's agent reaches
//! Exponential's MCP through it, so content leaves the device sealed and
//! comes back opened (`fixtures/sealed-content.json`):
//!
//! SEAL (the agent's arguments, before the upstream sees them):
//! - `exponential_sessions_send {text, name}`: `text` = a body envelope for
//!   the TARGET tree (the caller's own for a child start or an own-tree
//!   session, another tree's current key for a session elsewhere, a fresh
//!   key riding as `seal` for a new root session), `name` → `sealedName`.
//!   `{answer}` re-seals the answered card as `sealedCard`.
//! - `exponential_show`: the card is BUILT here (the port of
//!   `lib/sessions/plan.ts` buildPlanCard / buildQuestionCard /
//!   buildSurfaceCard and the show tool's checks) and sent as
//!   `{sealedCard, kind, replace?, result?}`.
//! - `exponential_sessions {op: "end", summary}` → `{sealedReport, copies}`.
//! - `exponential_sessions {op: "history"}` (#EXP-2341, `sessions-history.json`):
//!   NOT sealed but answered HERE: the call goes up with `reach` (the sessions
//!   this device's history index could answer from), the server keeps the
//!   ones the caller may see, and the result is the index's answer over
//!   those, merged with the server's own hits. Transcripts never leave.
//! - `exponential_sessions {op: "escalate"}` → `+ sealedCard` for the target.
//! - `exponential_session_self {op: "suggest"}` → `{sealed}`.
//!
//! - `exponential_sessions_send {agentId|appId}`: sealed to the caller's
//!   conversation with it (`sessions.sendTarget`: its root's key, else a
//!   fresh key as `seal`; an app's brief composed in).
//!
//! #EDE-97 (`sealed-content.json` `clearTree`): NO SILENT PLAINTEXT. Content
//! that cannot be sealed is NEVER sent in clear: the call fails with the
//! reason and nothing leaves, whether this process has no key holder (eNet
//! off, signed out: [`SealError::NoService`], or one still registering past
//! the wait), the tree has no key it may create (#FEED-188: another tree
//! without a key takes one from this install; one it may not key and no
//! claim keyed within `sealing::SEND_KEY_WAIT` fails) or a new root has no
//! key to ride inline. The ONE exception is a clear tree (an outside MCP
//! client's root, `sessions.clear_tree`): its content goes as given
//! ([`SealError::ClearTree`]). An end report that cannot be sealed still
//! ends the session, without its summary (#FEED-192).
//!
//! OPEN (every result): body envelopes, card envelopes and sealed titles
//! anywhere in the result's JSON are opened; what this install cannot open
//! reads [`sealing::LOCKED_TEXT`].

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use api::trpc::TrpcClient;
use codemode::{GatewayTransform, GatewayUpstream};
use domain::rows::MessageRow;
use serde_json::{json, Map, Value};

use crate::sealed_files::{self, ChatFiles};
use crate::sealing::{self, CardFiles, DeliverTo, MessageStatus, NewRootSeal, SealError, SealedRow, SEALED_BODY_PREFIX};

pub const SEND_TOOL: &str = "exponential_sessions_send";
pub const SHOW_TOOL: &str = "exponential_show";
pub const SESSIONS_TOOL: &str = "exponential_sessions";
/// #VAPP-293: the sessions noun's writes (`end`, `escalate`) as their own tool;
/// the read tool still takes them from a first-party caller, so both seal.
pub const SESSIONS_WRITE_TOOL: &str = "exponential_sessions_write";
pub const ATTACHMENTS_TOOL: &str = "exponential_attachments";
pub const SELF_TOOL: &str = "exponential_session_self";
/// How the server refuses a file it can't read (`SEALED_FILE_NOT_READABLE`,
/// apps/web/src/lib/storage/issue-attachments.ts).
const ENCRYPTED: &str = "This file is encrypted.";
/// The server's bound on `sessions end {summary}`, sealed or not.
const END_SUMMARY_MAX: usize = 4000;

/// The transform of ONE launched session (the caller of every call).
pub struct SealingTransform {
    session_id: String,
    root_id: String,
    trpc: Option<Arc<TrpcClient>>,
    /// New-root seals sent and not yet adopted, by public key.
    new_roots: Mutex<HashMap<String, NewRootSeal>>,
    /// #FEED-311: the PERSON's own client on this device, no session.
    outside: bool,
    /// Opens the encrypted files of this session's chat onto this computer.
    files: Option<ChatFiles>,
    /// It opens those of the other chats it may read as well.
    other_chats: bool,
    /// #EXP-2341: this session's `history` calls, for the trial counters.
    history: Mutex<HistoryCalls>,
    /// #EXP-2343: the `history` calls that fanned out, by the arguments
    /// sent up, until their result comes back.
    history_calls: Mutex<Vec<(String, FanoutCall)>>,
}

/// #EXP-2341 (`sessions-history.json` `stats`): what the counters need of
/// one session's `history` calls, in memory only.
#[derive(Default)]
struct HistoryCalls {
    /// The refs its searches returned (a later `read` of one = a hit used).
    seen: HashSet<String>,
    /// Calls sent upstream and not yet answered: the arguments sent, when.
    started: Vec<(String, std::time::Instant)>,
}

/// Unanswered history calls kept for their latency, at most.
const HISTORY_IN_FLIGHT: usize = 32;

impl SealingTransform {
    /// `root_id` = the session's root (itself for a root).
    pub fn new(session_id: &str, root_id: &str, trpc: Option<Arc<TrpcClient>>) -> Self {
        let root_id = if root_id.is_empty() { session_id } else { root_id };
        if let Some(service) = sealing::service() {
            service.keyring().note_root(session_id, root_id);
            service.keyring().note_root(root_id, root_id);
        }
        Self {
            session_id: session_id.to_string(),
            root_id: root_id.to_string(),
            trpc,
            new_roots: Mutex::default(),
            outside: false,
            files: None,
            other_chats: false,
            history: Mutex::default(),
            history_calls: Mutex::default(),
        }
    }

    /// #FEED-311: the transform of the person's own MCP client or script on
    /// this device (`client_mcp`): no session, so no tree of its own.
    pub fn outside(trpc: Option<Arc<TrpcClient>>) -> Self {
        Self {
            session_id: String::new(),
            root_id: String::new(),
            trpc,
            new_roots: Mutex::default(),
            outside: true,
            files: None,
            other_chats: false,
            history: Mutex::default(),
            history_calls: Mutex::default(),
        }
    }

    /// `attachments get` of an encrypted file of the session's chat answers a
    /// path below `data_dir`. Without this (an outside client) it is refused.
    pub fn with_files(mut self, data_dir: &std::path::Path, account_id: &str) -> Self {
        self.files = self.trpc.clone().map(|trpc| ChatFiles {
            trpc,
            data_dir: data_dir.to_path_buf(),
            account_id: account_id.to_string(),
            session_id: self.session_id.clone(),
            root_id: Some(self.root_id.clone()),
        });
        self
    }

    /// Whether the files of another chat open too, where the server lets this
    /// session read that chat. Not unless said.
    pub fn with_other_chats(mut self, other_chats: bool) -> Self {
        self.other_chats = other_chats;
        self
    }

    /// #FEED-311: what an outside client may not send. A session's own tools
    /// have no session to act on here; and an install that waits for
    /// approval (install-trust.json) seals nothing on a client's behalf:
    /// refused per call, before anything leaves the device.
    fn check_outside(&self, tool: &str, op: &str, args: &Value) -> Result<(), String> {
        let content = match (tool, op) {
            (SHOW_TOOL, _) | (SELF_TOOL, "suggest") | (SESSIONS_TOOL | SESSIONS_WRITE_TOOL, "escalate") => {
                return Err(OUTSIDE_SESSION_TOOL.to_string());
            }
            (SEND_TOOL, _) => ["text", "name", "answer"].iter().any(|key| args.get(key).is_some_and(|v| !v.is_null())),
            (SESSIONS_TOOL | SESSIONS_WRITE_TOOL, "end") => args.get("summary").is_some_and(|v| !v.is_null()),
            _ => false,
        };
        if !content {
            return Ok(());
        }
        let service = sealing::sealer().map_err(|err| match err {
            SealError::NoService => no_holder("", "The message", ""),
            err => refused("The message", &err),
        })?;
        if let Some(code) = sealing::install_waiting() {
            return Err(outside_waiting(Some(&code)));
        }
        if !service.makes_keys() {
            return Err(outside_waiting(sealing::install_waiting().as_deref()));
        }
        Ok(())
    }

    fn root_for(&self, session_id: &str) -> Option<String> {
        if session_id == self.session_id || session_id == self.root_id {
            return Some(self.root_id.clone());
        }
        sealing::root_of(session_id)
    }

    /// #FEED-215: the root of a session in ANOTHER tree whose row this
    /// install never synced (another member's unshared chat, a team agent's
    /// thread): the server resolves it (`sessions get`, no messages read, so
    /// nothing is marked read) and the keyring keeps it. Without this a child
    /// failed "unknown session root" where its root, having read that tree
    /// once, could send.
    /// #EXP-2389: a miss says why (the warn line names it).
    fn lookup_root(&self, upstream: &dyn GatewayUpstream, session_id: &str) -> Result<String, String> {
        let result = upstream
            .call(SESSIONS_TOOL, json!({ "op": "get", "id": session_id, "messages": 0 }))
            .map_err(|err| format!("server lookup failed: {err}"))?;
        if result.get("isError") == Some(&Value::Bool(true)) {
            let why = result.pointer("/content/0/text").and_then(Value::as_str).unwrap_or("an error");
            return Err(format!("server lookup refused: {}", why.chars().take(160).collect::<String>()));
        }
        let tree = result_json(&result).ok_or("server lookup answered no tree")?;
        self.learn(&tree);
        let root = tree
            .pointer("/root/id")
            .and_then(Value::as_str)
            .filter(|r| !r.is_empty())
            .ok_or("server lookup answered no root")?
            .to_string();
        if let Some(service) = sealing::service() {
            service.keyring().note_root(session_id, &root);
        }
        Ok(root)
    }

    /// #EXP-2389: the full id an agent's target names. Agents often pass
    /// the 8-character short id they read in a title or a message
    /// (`65606414`); the keyring and the server know full ids only, so the
    /// send failed "unknown session root" and the server's own `uuid`
    /// check would refuse it anyway. A unique prefix of this session, its
    /// root or a session this install knows becomes that full id; any
    /// other id is returned as given.
    /// #EXP-2592: a short id this device does not know is asked of the
    /// server (`sessions get {id, messages: 0}` resolves a unique 8-character
    /// prefix within the caller's teams, emcp ids.json); the tree it answers
    /// is learned, so the prefix expands.
    fn full_session_id(&self, upstream: Option<&dyn GatewayUpstream>, given: &str) -> Result<String, String> {
        if !is_short_id(given) {
            return Ok(given.to_string());
        }
        for own in [&self.session_id, &self.root_id] {
            if !own.is_empty() && own.len() > given.len() && own.starts_with(given) {
                return Ok(own.clone());
            }
        }
        if let Some(full) = sealing::expand_session_id(given) {
            return Ok(full);
        }
        if let Some(upstream) = upstream.filter(|_| given.len() == 8) {
            match upstream.call(SESSIONS_TOOL, json!({ "op": "get", "id": given, "messages": 0 })) {
                Ok(result) if result.get("isError") != Some(&Value::Bool(true)) => {
                    if let Some(tree) = result_json(&result) {
                        self.learn(&tree);
                    }
                }
                Ok(result) => {
                    let why = result.pointer("/content/0/text").and_then(Value::as_str).unwrap_or("an error");
                    return Err(format!("sessions_send was not sent: {}", why.chars().take(300).collect::<String>()));
                }
                Err(err) => log::warn!("gateway: short id {given} lookup failed: {err}"),
            }
        }
        sealing::expand_session_id(given).ok_or_else(|| {
            log::warn!(
                "gateway: sessions_send from {} (root {}) not sent: target {given} is a short id matching no single session known here",
                self.session_id,
                self.root_id
            );
            format!(
                "sessions_send was not sent: \"{given}\" is not a full session id and this device knows no single session starting with it. Nothing left this device. Pass the full id (exponential_sessions get lists your tree's ids); retrying the same call cannot help."
            )
        })
    }

    /// A body for `root`: its current key, else one this install creates
    /// (#FEED-188; another tree it may not key = `SealError::NotReader`).
    fn seal_text(&self, root: &str, text: &str) -> Result<String, SealError> {
        if root == self.root_id {
            sealing::seal_body(root, text)
        } else {
            sealing::seal_body_for_tree(root, text)
        }
    }

    /// A card for `root` (`{...clear, sealed}`); its clear `pictures` is
    /// the contract's PROJECTION: `{label, attachmentId}` per uploaded
    /// picture (the server claims it), `{label}` per picture still to
    /// upload (the server mints its upload and files it there).
    fn seal_card(&self, root: &str, card: &Value) -> Result<Value, SealError> {
        self.seal_card_files(root, card, &CardFiles::default())
    }

    fn seal_card_files(&self, root: &str, card: &Value, files: &CardFiles) -> Result<Value, SealError> {
        if root == self.root_id {
            sealing::seal_card_files(root, card, files)
        } else {
            sealing::seal_card_files_for_tree(root, card, files)
        }
    }

    /// A body envelope sealed with each listener tree's current key
    /// (`sessions.listeners`; keyless trees are skipped).
    fn listener_copies(&self, session_id: &str, own_root: &str, text: &str) -> Vec<(String, String)> {
        self.listeners(session_id)
            .into_iter()
            .filter(|listener| listener.root_id != own_root)
            .filter_map(|listener| {
                let public = sealing::public_key_from_b64(listener.public_key.as_deref()?).ok()?;
                let body = enet_core::sealed::seal_body(&public, listener.epoch?, text).ok()?;
                Some((listener.root_id, body))
            })
            .collect()
    }

    // --- seal ------------------------------------------------------------

    fn seal_send(&self, mut args: Value, upstream: Option<&dyn GatewayUpstream>) -> Result<Value, String> {
        // The issues a sealed text names (`#IDENT`), resolved before sealing
        // (the server reads only the clear ids).
        let refs = match (upstream, args.get("text").and_then(Value::as_str)) {
            (Some(upstream), Some(text)) if args.get("refIssueIds").is_none() && !text.starts_with(SEALED_BODY_PREFIX) => {
                resolve_issue_refs(upstream, text)
            }
            _ => Vec::new(),
        };
        let Some(obj) = args.as_object_mut() else { return Ok(args) };
        if obj.get("stop") == Some(&Value::Bool(true)) {
            return Ok(args);
        }
        let text = obj.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string);
        let name = obj.get("name").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).map(str::to_string);
        // #FEED-386: a text the caller sealed itself is no plaintext to digest.
        let caller_sealed = text.as_deref().is_some_and(|t| t.starts_with(SEALED_BODY_PREFIX));
        let text = text.filter(|t| !t.starts_with(SEALED_BODY_PREFIX));
        if text.is_none() && name.is_none() {
            return Ok(args);
        }
        let target_key = if obj.contains_key("sessionId") { "sessionId" } else { "parentId" };
        let target = match obj.get(target_key).and_then(Value::as_str) {
            Some(given) => {
                let full = self.full_session_id(upstream, given)?;
                if full != given {
                    obj.insert(target_key.into(), Value::String(full.clone()));
                }
                Some(full)
            }
            None => None,
        };
        let other = obj.get("agentId").or_else(|| obj.get("appId")).is_some();
        // #FEED-386 (eagent start-replay.json): a NEW root's plaintext brief
        // as an HMAC the server compares, so a retried start returns the
        // root it made (its sealed envelopes never compare).
        let digest = (target.is_none() && !other && !caller_sealed)
            .then(|| start_digest(start_digest_key(), &self.session_id, text.as_deref(), name.as_deref()));
        let sealed = match (target, other) {
            (Some(target), _) => {
                let looked = match self.root_for(&target) {
                    Some(root) => Ok(root),
                    None => match upstream {
                        Some(upstream) => self.lookup_root(upstream, &target),
                        None => Err("no server to look it up".to_string()),
                    },
                };
                let root = match looked {
                    Ok(root) => root,
                    Err(why) => {
                        let err = no_root();
                        if err != SealError::UnknownRoot {
                            unsealed("sessions_send", &err)?;
                            return Ok(args);
                        }
                        let kind = if target_key == "sessionId" { "session" } else { "parent (a child start)" };
                        log::warn!(
                            "gateway: sessions_send from {} (root {}) to {kind} {target} not sent: its root is unknown (not synced here; {why})",
                            self.session_id,
                            self.root_id
                        );
                        return Err(format!(
                            "sessions_send was not sent: session {target} is not known to this device and the server did not resolve it ({why}). Nothing left this device. Check the id: it must be the full id of a session you can see (exponential_sessions get / list); retrying the same call cannot help."
                        ));
                    }
                };
                let seal = |value: &Option<String>| value.as_deref().map(|v| self.seal_text(&root, v)).transpose();
                match (seal(&text), seal(&name)) {
                    (Ok(text), Ok(name)) => (text, name, None),
                    (Err(err), _) | (_, Err(err)) => {
                        unsealed_into(&root, "sessions_send", &err)?;
                        return Ok(args);
                    }
                }
            }
            (None, true) => {
                // The caller's conversation with an agent / editor session
                // with an app (`sessions.sendTarget`): sealed to its key, or
                // with a fresh key riding as `seal` (none yet / keyless).
                let target = match self.send_target(obj) {
                    Ok(target) => target,
                    Err(err) => {
                        // #FEED-185 / #EDE-97: without a key holder only a
                        // clear conversation goes as given; any other fails
                        // here instead of going out in clear.
                        if err == SealError::NoService {
                            let found = self.lookup_target(obj).ok();
                            if found.as_ref().and_then(|t| t.root_id.as_deref()).is_some_and(sealing::tree_clear) {
                                return Ok(args);
                            }
                            let root = found.and_then(|t| t.keyed_root()).unwrap_or_default();
                            return Err(no_holder(&root, "sessions_send", ""));
                        }
                        unsealed("sessions_send", &err)?;
                        return Ok(args);
                    }
                };
                // #EDE-97: a clear conversation takes plaintext, never a key.
                if target.root_id.as_deref().is_some_and(sealing::tree_clear) {
                    return Ok(args);
                }
                // A sealed text is the writer's whole message: an app's
                // brief is composed in here (`briefedText`).
                let text = match (target.brief.as_deref().map(str::trim).filter(|b| !b.is_empty()), text) {
                    (Some(brief), Some(text)) => Some([brief, text.trim()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")),
                    (_, text) => text,
                };
                let Some(text) = text else { return Ok(args) };
                let keyed = target.root_id.as_deref().zip(target.epoch).zip(target.public_key.as_deref());
                match keyed {
                    Some(((root, epoch), key)) => {
                        let public = sealing::public_key_from_b64(key).map_err(|e| refused("sessions_send", &e))?;
                        // #EXP-1950 R2 + R3: a rollback, a key that is not the held one's.
                        sealing::check_seal(root, epoch, &public, target.vouch.as_ref()).map_err(|e| refused("sessions_send", &e))?;
                        if let Some(service) = sealing::service() {
                            service.keyring().set_current(root, epoch, public);
                        }
                        let body = enet_core::sealed::seal_body(&public, epoch, &text).map_err(|e| refused("sessions_send", &e))?;
                        (Some(body), None, None)
                    }
                    None => {
                        let seal = match self.new_root_seal(None) {
                            Ok(seal) => seal,
                            Err(err) => {
                                unsealed("sessions_send", &err)?;
                                return Ok(args);
                            }
                        };
                        let public = sealing::public_key_from_b64(&seal.public_key).map_err(|e| refused("sessions_send", &e))?;
                        let body = enet_core::sealed::seal_body(&public, seal.epoch, &text).map_err(|e| refused("sessions_send", &e))?;
                        (Some(body), None, Some(seal))
                    }
                }
            }
            (None, false) => match self.new_root_seal(obj.get("deviceId").and_then(Value::as_str)) {
                Err(err) => {
                    // #EDE-97: a fresh root started through the gateway is
                    // never clear: without a key to ride inline it is not
                    // started at all (`clearTree.writerCases` new + none).
                    return Err(match err {
                        SealError::NoService => no_holder("", "a new session", ""),
                        // #EXP-2123 (`keyMaker` newRoot = `refused`): no root is made.
                        SealError::KeyMakerWaits => sealing::NO_KEY_REFUSAL.to_string(),
                        err => refused("a new session", &err),
                    });
                }
                Ok(seal) => {
                    let public = sealing::public_key_from_b64(&seal.public_key).map_err(|e| refused("a new session", &e))?;
                    let seal_one = |value: &Option<String>| {
                        value.as_deref().map(|v| enet_core::sealed::seal_body(&public, seal.epoch, v)).transpose()
                    };
                    match (seal_one(&text), seal_one(&name)) {
                        (Ok(text), Ok(name)) => (text, name, Some(seal)),
                        (Err(err), _) | (_, Err(err)) => return Err(refused("a new session", &err)),
                    }
                }
            },
        };
        let (text, name, seal) = sealed;
        if let Some(text) = text {
            obj.insert("text".into(), Value::String(text));
            if !refs.is_empty() {
                obj.insert("refIssueIds".into(), json!(refs));
            }
        }
        if let Some(name) = name {
            obj.remove("name");
            obj.insert("sealedName".into(), Value::String(name));
        }
        if let Some(seal) = seal {
            let mut sent = serde_json::to_value(&seal).unwrap_or(Value::Null);
            // #FEED-386: a new root's brief digest rides in its seal.
            if let (Some(digest), Some(fields)) = (digest, sent.as_object_mut()) {
                fields.insert("startDigest".into(), Value::String(digest));
            }
            obj.insert("seal".into(), sent);
            // #EXP-2161: a space starts chats it does not read: nothing kept.
            if !api::member_spaces::active() {
                self.new_roots.lock().unwrap_or_else(|p| p.into_inner()).insert(seal.public_key.clone(), seal);
            }
        }
        Ok(args)
    }

    /// tRPC `sessions.sendTarget {agentId|appId}`: the conversation root a
    /// send to an agent / app lands in, its key and an app's brief.
    fn send_target(&self, args: &Map<String, Value>) -> Result<SendTarget, SealError> {
        sealing::sealer()?;
        self.lookup_target(args)
    }

    /// [`Self::send_target`]'s tRPC lookup alone (no key holder needed).
    fn lookup_target(&self, args: &Map<String, Value>) -> Result<SendTarget, SealError> {
        let Some(trpc) = &self.trpc else {
            return Err(SealError::NoKey("no tRPC client to look its chat up".into()));
        };
        let mut query = Map::new();
        for key in ["agentId", "appId"] {
            if let Some(id) = args.get(key).filter(|v| v.is_string()) {
                query.insert(key.into(), id.clone());
            }
        }
        let target = trpc
            .query_with_input::<_, SendTarget>("sessions.sendTarget", &Value::Object(query))
            .map_err(|err| SealError::NoKey(format!("sessions.sendTarget failed: {err}")))?;
        // #EDE-97: a clear conversation this device has not synced yet.
        if let Some(root) = target.root_id.as_deref().filter(|_| target.clear_tree) {
            sealing::note_clear_tree(root);
        }
        Ok(target)
    }

    /// A fresh tree key for a new chat, wrapped for this install and
    /// (#EXP-1483) the installs of `target_device`, the device the send
    /// starts it on, so its pickup opens the brief at once; other readers
    /// (and a target whose seal key is unknown here) get theirs through
    /// `pending`.
    fn new_root_seal(&self, target_device: Option<&str>) -> Result<NewRootSeal, SealError> {
        let service = sealing::sealer()?;
        let (Some(install_id), Some(public)) = (service.install_id(), service.install_public()) else {
            return Err(SealError::NoKey("this install cannot wrap a tree key yet".into()));
        };
        // #EXP-2123 (install-trust.json `keyMaker` newRoot): an install that
        // waits for approval makes no key: the send fails, nothing leaves.
        if !service.makes_keys() {
            return Err(SealError::KeyMakerWaits);
        }
        let space = api::member_spaces::active();
        let target_device = if space { Some(target_device.unwrap_or_default()) } else { target_device };
        let readers = target_device.map(|device| service.new_root_readers(device)).unwrap_or_default();
        if space {
            return sealing::seal_new_root_for(&install_id, &readers);
        }
        sealing::seal_new_root(&install_id, &public, &readers)
    }

    /// `sessions_send {sessionId, answer}`: the target's open card read
    /// upstream, answered here and re-sealed whole; the plaintext answer
    /// never leaves (the clear `answer` keeps only messageId / decision /
    /// fresh).
    fn seal_answer(&self, args: Value, upstream: &dyn GatewayUpstream) -> Result<Value, String> {
        let (Some(target), Some(answer)) =
            (args.get("sessionId").and_then(Value::as_str), args.get("answer").and_then(Value::as_object))
        else {
            return Ok(args);
        };
        let wanted = answer.get("messageId").and_then(Value::as_str);
        let Some((message, tree_root)) = self.find_card(upstream, Some(target), |m| match wanted {
            Some(id) => m.get("id").and_then(Value::as_str) == Some(id),
            None => {
                m.get("sessionId").and_then(Value::as_str) == Some(target)
                    && m.get("answeredAt").is_none_or(Value::is_null)
                    && matches!(card_kind(m), Some("question" | "plan"))
            }
        }) else {
            log::info!("gateway: the card {target}'s answer names was not readable; the answer goes as given");
            return Ok(args);
        };
        let Some(card) = message.get("card").filter(|c| c.get("sealed").is_some()) else {
            // A plaintext card: the server answers it as before.
            return Ok(args);
        };
        // #FEED-184: a sealed card takes a sealed answer only: wait for a
        // coming key holder, and never send the plaintext answer the server
        // refuses anyway.
        if let Err(err) = sealing::sealer() {
            unsealed("an answer", &err)?;
            return Ok(args);
        }
        let root = self.root_for(target).unwrap_or(tree_root);
        let opened = sealing::open_file_card(&root, card);
        if opened.status != MessageStatus::Opened {
            return Err(refused("an answer", &format!("the encrypted card could not be opened on this device ({})", opened.status.as_str())));
        }
        // The answered card holds the card's own files, or it is not written.
        let Some(files) = opened.files else {
            return Err(refused("an answer", &"the encrypted card's files could not be opened on this device"));
        };
        let answered = answered_card(&opened.card, answer)?;
        let sealed = match self.seal_card_files(&root, &answered, &CardFiles { files, answers: opened.answer_files }) {
            Ok(sealed) => sealed,
            Err(err) => {
                unsealed("an answer", &err)?;
                return Ok(args);
            }
        };
        // The server takes a sealed card's answer as `sealedCard` only: no
        // answer/answers/feedback/surfaceData beside it.
        let mut clear = Map::new();
        if let Some(id) = message.get("id").cloned() {
            clear.insert("messageId".into(), id);
        }
        for key in ["decision", "fresh"] {
            if let Some(value) = answer.get(key) {
                clear.insert(key.into(), value.clone());
            }
        }
        clear.insert("sealedCard".into(), sealed);
        let mut args = args;
        args["answer"] = Value::Object(clear);
        Ok(args)
    }

    /// The newest message of a session tree matching `pick` (the tree of
    /// `session`, the caller's own when `None`), read with `sessions get`,
    /// and the tree's root.
    fn find_card(
        &self,
        upstream: &dyn GatewayUpstream,
        session: Option<&str>,
        pick: impl Fn(&Value) -> bool,
    ) -> Option<(Value, String)> {
        let mut query = json!({ "op": "get", "messages": 100 });
        if let Some(session) = session {
            query["id"] = json!(session);
        }
        let result = upstream.call(SESSIONS_TOOL, query).ok()?;
        let tree = result_json(&result)?;
        let root = tree.pointer("/root/id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| self.root_id.clone());
        self.learn(&tree);
        let messages = tree.get("messages")?.as_array()?;
        messages.iter().rev().find(|m| pick(m)).map(|m| (m.clone(), root))
    }

    fn seal_show(&self, args: Value) -> Result<Value, String> {
        let input = ShowInput::parse(&args)?;
        // #FEED-395 (waiting-cards.json WITHDRAW): no card to build. A keyed
        // tree's reason would leave in clear (the server refuses one on a
        // sealed card), so it stays here.
        if input.withdraw.is_some() {
            let mut args = args;
            let clear = || match sealing::seal_body(&self.root_id, "") {
                Ok(_) => false,
                Err(err) => unsealed_into(&self.root_id, "exponential_show", &err).is_ok(),
            };
            if input.reason.is_some() && !clear() {
                if let Some(obj) = args.as_object_mut() {
                    obj.remove("reason");
                }
            }
            return Ok(args);
        }
        let card = build_show_card(&input)?;
        // Pictures still to upload ride the clear part as `{label}`: the
        // result's upload curls file each on that clear entry (addendum 4).
        let sealed = match self.seal_card(&self.root_id, &card) {
            Ok(sealed) => sealed,
            Err(err) => {
                unsealed_into(&self.root_id, "exponential_show", &err)?;
                return Ok(strip_picture_ids(args));
            }
        };
        let mut out = json!({ "sealedCard": sealed, "kind": card["kind"] });
        if matches!(card["kind"].as_str(), Some("question" | "plan")) {
            // The ask mirrors' text: sealed for the own tree, one copy per
            // listening tree.
            let text = ask_text(&self.session_id, &card);
            if let Ok(body) = sealing::seal_body(&self.root_id, &text) {
                out["askText"] = json!(body);
            }
            let copies: Vec<Value> = self
                .listener_copies(&self.session_id, &self.root_id, &text)
                .into_iter()
                .map(|(root, body)| json!({ "rootId": root, "body": body }))
                .collect();
            if !copies.is_empty() {
                out["listenerCopies"] = json!(copies);
            }
        }
        if let Some(replace) = args.get("replace") {
            out["replace"] = replace.clone();
        }
        if let Some(flag) = args.get("result") {
            out["result"] = flag.clone();
        }
        Ok(out)
    }

    /// #FEED-313: a run that ends without a word although computer use could
    /// not run says why: the last refusal is its summary.
    fn end_words(&self, mut args: Value) -> Value {
        let silent = args.get("summary").and_then(Value::as_str).is_none_or(|summary| summary.trim().is_empty());
        let own = args.get("id").and_then(Value::as_str).is_none_or(|id| id == self.session_id);
        if let (true, true, Some(reason)) = (silent, own, epilot::cannot_run(&self.session_id)) {
            if let Some(obj) = args.as_object_mut() {
                obj.insert("summary".to_string(), json!(format!("Computer use could not run: {reason}")));
            }
        }
        args
    }

    fn seal_end(&self, args: Value) -> Result<Value, String> {
        let args = self.end_words(args);
        let Some(summary) = args.get("summary").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(args);
        };
        let target = args.get("id").and_then(Value::as_str).unwrap_or(&self.session_id).to_string();
        let Some(root) = self.root_for(&target) else {
            unsealed("an end report", &no_root())?;
            return Ok(args);
        };
        let report = json!({ "kind": "report", "sessionId": target, "status": "ended", "final": true, "summary": summary });
        let sealed = match self.seal_card(&root, &report) {
            Ok(sealed) => sealed,
            Err(err) => {
                // #FEED-192: ending never needs encryption: a tree whose
                // report cannot be sealed still ends, its summary stays
                // here (#EDE-97: never in clear, except a clear tree).
                if err != SealError::ClearTree && !sealing::tree_clear(&root) {
                    log::warn!("gateway: an end report for {root} dropped its summary: it could not be sealed ({err})");
                    let mut bare = args;
                    if let Some(obj) = bare.as_object_mut() {
                        obj.remove("summary");
                    }
                    return Ok(bare);
                }
                unsealed("an end report", &err)?;
                return Ok(args);
            }
        };
        let copies: Vec<Value> = self
            .listeners(&target)
            .into_iter()
            .filter(|listener| listener.root_id != root)
            .filter_map(|listener| {
                let public = sealing::public_key_from_b64(listener.public_key.as_deref()?).ok()?;
                let copy = enet_core::sealed::seal_card(&public, listener.epoch?, &report).ok()?;
                Some(json!({ "rootId": listener.root_id, "sealedReport": copy }))
            })
            .collect();
        let mut out = json!({ "op": "end", "sealedReport": sealed, "copies": copies });
        // #FEED-313: the report reaches the listeners; the session's own chat
        // gets the same words as its closing message, sealed as a body.
        if let Some(body) = self.closing_body(&root, summary) {
            out["summary"] = json!(body);
        }
        if let Some(id) = args.get("id") {
            out["id"] = id.clone();
        }
        Ok(out)
    }

    /// `summary` sealed for the chat it closes, cut where its envelope would
    /// pass the server's bound on a summary (the report carries it whole).
    fn closing_body(&self, root: &str, summary: &str) -> Option<String> {
        let mut text = summary.to_string();
        loop {
            match self.seal_text(root, &text) {
                Ok(body) if body.len() <= END_SUMMARY_MAX => return Some(body),
                Ok(_) => {
                    let keep = text.chars().count() * 3 / 4;
                    if keep == 0 {
                        return None;
                    }
                    text = text.chars().take(keep).chain(['…']).collect();
                }
                Err(err) => {
                    log::warn!("gateway: the end's closing message for {root} could not be sealed ({err}); its report goes alone");
                    return None;
                }
            }
        }
    }

    /// tRPC `sessions.listeners {sessionId}`: the wake_on listener trees.
    fn listeners(&self, session_id: &str) -> Vec<Listener> {
        let Some(trpc) = &self.trpc else { return Vec::new() };
        match trpc.query_with_input::<_, Vec<Listener>>("sessions.listeners", &json!({ "sessionId": session_id })) {
            Ok(listeners) => listeners,
            Err(err) => {
                log::warn!("gateway: sessions.listeners {session_id} failed, no listener copies: {err}");
                Vec::new()
            }
        }
    }

    fn seal_escalate(&self, args: Value, upstream: &dyn GatewayUpstream) -> Result<Value, String> {
        let Some(message_id) = args.get("messageId").and_then(Value::as_str).map(str::to_string) else { return Ok(args) };
        let Some(trpc) = &self.trpc else { return Ok(args) };
        let target = match trpc.query_with_input::<_, EscalateTarget>("sessions.escalateTarget", &json!({ "messageId": message_id })) {
            Ok(target) => target.root_id,
            Err(err) => {
                log::warn!("gateway: sessions.escalateTarget failed, the escalation goes as given: {err}");
                return Ok(args);
            }
        };
        let by_id = |id: String| move |m: &Value| m.get("id").and_then(Value::as_str) == Some(id.as_str());
        let Some((mut message, mut root)) = self.find_card(upstream, None, by_id(message_id.clone())) else {
            log::info!("gateway: the card {message_id} to escalate was not readable; it goes as given");
            return Ok(args);
        };
        // An ask mirror points at the card itself (possibly in a child's
        // session of another read).
        if card_kind(&message) == Some("ask") {
            let card = message.get("card").cloned().unwrap_or_default();
            let opened = sealing::open_file_card(&root, &card).card;
            let (Some(inner), session) = (
                opened.get("messageId").and_then(Value::as_str).map(str::to_string),
                opened.get("sessionId").and_then(Value::as_str).map(str::to_string),
            ) else {
                return Ok(args);
            };
            match self.find_card(upstream, session.as_deref(), by_id(inner)) {
                Some(found) => (message, root) = found,
                None => return Ok(args),
            }
        }
        let Some(card) = message.get("card").filter(|c| c.get("sealed").is_some()) else { return Ok(args) };
        if let Some(session) = message.get("sessionId").and_then(Value::as_str) {
            root = self.root_for(session).unwrap_or(root);
        }
        // A copy in another tree holds no files of this one: the person opens
        // the card where it is.
        if sealed_files::has_files(None, Some(card)) {
            return Ok(args);
        }
        let opened = sealing::open_file_card(&root, card);
        if opened.status != MessageStatus::Opened {
            log::warn!("gateway: the card to escalate could not be opened ({})", opened.status.as_str());
            return Ok(args);
        }
        match self.seal_card(&target, &opened.card) {
            Ok(sealed) => {
                let mut args = args;
                args["sealedCard"] = sealed;
                Ok(args)
            }
            Err(err) => {
                unsealed("an escalated card", &err)?;
                Ok(args)
            }
        }
    }

    /// `{op: "suggest", sealed}`: one card envelope per card (a
    /// `suggestions` card of the tasks, a `replies` card of the replies),
    /// built here like `postSuggestions` / `postReplies` build theirs.
    fn seal_suggest(&self, args: Value) -> Result<Value, String> {
        let cards = suggestion_cards(&args)?;
        if cards.is_empty() {
            return Ok(args);
        }
        let mut sealed = Vec::new();
        for card in &cards {
            match self.seal_card(&self.root_id, card) {
                Ok(envelope) => sealed.push(envelope),
                Err(err) => {
                    unsealed("suggestions", &err)?;
                    return Ok(args);
                }
            }
        }
        let sealed = if sealed.len() == 1 { sealed.remove(0) } else { Value::Array(sealed) };
        Ok(json!({ "op": "suggest", "sealed": sealed }))
    }

    // --- open ------------------------------------------------------------

    /// Learns session → root pairs from a result (`id` + `rootId`, a tree's
    /// root and children).
    fn learn(&self, value: &Value) {
        let Some(service) = sealing::service() else { return };
        let keyring = service.keyring();
        fn walk(value: &Value, keyring: &sealing::Keyring, depth: usize) {
            if depth > 32 {
                return;
            }
            match value {
                Value::Object(obj) => {
                    // #EDE-97: a clear root (`clearTree` on its row).
                    if obj.get("clearTree") == Some(&Value::Bool(true)) {
                        if let Some(id) = obj.get("id").and_then(Value::as_str) {
                            sealing::note_clear_tree(id);
                        }
                    }
                    if let (Some(id), Some(root)) = (obj.get("id").and_then(Value::as_str), obj.get("rootId").and_then(Value::as_str)) {
                        keyring.note_root(id, root);
                    }
                    if let (Some(root), Some(children)) =
                        (obj.get("root").and_then(|r| r.get("id")).and_then(Value::as_str), obj.get("children").and_then(Value::as_array))
                    {
                        keyring.note_root(root, root);
                        for child in children.iter().filter_map(|c| c.get("id").and_then(Value::as_str)) {
                            keyring.note_root(child, root);
                        }
                    }
                    obj.values().for_each(|v| walk(v, keyring, depth + 1));
                }
                Value::Array(items) => items.iter().for_each(|v| walk(v, keyring, depth + 1)),
                _ => {}
            }
        }
        walk(value, keyring, 0);
    }

    /// Every sealed value in `value` opened; `inherited` = the root of the
    /// enclosing object.
    fn open_tree(&self, value: Value, inherited: &str, depth: usize) -> Value {
        if depth > 64 {
            return value;
        }
        match value {
            Value::String(text) if text.starts_with(SEALED_BODY_PREFIX) => {
                Value::String(sealing::open_body_text(inherited, &text).unwrap_or_else(|| sealing::LOCKED_TEXT.to_string()))
            }
            Value::Array(items) => Value::Array(items.into_iter().map(|v| self.open_tree(v, inherited, depth + 1)).collect()),
            Value::Object(obj) => {
                // A card: sealed for the tree of the row that holds it.
                if obj.contains_key("sealed") && obj.get("kind").is_some_and(Value::is_string) {
                    return open_card_for_agent(inherited, &Value::Object(obj), None, self.opens_files(inherited));
                }
                let root = obj
                    .get("rootId")
                    .and_then(Value::as_str)
                    .filter(|r| !r.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        let tree = obj.get("root").filter(|_| obj.contains_key("children"))?;
                        tree.get("id").and_then(Value::as_str).map(str::to_string)
                    })
                    .or_else(|| obj.get("sessionId").and_then(Value::as_str).and_then(|s| self.root_for(s)))
                    .unwrap_or_else(|| inherited.to_string());
                let mut out = Map::new();
                let mut title = None;
                let stored = stored_ids(&obj);
                let reach = self.opens_files(&root);
                let files_body = message_with_files(&root, &obj, stored.as_deref(), reach);
                let files = files_body.is_some() || sealed_files::has_files(None, obj.get("card"));
                for (key, value) in obj {
                    // Told for the opening only; nothing for the agent to read.
                    if files && matches!(key.as_str(), "authorId" | "authorSessionId" | "attachmentIds") {
                        continue;
                    }
                    if key == "card" && sealed_files::has_files(None, Some(&value)) {
                        out.insert(key, open_card_for_agent(&root, &value, stored.as_deref(), reach));
                        continue;
                    }
                    if let Some(text) = files_body.as_ref().filter(|_| key == "body") {
                        out.insert(key, Value::String(text.clone()));
                        continue;
                    }
                    if key == "sealedTitle" || key == "sealed_title" {
                        if let Some(text) = value.as_str().filter(|t| !t.is_empty()) {
                            title = Some(sealing::open_body_text(&root, text));
                        }
                        continue;
                    }
                    out.insert(key, self.open_tree(value, &root, depth + 1));
                }
                // An unopenable title keeps the neutral plaintext fallback.
                if let Some(Some(text)) = title {
                    out.insert("title".into(), Value::String(text));
                }
                Value::Object(out)
            }
            other => other,
        }
    }

    /// The agent-to-agent hook and the new-root / child bookkeeping after a
    /// `sessions_send` the server accepted.
    fn after_send(&self, sent: &Value, out: &Value) {
        let Some(service) = sealing::service() else { return };
        let Some(target) = out.get("sessionId").and_then(Value::as_str) else { return };
        if let Some(public) = sent.pointer("/seal/publicKey").and_then(Value::as_str) {
            let seal = self.new_roots.lock().unwrap_or_else(|p| p.into_inner()).remove(public);
            // #FEED-173: a seal is only ever a NEW root's; a send the server
            // answered with the caller's own id (a `{wakeOn}` watch) never
            // takes it over the caller's tree key. #FEED-386: neither does a
            // replayed start (`reused`): the earlier root keeps its own key.
            let reused = out.get("reused").and_then(Value::as_bool) == Some(true);
            if let Some(seal) = seal.filter(|_| target != self.session_id && !reused) {
                service.adopt(target, &seal);
                // #EXP-1483: any reader not wrapped above gets its wrap from
                // this install's next pending pass: run it now.
                service.wake();
            }
        } else if let Some(parent) = sent.get("parentId").and_then(Value::as_str) {
            if let Some(root) = self.root_for(parent) {
                service.keyring().note_root(target, &root);
            }
        }
        if let Some(root) = out.get("rootId").and_then(Value::as_str) {
            service.keyring().note_root(target, root);
        }
        // #FEED-311: a person's message is no agent-to-agent one: it reaches
        // its device over the shape.
        if self.outside {
            return;
        }
        // A message that forwards issues reaches its device over the shape,
        // with their number: the device asks for them by it.
        if sent.get("issueIds").and_then(Value::as_array).is_some_and(|ids| !ids.is_empty()) {
            return;
        }
        let deliver_to = out.get("deliverTo").filter(|v| !v.is_null()).and_then(|v| serde_json::from_value::<DeliverTo>(v.clone()).ok());
        let message_id = out.get("messageId").and_then(Value::as_str);
        let (Some(deliver_to), Some(message_id)) = (deliver_to, message_id) else { return };
        let message = MessageRow {
            id: message_id.to_string(),
            conversation_id: out.get("conversationId").and_then(Value::as_str).unwrap_or_default().to_string(),
            session_id: target.to_string(),
            root_id: out.get("rootId").and_then(Value::as_str).map(str::to_string).or_else(|| self.root_for(target)),
            author_kind: Some("session".to_string()),
            body: sent.get("text").and_then(Value::as_str).map(str::to_string),
            card: sent.get("sealedCard").cloned(),
            author_session_id: Some(self.session_id.clone()),
            created_at: Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
            ..Default::default()
        };
        service.deliver_direct(&deliver_to, &message);
    }
}

impl SealingTransform {
    /// Whether this session's agent can open the files of `root`'s chat: its
    /// own chat's, and another's only [`Self::with_other_chats`]. Without, the
    /// texts of another read, without their files.
    pub(crate) fn opens_files(&self, root: &str) -> bool {
        self.files.is_some() && (self.other_chats || root == self.root_id)
    }

    /// `attachments get` of a file the server can't read: the path of its
    /// opened copy, or the line that it does not open. `None` = nobody says
    /// that it is encrypted: the server's answer (`refusal`) stands.
    fn sealed_attachment(&self, args: &Value, refusal: &Value) -> Option<Value> {
        let id = args.get("id").and_then(Value::as_str)?;
        let files = self.files.as_ref()?;
        // The server says so only to a caller that may read the file's chat.
        let encrypted = refusal.pointer("/content/0/text").and_then(Value::as_str).is_some_and(|text| text.starts_with(ENCRYPTED));
        let copy = if encrypted && self.other_chats { files.local_copy_of_any_chat(id) } else { files.local_copy(id) };
        let file = match copy {
            Ok(file) => file,
            Err(err) => {
                log::warn!("gateway: attachment {id} has no opened copy: {err}");
                return (encrypted || files.knows(id)).then(|| {
                    json!({ "content": [{ "type": "text", "text": enet_core::sealed_message::FILES_REFUSED_TEXT }], "isError": true })
                });
            }
        };
        let answer = json!({
            "id": id,
            "filename": file.name,
            "contentType": file.content_type,
            "sizeBytes": file.size,
            "path": file.path,
        });
        Some(json!({ "content": [{ "type": "text", "text": answer.to_string() }] }))
    }
}

impl GatewayTransform for SealingTransform {
    /// #EXP-2341: the history switch header, re-read per request.
    fn upstream_headers(&self) -> Vec<(String, String)> {
        history_headers(history_index::history::shared_index().is_some())
    }

    fn request(&self, tool: &str, args: Value) -> Result<Value, String> {
        let op = args.get("op").and_then(Value::as_str).unwrap_or_default().to_string();
        match (tool, op.as_str()) {
            (SEND_TOOL, _) => self.seal_send(args, None),
            (SHOW_TOOL, _) => self.seal_show(args),
            (SESSIONS_TOOL | SESSIONS_WRITE_TOOL, "end") => self.seal_end(args),
            (SELF_TOOL, "suggest") => self.seal_suggest(args),
            (SESSIONS_TOOL, HISTORY_OP) => self.history_up(args),
            _ => Ok(args),
        }
    }

    fn request_with(&self, tool: &str, args: Value, upstream: &dyn GatewayUpstream) -> Result<Value, String> {
        let op = args.get("op").and_then(Value::as_str).unwrap_or_default().to_string();
        if self.outside {
            self.check_outside(tool, &op, &args)?;
        }
        match (tool, op.as_str()) {
            (SEND_TOOL, _) => {
                let args = if args.get("answer").is_some_and(Value::is_object) && args.get("sessionId").is_some() {
                    self.seal_answer(args, upstream)?
                } else {
                    args
                };
                self.seal_send(args, Some(upstream))
            }
            (SESSIONS_TOOL | SESSIONS_WRITE_TOOL, "escalate") => self.seal_escalate(args, upstream),
            _ => self.request(tool, args),
        }
    }

    fn result(&self, tool: &str, args_sent: &Value, mut result: Value) -> Value {
        let failed = result.get("isError") == Some(&Value::Bool(true));
        if tool == SESSIONS_TOOL && args_sent.get("op").and_then(Value::as_str) == Some(HISTORY_OP) {
            let ms = self.history_elapsed(args_sent);
            let mode = history_index::history::parse(args_sent).ok().map(|args| args.mode);
            if failed {
                self.take_fanout(args_sent);
                let outcome = HistoryOutcome::Error(HistoryError::Server);
                self.count_history(HistoryCall { mode, ms, outcome, cross_device: false });
            } else {
                let out = self.history_result(args_sent, result);
                let text = out.pointer("/content/0/text").and_then(Value::as_str).unwrap_or_default();
                let (outcome, cross_device) = if out.get("isError") == Some(&Value::Bool(true)) {
                    (HistoryOutcome::Error(HistoryError::of(text, HistoryError::Index)), false)
                } else {
                    match (mode, serde_json::from_str::<Value>(text)) {
                        (Some(mode), Ok(answer)) => crate::history_stats::outcome_of(mode, args_sent, &answer),
                        _ => (HistoryOutcome::Error(HistoryError::Index), false),
                    }
                };
                self.count_history(HistoryCall { mode, ms, outcome, cross_device });
                return out;
            }
        }
        if failed && tool == ATTACHMENTS_TOOL && args_sent.get("op").and_then(Value::as_str) == Some("get") {
            if let Some(answer) = self.sealed_attachment(args_sent, &result) {
                return answer;
            }
        }
        // #EXP-2123 (`keyMaker`): the server refused a new root's inline key
        // (this install waits for approval): the send failed with the
        // no-key refusal, never the raw text; its seal is dropped.
        if failed && tool == SEND_TOOL && args_sent.get("seal").is_some() {
            if let Some(items) = result.get_mut("content").and_then(Value::as_array_mut) {
                for item in items.iter_mut() {
                    if item.get("text").and_then(Value::as_str).is_some_and(enet_core::key_maker::is_key_maker_refusal) {
                        item["text"] = Value::String(sealing::NO_KEY_REFUSAL.to_string());
                    }
                }
            }
            if let Some(public) = args_sent.pointer("/seal/publicKey").and_then(Value::as_str) {
                self.new_roots.lock().unwrap_or_else(|p| p.into_inner()).remove(public);
            }
        }
        if let Some(items) = result.get_mut("content").and_then(Value::as_array_mut) {
            for item in items.iter_mut() {
                if item.get("type").and_then(Value::as_str) != Some("text") {
                    continue;
                }
                let Some(text) = item.get("text").and_then(Value::as_str).map(str::to_string) else { continue };
                if let Ok(parsed) = serde_json::from_str::<Value>(&text) {
                    if !parsed.is_object() && !parsed.is_array() && !parsed.is_string() {
                        continue;
                    }
                    self.learn(&parsed);
                    if !failed && tool == SEND_TOOL {
                        self.after_send(args_sent, &parsed);
                    }
                    let opened = self.open_tree(parsed, &self.root_id, 0);
                    let rendered = if text.contains('\n') {
                        serde_json::to_string_pretty(&opened)
                    } else {
                        serde_json::to_string(&opened)
                    };
                    if let Ok(rendered) = rendered {
                        item["text"] = Value::String(rendered);
                    }
                } else if text.starts_with(SEALED_BODY_PREFIX) {
                    item["text"] = self.open_tree(Value::String(text), &self.root_id, 0);
                }
            }
        }
        if let Some(structured) = result.get_mut("structuredContent") {
            let taken = std::mem::take(structured);
            *structured = self.open_tree(taken, &self.root_id, 0);
        }
        result
    }
}

/// #EXP-2341: the sessions noun's op the gateway answers from the device.
pub const HISTORY_OP: &str = "history";

/// #EXP-2341 (`sessions-history.json` `surface`): the header that tells the
/// server this device keeps a history index, so it lists the `history` op.
pub const HISTORY_HEADER: &str = "X-Exp-History-Index";
pub const HISTORY_HEADER_ON: &str = "on";

/// The headers every forwarded request carries for the history index:
/// the switch header while this host keeps one, else none.
pub fn history_headers(index_present: bool) -> Vec<(String, String)> {
    if index_present {
        vec![(HISTORY_HEADER.to_string(), HISTORY_HEADER_ON.to_string())]
    } else {
        Vec::new()
    }
}

use crate::history_stats::{Call as HistoryCall, ErrorKind as HistoryError, Outcome as HistoryOutcome};

impl SealingTransform {
    /// [`history_request`], counted when refused and timed when sent.
    fn history_up(&self, args: Value) -> Result<Value, String> {
        let mode = history_index::history::parse(&args).ok().map(|args| args.mode);
        match self.history_request(args) {
            Ok(sent) => {
                let mut calls = self.history.lock().unwrap_or_else(|p| p.into_inner());
                if calls.started.len() >= HISTORY_IN_FLIGHT {
                    calls.started.remove(0);
                }
                calls.started.push((sent.to_string(), std::time::Instant::now()));
                Ok(sent)
            }
            Err(text) => {
                let outcome = HistoryOutcome::Error(HistoryError::of(&text, HistoryError::Invalid));
                self.count_history(HistoryCall { mode, ms: None, outcome, cross_device: false });
                Err(text)
            }
        }
    }

    /// Milliseconds since `args_sent` went up (None when it never did here).
    fn history_elapsed(&self, args_sent: &Value) -> Option<u64> {
        let key = args_sent.to_string();
        let mut calls = self.history.lock().unwrap_or_else(|p| p.into_inner());
        let at = calls.started.iter().position(|(sent, _)| *sent == key)?;
        let (_, started) = calls.started.remove(at);
        Some(started.elapsed().as_millis() as u64)
    }

    /// Adds one call to the host's counters (`history_stats`).
    fn count_history(&self, call: HistoryCall) {
        let mut calls = self.history.lock().unwrap_or_else(|p| p.into_inner());
        crate::history_stats::record(&call, &mut calls.seen);
    }
}

/// The `history` calls kept waiting for their result at most.
const HISTORY_CALLS_MAX: usize = 32;

/// #EXP-2343 (`sessions-history.json` `fanout`): one `history` call that
/// asked the owner's other devices.
struct FanoutCall {
    /// The peers that answered the reach phase, with their reach.
    answered: Vec<(history_index::fanout::Peer, Vec<String>)>,
    /// The deviceIds that did not.
    unreached: Vec<String>,
    /// A read or query sent to ONE other device (nothing answered here).
    remote: bool,
}

impl SealingTransform {
    /// The `history` call on its way up: checked, `reach` = the sessions the
    /// device index could answer from (an agent's own `reach` is dropped),
    /// then (#EXP-2343) each other device's of the owner, asked over eNet.
    /// No index on this host: a search still asks the server for its own
    /// hits; read and query are refused; nothing fans out.
    fn history_request(&self, mut args: Value) -> Result<Value, String> {
        use history_index::fanout;
        use history_index::history;
        let parsed = history::parse(&args)?;
        let device = args.get("device").and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty()).map(str::to_string);
        if let Some(obj) = args.as_object_mut() {
            obj.remove("reach");
            obj.remove("device");
        }
        let index = history::shared_index();
        let carrier = index.as_ref().and_then(|_| crate::history_peers::carrier());
        let (own, peers) = match &carrier {
            Some(carrier) => crate::history_peers::peers(carrier.as_ref(), device.as_deref()),
            None => (None, Vec::new()),
        };
        let remote = device.as_deref().is_some_and(|device| Some(device) != own.as_deref());
        if let (true, Some(device)) = (remote && peers.is_empty(), device.as_deref()) {
            return Err(fanout::unreached_error(device));
        }
        let local = if remote {
            Vec::new()
        } else {
            let Some(path) = index else {
                return match parsed.mode {
                    history::Mode::Search => Ok(args),
                    _ => Err(format!("history {}: this device keeps no history index.", parsed.mode.as_str())),
                };
            };
            let conn = history::open_read_only(&path).map_err(|err| format!("history: the index could not be opened ({err})."))?;
            history::reach(&conn, &parsed)?
        };
        let asked = if parsed.mode == history::Mode::Search || remote { peers } else { Vec::new() };
        let mut call = FanoutCall { answered: Vec::new(), unreached: Vec::new(), remote };
        if let Some(carrier) = carrier.filter(|_| !asked.is_empty()) {
            let asks = asked.iter().map(|peer| (peer.clone(), crate::history_peers::reach_ask(&args))).collect();
            let said = crate::history_peers::ask_all(carrier.as_ref(), &self.session_id, asks);
            for (peer, said) in asked.into_iter().zip(said) {
                let reach = said.as_ref().and_then(|said| said.get("reach")).and_then(Value::as_array);
                match (reach, said.as_ref().and_then(|said| said.get("error")).and_then(Value::as_str)) {
                    (Some(ids), _) => {
                        let ids = ids.iter().filter_map(Value::as_str).map(str::to_string).collect();
                        call.answered.push((peer, ids));
                    }
                    (None, Some(error)) if remote => return Err(error.to_string()),
                    _ if remote => return Err(fanout::unreached_error(&peer.device_id)),
                    _ => call.unreached.push(peer.device_id),
                }
            }
        }
        let peer_reach: Vec<Vec<String>> = call.answered.iter().map(|(_, reach)| reach.clone()).collect();
        args["reach"] = json!(fanout::reach_of(&local, &peer_reach));
        if !call.answered.is_empty() || !call.unreached.is_empty() {
            let mut calls = self.history_calls.lock().unwrap_or_else(|p| p.into_inner());
            if calls.len() >= HISTORY_CALLS_MAX {
                calls.remove(0);
            }
            calls.push((args.to_string(), call));
        }
        Ok(args)
    }

    /// The fan-out of the call sent up as `args_sent`, if it asked any device.
    fn take_fanout(&self, args_sent: &Value) -> Option<FanoutCall> {
        let key = args_sent.to_string();
        let mut calls = self.history_calls.lock().unwrap_or_else(|p| p.into_inner());
        calls.iter().position(|(sent, _)| *sent == key).map(|at| calls.remove(at).1)
    }

    /// The `history` result on its way back: the device's answer over the
    /// sessions the server kept (`sessions-history.json` `device`), merged
    /// with every other device's that answered (`fanout`).
    fn history_result(&self, args_sent: &Value, result: Value) -> Value {
        use history_index::fanout::{self, PeerAnswer};
        use history_index::history;
        let Some(server) = result_json(&result) else { return result };
        let call = self.take_fanout(args_sent);
        let answer = (|| {
            let parsed = history::parse(args_sent)?;
            let Some(call) = call else {
                if args_sent.get("reach").is_none() {
                    return Ok(history::without_index(server));
                }
                return local_history(&parsed, &server);
            };
            let local = match (call.remote, parsed.mode) {
                (false, _) => Some(local_history(&parsed, &server)?),
                // A remote search still shows the server's own hits.
                (true, history::Mode::Search) => {
                    let mut own = server.clone();
                    if let Some(o) = own.as_object_mut() {
                        o.remove("reach");
                    }
                    Some(own)
                }
                (true, _) => None,
            };
            let kept: HashSet<&str> =
                server.get("reach").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            let mut asks = Vec::new();
            for (peer, reach) in &call.answered {
                let theirs: Vec<String> = reach.iter().filter(|id| kept.contains(id.as_str())).cloned().collect();
                // A search skips a device the server kept nothing of; a remote
                // read or query asks it anyway (its own refusal is the answer).
                if theirs.is_empty() && !call.remote {
                    continue;
                }
                asks.push((peer.clone(), crate::history_peers::answer_ask(&strip_history_args(args_sent), &theirs)));
            }
            let said = match crate::history_peers::carrier() {
                Some(carrier) => crate::history_peers::ask_all(carrier.as_ref(), &self.session_id, asks.clone()),
                None => vec![None; asks.len()],
            };
            let mut peers: Vec<(String, PeerAnswer)> = asks
                .into_iter()
                .zip(said)
                .map(|((peer, _), said)| {
                    let said = match said {
                        Some(said) => match (said.get("answer"), said.get("error").and_then(Value::as_str)) {
                            (Some(answer), _) => PeerAnswer::Answer(answer.clone()),
                            (None, Some(error)) => PeerAnswer::Error(error.to_string()),
                            _ => PeerAnswer::Silent,
                        },
                        None => PeerAnswer::Silent,
                    };
                    (peer.device_id, said)
                })
                .collect();
            peers.extend(call.unreached.into_iter().map(|device| (device, PeerAnswer::Silent)));
            fanout::merge(parsed.mode, parsed.limit, local, &peers)
        })();
        match answer {
            Ok(out) => json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&out).unwrap_or_default() }] }),
            Err(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
        }
    }
}

/// This device's index answer over the sessions the server kept.
fn local_history(parsed: &history_index::history::Args, server: &Value) -> Result<Value, String> {
    use history_index::history;
    let path = history::shared_index().ok_or_else(|| history::NO_INDEX.to_string())?;
    let mut conn = history::open_read_only(&path).map_err(|err| format!("history: the index could not be opened ({err})."))?;
    history::answer(&mut conn, parsed, server)
}

/// The agent's arguments as a peer gets them: never `reach` or `device`.
fn strip_history_args(args: &Value) -> Value {
    let mut args = args.clone();
    if let Some(obj) = args.as_object_mut() {
        obj.remove("reach");
        obj.remove("device");
    }
    args
}

/// #FEED-311: a session's own tool, called by a client that is no session.
pub const OUTSIDE_SESSION_TOOL: &str = "Only an Exponential session can call this tool; nothing was sent.";

/// #FEED-311: an outside client's send on an install that waits for approval.
fn outside_waiting(code: Option<&str>) -> String {
    log::warn!("gateway: a local client's send was refused: this install waits for approval");
    let code = code.map(|code| format!(" · {code}")).unwrap_or_default();
    format!("This device waits for approval{code}. Nothing was sent. Approve it under Needs you on a device you already use, then send again.")
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listener {
    root_id: String,
    /// Null for a keyless tree (its listeners get the neutral line).
    epoch: Option<u32>,
    public_key: Option<String>,
}

/// `sessions.sendTarget`: null root = the send creates it; null key = keyless.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendTarget {
    root_id: Option<String>,
    epoch: Option<u32>,
    public_key: Option<String>,
    brief: Option<String>,
    /// #EDE-97: an outside MCP client's conversation (absent = not).
    #[serde(default)]
    clear_tree: bool,
    /// #EXP-1950: a signed wrap that names the key (R3); absent on an older server.
    #[serde(default)]
    vouch: Option<Value>,
}

impl SendTarget {
    /// The conversation's root when it is known to be keyed: the server
    /// names its key, or this process learned it from the synced rows.
    fn keyed_root(&self) -> Option<String> {
        let root = self.root_id.as_deref()?;
        (self.epoch.is_some() && self.public_key.is_some() || sealing::tree_keyed(root)).then(|| root.to_string())
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct EscalateTarget {
    root_id: String,
}

/// EXP-1472 / #EDE-97: what to do with content that could not be sealed:
/// only a clear tree takes it as given (`Ok`); otherwise the call fails
/// with the reason and nothing is sent (no key holder = what to do).
fn unsealed(what: &str, err: &SealError) -> Result<(), String> {
    match err {
        SealError::ClearTree => Ok(()),
        SealError::NoService => Err(no_holder("", what, "")),
        SealError::KeyMakerWaits => {
            log::warn!("gateway: {what} not sent: this install waits for approval and makes no chat key");
            Err(sealing::NO_KEY_REFUSAL.to_string())
        }
        err => Err(refused(what, err)),
    }
}

/// #FEED-185: [`unsealed`] for content bound for `root` (a clear root goes
/// as given even when the error came from elsewhere).
fn unsealed_into(root: &str, what: &str, err: &SealError) -> Result<(), String> {
    if sealing::tree_clear(root) {
        return Ok(());
    }
    match err {
        SealError::NoService => Err(no_holder(root, what, "")),
        err => unsealed(what, err),
    }
}

/// #FEED-185: the agent-facing error of content bound for the keyed tree
/// `root` with no key holder in this process (logged).
fn no_holder(root: &str, what: &str, or: &str) -> String {
    log::warn!("gateway: {what} not sent: no key holder runs to seal it (tree {root})");
    let or = if or.is_empty() { String::new() } else { format!(" {or}.") };
    format!("{what} was not sent: {}. Nothing left this device.{or}", SealError::NoHolder)
}

/// The agent-facing error of content refused unsealed (logged).
fn refused(what: &str, err: &dyn std::fmt::Display) -> String {
    log::warn!("gateway: {what} not sent: it could not be sealed: {err}");
    format!("{what} was not sent: it could not be encrypted ({err}). Nothing left this device; try again in a moment.")
}

/// #EXP-2389: a short (prefix) session id: 4 to 35 hex digits and dashes,
/// not a full 36-character UUID.
fn is_short_id(id: &str) -> bool {
    (4..36).contains(&id.len())
        && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        && id.chars().any(|c| c.is_ascii_hexdigit())
}

/// Why a session's root is unknown: no key holder at all, or a lookup miss.
/// #FEED-386: the key of this daemon's start digests: random per process,
/// never leaves it (a retry within the replay window runs in the same one).
/// Its own key: SHA-256 over a label and two v4 UUIDs (244 bits from the
/// OS's random source), never another key's material.
fn start_digest_key() -> &'static [u8; 32] {
    static KEY: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();
    KEY.get_or_init(|| {
        use sha2::{Digest, Sha256};
        Sha256::new()
            .chain_update(b"exp start-digest key v2")
            .chain_update(uuid::Uuid::new_v4().as_bytes())
            .chain_update(uuid::Uuid::new_v4().as_bytes())
            .finalize()
            .into()
    })
}

/// #FEED-386: HMAC-SHA256(key, caller ‖ text ‖ name), hex: the server
/// compares it in place of a sealed new root's text and name (trimmed like
/// the server's plaintext; a blank one = none). Each part is length-prefixed
/// (u64 big-endian), so no text or name can shift a boundary.
fn start_digest(key: &[u8; 32], caller: &str, text: Option<&str>, name: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let part = |v: Option<&str>| v.map(str::trim).unwrap_or("").to_string();
    let mut message = b"feed386-v2".to_vec();
    for field in [caller.to_string(), part(text), part(name)] {
        message.extend_from_slice(&(field.len() as u64).to_be_bytes());
        message.extend_from_slice(field.as_bytes());
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for (i, b) in key.iter().enumerate() {
        ipad[i] ^= b;
        opad[i] ^= b;
    }
    let inner = Sha256::new().chain_update(ipad).chain_update(&message).finalize();
    let outer = Sha256::new().chain_update(opad).chain_update(inner).finalize();
    outer.iter().map(|b| format!("{b:02x}")).collect()
}

fn no_root() -> SealError {
    match sealing::sealer() {
        Ok(_) => SealError::UnknownRoot,
        Err(err) => err,
    }
}

fn card_kind(message: &Value) -> Option<&str> {
    message.get("card")?.get("kind")?.as_str()
}

/// An MCP call result's JSON: `structuredContent`, else the first text
/// content parsed.
fn result_json(result: &Value) -> Option<Value> {
    if let Some(structured) = result.get("structuredContent").filter(|v| !v.is_null()) {
        return Some(structured.clone());
    }
    let text = result.get("content")?.as_array()?.iter().find_map(|item| item.get("text")?.as_str())?;
    serde_json::from_str(text).ok()
}

/// The agent-facing card: opened (`sealing::open_file_card`: a sealed picture
/// uploaded after sealing takes its clear entry's attachmentId, addendum 4),
/// or its clear part with the placeholder.
/// `reach` = this session may open the files of `root`'s chat.
fn open_card_for_agent(root: &str, card: &Value, stored: Option<&[String]>, reach: bool) -> Value {
    let mut opened = sealing::open_file_card(root, card);
    opened.files = opened.files.filter(|files| reach || files.is_empty());
    let readable = matches!(opened.status, MessageStatus::Opened | MessageStatus::Plain);
    let (mut out, _) = sealed_files::agent_card(root, opened, stored);
    if !readable {
        out["locked"] = Value::String(sealing::LOCKED_TEXT.to_string());
    }
    out
}

/// A message object's attachment ids (`None` = a server that leaves them out).
fn stored_ids(message: &Map<String, Value>) -> Option<Vec<String>> {
    serde_json::from_value(message.get("attachmentIds")?.clone()).ok()
}

/// The text of a message object (`sessions get`) whose body carries files;
/// `None` = its body is another. What the object does not say of the row
/// (an older server leaves the author's session out) is not compared.
fn message_with_files(root: &str, message: &Map<String, Value>, stored: Option<&[String]>, reach: bool) -> Option<String> {
    let text = |key: &str| message.get(key).and_then(Value::as_str).map(str::to_string);
    let body = text("body").filter(|body| sealed_files::has_files(Some(body), None))?;
    let row = SealedRow {
        root_id: root.to_string(),
        author_kind: text("authorKind").unwrap_or_default(),
        author_id: text("authorId"),
        author_session_id: text("authorSessionId"),
    };
    let mut opened = sealing::open_file_body(&row, &body);
    opened.files = opened.files.filter(|files| reach || files.is_empty());
    Some(sealed_files::agent_text(root, opened, stored).unwrap_or_else(|| sealing::LOCKED_TEXT.to_string()))
}

/// The show arguments without the gateway-only picture `attachmentId`s
/// (the server's plaintext schema is strict).
fn strip_picture_ids(mut args: Value) -> Value {
    if let Some(pictures) = args.get_mut("pictures").and_then(Value::as_array_mut) {
        for picture in pictures.iter_mut().filter_map(Value::as_object_mut) {
            picture.remove("attachmentId");
        }
    }
    args
}

/// The `#IDENT` issue references of a text (`#EXP-12`), in order, once.
pub fn issue_refs(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let boundary = i == 0 || !(chars[i - 1].is_alphanumeric() || matches!(chars[i - 1], '_' | '/' | '#' | '&'));
        if chars[i] == '#' && boundary {
            let start = i + 1;
            let mut j = start;
            while j < chars.len() && (chars[j].is_ascii_uppercase() || (j > start && chars[j].is_ascii_digit())) {
                j += 1;
            }
            if j > start && j < chars.len() && chars[j] == '-' {
                let digits = j + 1;
                let mut k = digits;
                while k < chars.len() && chars[k].is_ascii_digit() {
                    k += 1;
                }
                let tail_ok = k == chars.len() || !(chars[k].is_alphanumeric() || chars[k] == '_');
                if k > digits && tail_ok {
                    let ident: String = chars[start..k].iter().collect();
                    if !out.contains(&ident) {
                        out.push(ident);
                    }
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// `sessions.send`'s cap on the issues a message names.
const REF_ISSUES_MAX: usize = 30;

/// The text's `#IDENT` refs resolved to issue ids (`issues get`); refs
/// that do not resolve are skipped.
fn resolve_issue_refs(upstream: &dyn GatewayUpstream, text: &str) -> Vec<String> {
    issue_refs(text)
        .into_iter()
        .take(REF_ISSUES_MAX)
        .filter_map(|ident| {
            let result = upstream.call("exponential_issues", json!({ "op": "get", "id": ident })).ok()?;
            if result.get("isError") == Some(&Value::Bool(true)) {
                return None;
            }
            let issue = result_json(&result)?;
            issue.get("id").or_else(|| issue.pointer("/issue/id")).and_then(Value::as_str).map(str::to_string)
        })
        .collect()
}

/// `suggestions` / `replies` cards of `sessions_suggest {tasks, replies}`
/// (the shapes `postSuggestions` / `postReplies` post, ids minted here).
fn suggestion_cards(args: &Value) -> Result<Vec<Value>, String> {
    let mut cards = Vec::new();
    if let Some(tasks) = args.get("tasks").and_then(Value::as_array).filter(|t| !t.is_empty()) {
        if tasks.len() > 10 {
            return Err("Suggest 1 to 10 tasks".into());
        }
        let mut items = Vec::new();
        for task in tasks {
            let title = task.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
            let text = task.get("text").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
            let (Some(title), Some(text)) = (title, text) else {
                return Err("every task needs a title and a text".into());
            };
            let mut item = json!({ "id": uuid::Uuid::new_v4().to_string(), "title": title, "text": text });
            if let Some(ids) = task.get("issueIds").and_then(Value::as_array).filter(|i| !i.is_empty()) {
                item["issueIds"] = Value::Array(ids.clone());
            }
            items.push(item);
        }
        cards.push(json!({ "kind": "suggestions", "items": items }));
    }
    if let Some(replies) = args.get("replies").and_then(Value::as_array).filter(|r| !r.is_empty()) {
        if replies.len() > 6 {
            return Err("Offer 1 to 6 replies".into());
        }
        let items: Vec<Value> = replies
            .iter()
            .filter_map(|r| r.as_str().map(str::trim).filter(|r| !r.is_empty()))
            .map(|text| json!({ "id": uuid::Uuid::new_v4().to_string(), "text": text }))
            .collect();
        cards.push(json!({ "kind": "replies", "items": items }));
    }
    Ok(cards)
}

const ASK_QUESTION_LEAD: &str = "Asks: ";
const ASK_PLAN_LEAD: &str = "Proposes a plan:";
const ASK_PLAN_MAX: usize = 2000;

/// `askText` of `lib/sessions/bus.ts`: what a listener's agent reads for
/// the asking session's open card.
pub fn ask_text(session_id: &str, card: &Value) -> String {
    let send = format!("exponential_sessions_send({{sessionId: \"{session_id}\", answer: {{…}}}})");
    if card["kind"] == "question" {
        let options: Vec<&str> = card.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let mut flags = Vec::new();
        if card.get("multi") == Some(&Value::Bool(true)) {
            flags.push("several allowed");
        }
        if card.get("custom") != Some(&Value::Bool(false)) {
            flags.push("free text allowed");
        }
        let mut lines = vec![format!("{ASK_QUESTION_LEAD}{}", card["question"].as_str().unwrap_or_default())];
        if !options.is_empty() {
            let flags = if flags.is_empty() { String::new() } else { format!(" ({})", flags.join(", ")) };
            lines.push(format!("Options: {}{flags}", options.join(" | ")));
        }
        lines.push(format!(
            "Answer with {send} where answer = {{answers: [\"<option>\"]}} or {{answer: \"<text>\"}} if you know it; otherwise end your turn, a person answers in the card."
        ));
        return lines.join("\n");
    }
    // #EXP-2296: the pages as one markdown and their questions (`askText`).
    let plan = domain::plan_card::plan_markdown(card);
    let clipped = if plan.chars().count() > ASK_PLAN_MAX {
        format!("{}…", plan.chars().take(ASK_PLAN_MAX - 1).collect::<String>().trim_end())
    } else {
        plan
    };
    let questions: Vec<String> = domain::plan_card::plan_questions(card)
        .iter()
        .map(|q| {
            let labels: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
            format!("- {}: {} ({})", q.id, q.prompt, labels.join(" | "))
        })
        .collect();
    let mut blocks = vec![ASK_PLAN_LEAD.to_string(), clipped];
    if !questions.is_empty() {
        blocks.push(format!("Questions:\n{}", questions.join("\n")));
    }
    blocks.push(format!(
        "Decide with {send} where answer = {{decision: \"approved\" | \"rejected\", answers: {{\"<question id>\": [\"<option>\"]}}, feedback: \"<text>\"}} if it is yours to decide; otherwise end your turn, a person decides in the card."
    ));
    blocks.join("\n\n")
}

// --- the answered card (port of lib/sessions/card-answer.ts) --------------

const ANSWER_JOINER: &str = ", ";

fn answer_issue_copy(issue: &str) -> String {
    match issue {
        "decision" => "Pick a decision",
        "missing" => "Answer every question to approve",
        "multi" => "This question takes one answer",
        _ => "Pick one of the options",
    }
    .to_string()
}

fn picks(labels: &Value) -> Vec<String> {
    labels
        .as_array()
        .map(|labels| labels.iter().filter_map(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

fn option_issue(labels: &[String], multi: bool, custom: bool, picked: &[String]) -> Option<&'static str> {
    if !multi && picked.len() > 1 {
        return Some("multi");
    }
    if !custom && picked.iter().any(|p| !labels.iter().any(|l| l.trim() == p)) {
        return Some("unknown");
    }
    None
}

/// `answerIssue` of `@exp/domain-contract/plan-card`.
fn answer_issue(card: &Value, input: &Map<String, Value>) -> Option<&'static str> {
    let flag = |v: &Value, key: &str| v.get(key) == Some(&Value::Bool(true));
    if card["kind"] == "plan" {
        let decision = input.get("decision").and_then(Value::as_str);
        if !matches!(decision, Some("approved" | "rejected")) {
            return Some("decision");
        }
        let empty = Map::new();
        let answers = input.get("answers").and_then(Value::as_object).unwrap_or(&empty);
        // #EXP-2296: the pages' questions in page order (`planQuestions`).
        let questions = domain::plan_card::plan_questions(card);
        for id in answers.keys() {
            if !questions.iter().any(|q| q.id == *id) {
                return Some("unknown");
            }
        }
        for question in &questions {
            let picked = answers.get(&question.id).map(picks).unwrap_or_default();
            if picked.is_empty() {
                if decision == Some("approved") {
                    return Some("missing");
                }
                continue;
            }
            let labels: Vec<String> = question.options.iter().map(|o| o.label.clone()).collect();
            if let Some(issue) = option_issue(&labels, question.multi, question.custom, &picked) {
                return Some(issue);
            }
        }
        return None;
    }
    let picked = match input.get("answers") {
        Some(answers) if answers.is_array() => picks(answers),
        _ => input.get("answer").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty()).map(|a| vec![a.to_string()]).unwrap_or_default(),
    };
    if picked.is_empty() {
        return Some("missing");
    }
    let labels: Vec<String> = card
        .get("options")
        .and_then(Value::as_array)
        .map(|o| o.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    option_issue(&labels, flag(card, "multi"), card.get("custom") != Some(&Value::Bool(false)), &picked)
}

/// `answeredCard`: the card with its answer (question) or decision +
/// answers + feedback (plan) in it.
pub fn answered_card(card: &Value, input: &Map<String, Value>) -> Result<Value, String> {
    let kind = card.get("kind").and_then(Value::as_str);
    if !matches!(kind, Some("question" | "plan")) {
        return Err("This message asks nothing".into());
    }
    if let Some(issue) = answer_issue(card, input) {
        return Err(answer_issue_copy(issue));
    }
    let surface_data = input.get("surfaceData").filter(|v| !v.is_null()).cloned();
    if surface_data.as_ref().is_some_and(|d| d.to_string().len() > PLAN_CARD_SURFACE_MAX_BYTES) {
        return Err(format!("The form data is larger than {PLAN_CARD_SURFACE_MAX_BYTES} bytes"));
    }
    let mut out = card.clone();
    if kind == Some("question") {
        let labels = input.get("answers").filter(|a| a.is_array()).map(picks).unwrap_or_default();
        let answers =
            if labels.is_empty() { vec![input.get("answer").and_then(Value::as_str).unwrap_or_default().trim().to_string()] } else { labels.clone() };
        out["answer"] = json!(if labels.is_empty() { answers[0].clone() } else { labels.join(ANSWER_JOINER) });
        out["answers"] = json!(answers);
    } else {
        let decision = input.get("decision").and_then(Value::as_str).unwrap_or_default();
        out["decision"] = json!(decision);
        out["fresh"] = json!(decision == "approved" && input.get("fresh") == Some(&Value::Bool(true)));
        let feedback = input.get("feedback").and_then(Value::as_str).map(str::trim).filter(|f| !f.is_empty());
        out["feedback"] = feedback.map(|f| json!(f)).unwrap_or(Value::Null);
        if let Some(answers) = input.get("answers").and_then(Value::as_object) {
            let mut picked = Map::new();
            for (id, labels) in answers {
                let labels = picks(labels);
                if !labels.is_empty() {
                    picked.insert(id.clone(), json!(labels));
                }
            }
            out["answers"] = Value::Object(picked);
        }
    }
    if let Some(data) = surface_data {
        out["surfaceData"] = data;
    }
    Ok(out)
}

// --- the show card (port of lib/sessions/plan.ts + the show tool) --------

pub const PLAN_CARD_PICTURES_MAX: usize = 10;
pub const PLAN_CARD_DESCRIPTION_MAX: usize = 2000;
pub const PLAN_CARD_SURFACE_MAX_BYTES: usize = 65536;
pub const PLAN_CARD_SURFACE_MAX_COMPONENTS: usize = 200;
pub const PLAN_CARD_PROMPT_MAX: usize = 500;
pub const PLAN_CARD_LABEL_MAX: usize = 500;
pub const PLAN_CARD_LABEL_KEY_MAX: usize = 64;
pub const PLAN_CARD_QUESTIONS_MAX: usize = 10;
pub const PLAN_CARD_PAGES_MAX: usize = 20;
pub const PLAN_CARD_OPTIONS_MAX: usize = 12;
pub const QUESTION_CARD_OPTIONS_MAX: usize = 50;
pub const MESSAGE_BODY_MAX: usize = 65536;
pub const SURFACE_CARD_TITLE_MAX: usize = 200;
const PLAN_CARD_UPLOAD_SCHEME: &str = "upload:";

pub const SHOW_CARD_ROOT_ERROR: &str = "surface root must not be a Card: the chat already draws each surface in a card. Use a Stack/List root with real components (Row, Badge, StatTile, Table, Button…).";
pub const SHOW_TEXT_ONLY_ERROR: &str = "this surface is text only. Send it as a plain message instead.";

#[derive(Debug, Clone, Default)]
pub struct PictureInput {
    pub label: String,
    pub caption: Option<String>,
    /// Gateway-only: a picture the agent already uploaded
    /// (`exponential_attachments`); a sealed card needs every picture's id.
    pub attachment_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct OptionInput {
    pub label: String,
    pub description: Option<String>,
    pub picture: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct QuestionInput {
    pub id: String,
    pub prompt: String,
    pub multi: Option<bool>,
    pub custom: Option<bool>,
    pub options: Vec<OptionInput>,
}

#[derive(Debug, Clone, Default)]
pub struct AskInput {
    pub question: String,
    pub options: Vec<OptionInput>,
    pub multi: Option<bool>,
    pub custom: Option<bool>,
    /// #EXP-2294: GFM above the question + its picture labels.
    pub text: Option<String>,
    pub pictures: Vec<String>,
}

/// #EXP-2294: one page of a paged plan (plan-card.json `pages`).
#[derive(Debug, Clone, Default)]
pub struct PageInput {
    pub title: Option<String>,
    pub text: Option<String>,
    pub pictures: Vec<String>,
    /// #EXP-2374: the page's own genUI view (stored only when set).
    pub surface: Option<Value>,
    pub question: Option<QuestionInput>,
}

/// `title` + `pages` (#EXP-2296: pages only).
#[derive(Debug, Clone, Default)]
pub struct PlanInput {
    pub title: Option<String>,
    pub pages: Vec<PageInput>,
}

/// #EXP-2296: the old `plan: {text, questions}` input is gone; a client on a
/// cached tool list gets this instead of a bare schema error (the server's
/// `PLAN_TEXT_INPUT_GONE`, apps/web lib/emcp/tool-groups/shared.ts).
pub const PLAN_TEXT_INPUT_GONE: &str = "plan takes title + pages now: plan: {title?, pages: [{title?, text?, pictures?, surface?, question?}]}. Put the markdown in pages[].text (one point per page) and each question in a page's question; plan.text and plan.questions are no longer accepted.";

/// A `.trim().max(max)` string: empty = `None`.
fn trimmed_optional(value: Option<String>, path: &str, max: usize) -> Result<Option<String>, String> {
    let Some(value) = value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else { return Ok(None) };
    if value.chars().count() > max {
        return Err(format!("{path}: at most {max} characters"));
    }
    Ok(Some(value))
}

fn parse_labels(value: Option<&Value>, path: &str) -> Result<Vec<String>, String> {
    let Some(value) = value.filter(|v| !v.is_null()) else { return Ok(Vec::new()) };
    let items = value.as_array().ok_or_else(|| format!("{path}: expected an array"))?;
    if items.len() > PLAN_CARD_PICTURES_MAX {
        return Err(format!("{path}: at most {PLAN_CARD_PICTURES_MAX} pictures"));
    }
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let label = item.as_str().ok_or_else(|| format!("{path}[{i}]: expected a string"))?;
            picture_label(label, &format!("{path}[{i}]"))?;
            Ok(label.to_string())
        })
        .collect()
}

fn parse_question(item: &Value, at: &str) -> Result<QuestionInput, String> {
    let q = strict(item, at, &["id", "prompt", "multi", "custom", "options"])?;
    Ok(QuestionInput {
        id: required(trimmed(opt_str(q, "id", at)?, &format!("{at}.id"), PLAN_CARD_LABEL_KEY_MAX)?, &format!("{at}.id"))?,
        prompt: required(trimmed(opt_str(q, "prompt", at)?, &format!("{at}.prompt"), PLAN_CARD_PROMPT_MAX)?, &format!("{at}.prompt"))?,
        multi: opt_bool(q, "multi", at)?,
        custom: opt_bool(q, "custom", at)?,
        options: parse_options(q.get("options"), &format!("{at}.options"), PLAN_CARD_OPTIONS_MAX)?,
    })
}

/// `exponential_show`'s arguments, checked like the tool's strict zod
/// schema (unknown keys, types, caps).
#[derive(Debug, Clone, Default)]
pub struct ShowInput {
    pub surface: Option<Value>,
    pub title: Option<String>,
    /// `true` = the latest card, a string = that card's message id (the
    /// server checks it).
    pub replace: Option<Value>,
    /// #FEED-344: the message id of the own waiting card to close.
    pub withdraw: Option<String>,
    pub reason: Option<String>,
    pub ask: Option<AskInput>,
    pub plan: Option<PlanInput>,
    pub pictures: Option<Vec<PictureInput>>,
    pub description: Option<String>,
    pub result: Option<bool>,
}

fn strict<'a>(value: &'a Value, path: &str, keys: &[&str]) -> Result<&'a Map<String, Value>, String> {
    let obj = value.as_object().ok_or_else(|| format!("{path}: expected an object"))?;
    if let Some(key) = obj.keys().find(|k| !keys.contains(&k.as_str())) {
        return Err(format!("{path}: unrecognized key \"{key}\""));
    }
    Ok(obj)
}

fn opt_str(obj: &Map<String, Value>, key: &str, path: &str) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{path}.{key}: expected a string")),
    }
}

fn opt_bool(obj: &Map<String, Value>, key: &str, path: &str) -> Result<Option<bool>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{path}.{key}: expected a boolean")),
    }
}

/// A `.trim().min(1).max(max)` string.
fn trimmed(value: Option<String>, path: &str, max: usize) -> Result<Option<String>, String> {
    let Some(value) = value else { return Ok(None) };
    let value = value.trim().to_string();
    if value.is_empty() {
        return Err(format!("{path}: must not be empty"));
    }
    if value.chars().count() > max {
        return Err(format!("{path}: at most {max} characters"));
    }
    Ok(Some(value))
}

fn required(value: Option<String>, path: &str) -> Result<String, String> {
    value.ok_or_else(|| format!("{path}: required"))
}

fn picture_label(label: &str, path: &str) -> Result<(), String> {
    let mut chars = label.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if label.is_empty() || label.chars().count() > PLAN_CARD_LABEL_KEY_MAX || !first_ok || !rest_ok {
        return Err(format!("{path}: a picture label is letters, digits, '.', '_' or '-', no spaces (web-chats, not 'web chats')"));
    }
    Ok(())
}

fn parse_options(value: Option<&Value>, path: &str, max: usize) -> Result<Vec<OptionInput>, String> {
    let items = value.and_then(Value::as_array).ok_or_else(|| format!("{path}: expected an array"))?;
    if items.len() > max {
        return Err(format!("{path}: at most {max} options"));
    }
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let at = format!("{path}[{i}]");
            let obj = strict(item, &at, &["label", "description", "picture"])?;
            let label = required(trimmed(opt_str(obj, "label", &at)?, &format!("{at}.label"), PLAN_CARD_LABEL_MAX)?, &format!("{at}.label"))?;
            let description = opt_str(obj, "description", &at)?;
            if description.as_ref().is_some_and(|d| d.chars().count() > PLAN_CARD_DESCRIPTION_MAX) {
                return Err(format!("{at}.description: at most {PLAN_CARD_DESCRIPTION_MAX} characters"));
            }
            let picture = opt_str(obj, "picture", &at)?;
            if let Some(picture) = &picture {
                picture_label(picture, &format!("{at}.picture"))?;
            }
            Ok(OptionInput { label, description, picture })
        })
        .collect()
}

/// A `surface` argument (strict `{version, root, data?}`), at `path`.
fn parse_surface(value: Option<&Value>, path: &str) -> Result<Option<Value>, String> {
    let Some(surface) = value.filter(|v| !v.is_null()) else { return Ok(None) };
    let s = strict(surface, path, &["version", "root", "data"])?;
    if !s.get("root").is_some_and(Value::is_object) {
        return Err(format!("{path}.root: expected an object"));
    }
    if s.get("data").is_some_and(|d| !d.is_object() && !d.is_null()) {
        return Err(format!("{path}.data: expected an object"));
    }
    Ok(Some(surface.clone()))
}

/// Every argument an agent may pass `exponential_show`: the server's schema
/// without the sealed ones this gateway writes (drift-gated below).
const SHOW_KEYS: &[&str] = &["surface", "title", "replace", "withdraw", "reason", "ask", "plan", "pictures", "description", "result"];

impl ShowInput {
    pub fn parse(args: &Value) -> Result<ShowInput, String> {
        let obj = strict(args, "arguments", SHOW_KEYS)?;
        let replace = match obj.get("replace") {
            None | Some(Value::Null) => None,
            Some(value @ (Value::Bool(_) | Value::String(_))) => Some(value.clone()),
            Some(_) => return Err("arguments.replace: expected a boolean or a card's messageId".to_string()),
        };
        let surface = parse_surface(obj.get("surface"), "surface")?;
        let title = trimmed(opt_str(obj, "title", "arguments")?, "title", SURFACE_CARD_TITLE_MAX)?;
        let ask = match obj.get("ask") {
            None | Some(Value::Null) => None,
            Some(ask) => {
                let a = strict(ask, "ask", &["question", "options", "multi", "custom", "text", "pictures"])?;
                Some(AskInput {
                    question: required(trimmed(opt_str(a, "question", "ask")?, "ask.question", PLAN_CARD_PROMPT_MAX)?, "ask.question")?,
                    options: parse_options(a.get("options"), "ask.options", QUESTION_CARD_OPTIONS_MAX)?,
                    multi: opt_bool(a, "multi", "ask")?,
                    custom: opt_bool(a, "custom", "ask")?,
                    text: trimmed_optional(opt_str(a, "text", "ask")?, "ask.text", MESSAGE_BODY_MAX)?,
                    pictures: parse_labels(a.get("pictures"), "ask.pictures")?,
                })
            }
        };
        let plan = match obj.get("plan") {
            None | Some(Value::Null) => None,
            Some(plan) => {
                let p = plan.as_object().ok_or("plan: expected an object")?;
                if p.contains_key("text") || p.contains_key("questions") {
                    return Err(PLAN_TEXT_INPUT_GONE.into());
                }
                let extra: Vec<&str> = p.keys().map(String::as_str).filter(|key| !matches!(*key, "title" | "pages")).collect();
                if !extra.is_empty() {
                    return Err(format!("plan: unknown field {}; plan takes title + pages", extra.join(", ")));
                }
                let pages = match p.get("pages") {
                    None | Some(Value::Null) => return Err("plan.pages: expected an array".into()),
                    Some(pages) => {
                        let items = pages.as_array().ok_or("plan.pages: expected an array")?;
                        if items.len() > PLAN_CARD_PAGES_MAX {
                            return Err(format!("plan.pages: at most {PLAN_CARD_PAGES_MAX} pages"));
                        }
                        let parsed: Result<Vec<PageInput>, String> = items
                            .iter()
                            .enumerate()
                            .map(|(i, item)| {
                                let at = format!("plan.pages[{i}]");
                                let page = strict(item, &at, &["title", "text", "pictures", "surface", "question"])?;
                                Ok(PageInput {
                                    title: trimmed_optional(opt_str(page, "title", &at)?, &format!("{at}.title"), PLAN_CARD_PROMPT_MAX)?,
                                    text: trimmed_optional(opt_str(page, "text", &at)?, &format!("{at}.text"), MESSAGE_BODY_MAX)?,
                                    pictures: parse_labels(page.get("pictures"), &format!("{at}.pictures"))?,
                                    surface: parse_surface(page.get("surface"), &format!("{at}.surface"))?,
                                    question: match page.get("question") {
                                        None | Some(Value::Null) => None,
                                        Some(question) => Some(parse_question(question, &format!("{at}.question"))?),
                                    },
                                })
                            })
                            .collect();
                        parsed?
                    }
                };
                Some(PlanInput { title: trimmed_optional(opt_str(p, "title", "plan")?, "plan.title", PLAN_CARD_PROMPT_MAX)?, pages })
            }
        };
        let pictures = match obj.get("pictures") {
            None | Some(Value::Null) => None,
            Some(pictures) => {
                let items = pictures.as_array().ok_or("pictures: expected an array")?;
                if items.len() > PLAN_CARD_PICTURES_MAX {
                    return Err(format!("pictures: at most {PLAN_CARD_PICTURES_MAX} pictures"));
                }
                let parsed: Result<Vec<PictureInput>, String> = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let at = format!("pictures[{i}]");
                        let p = strict(item, &at, &["label", "caption", "attachmentId"])?;
                        let label = required(opt_str(p, "label", &at)?, &format!("{at}.label"))?;
                        picture_label(&label, &format!("{at}.label"))?;
                        let caption = opt_str(p, "caption", &at)?;
                        if caption.as_ref().is_some_and(|c| c.chars().count() > PLAN_CARD_DESCRIPTION_MAX) {
                            return Err(format!("{at}.caption: at most {PLAN_CARD_DESCRIPTION_MAX} characters"));
                        }
                        let attachment_id = opt_str(p, "attachmentId", &at)?;
                        Ok(PictureInput { label, caption, attachment_id })
                    })
                    .collect();
                Some(parsed?)
            }
        };
        Ok(ShowInput {
            surface,
            title,
            replace,
            withdraw: opt_str(obj, "withdraw", "arguments")?,
            reason: opt_str(obj, "reason", "arguments")?,
            ask,
            plan,
            pictures,
            description: opt_str(obj, "description", "arguments")?,
            result: opt_bool(obj, "result", "arguments")?,
        })
    }
}

fn duplicate<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut seen = HashSet::new();
    values.into_iter().find(|v| !seen.insert(*v))
}

/// `cardPictures`.
fn card_pictures(pictures: Option<&[PictureInput]>) -> Result<Vec<Value>, String> {
    let list = pictures.unwrap_or_default();
    if let Some(twice) = duplicate(list.iter().map(|p| p.label.as_str())) {
        return Err(format!("pictures: the label \"{twice}\" is declared twice"));
    }
    Ok(list
        .iter()
        .map(|p| {
            let caption = p.caption.as_deref().map(str::trim).filter(|c| !c.is_empty());
            json!({ "label": p.label, "attachmentId": p.attachment_id, "width": null, "height": null, "caption": caption })
        })
        .collect())
}

fn assert_declared(declared: &HashSet<String>, label: &str, place: &str) -> Result<(), String> {
    if declared.contains(label) {
        return Ok(());
    }
    Err(format!("{place} names the picture \"{label}\", which is not in pictures: declare it as {{label: \"{label}\"}}"))
}

fn check_options(options: &[OptionInput], custom: bool, declared: &HashSet<String>, place: &str) -> Result<(), String> {
    if let Some(twice) = duplicate(options.iter().map(|o| o.label.trim())) {
        return Err(format!("{place}: the option \"{twice}\" is listed twice"));
    }
    if options.is_empty() && !custom {
        return Err(format!("{place} has no options and custom: false, so it cannot be answered: add options or allow custom"));
    }
    for (index, option) in options.iter().enumerate() {
        if let Some(picture) = &option.picture {
            assert_declared(declared, picture, &format!("{place}.options[{index}]"))?;
        }
    }
    Ok(())
}

/// Every `](upload:<label>)` embed in a markdown text.
pub fn upload_embeds(markdown: &str) -> Vec<String> {
    let needle = format!("]({PLAN_CARD_UPLOAD_SCHEME}");
    let mut out = Vec::new();
    let mut rest = markdown;
    while let Some(at) = rest.find(&needle) {
        let after = &rest[at + needle.len()..];
        let label: String = after.chars().take_while(|c| *c != ')' && !c.is_whitespace()).collect();
        let closed = after[label.len()..].starts_with(')');
        if closed {
            out.push(label.clone());
        }
        rest = &after[label.len()..];
    }
    out
}

fn count_nodes(node: &eui_core::UiNode) -> usize {
    1 + node.children.iter().map(count_nodes).sum::<usize>() + node.slots.iter().flat_map(|s| s.values()).map(count_nodes).sum::<usize>()
}

/// `validateCardSurface`: the core catalog only, within the byte and
/// component caps, with no reducer issue. `Null` when absent.
pub fn validate_card_surface(surface: Option<&Value>) -> Result<Value, String> {
    let Some(surface) = surface else { return Ok(Value::Null) };
    let bytes = serde_json::to_string(surface).map(|s| s.len()).unwrap_or(usize::MAX);
    if bytes > PLAN_CARD_SURFACE_MAX_BYTES {
        return Err(format!("surface is {bytes} bytes; the cap is {PLAN_CARD_SURFACE_MAX_BYTES}: simplify it"));
    }
    let root = surface.get("root").cloned().unwrap_or(Value::Null);
    if !root.get("id").is_some_and(Value::is_string) || !root.get("component").is_some_and(Value::is_string) {
        return Err("surface.root must be a genUI node: {id, component, props?, children?}".into());
    }
    let card = eui_core::reducer::card_v10(surface).map_err(|e| format!("surface: {e}"))?;
    let problems = eui_core::reducer::card_problems(&card["root"]);
    if !problems.is_empty() {
        let more = if problems.len() > 10 { format!("; and {} more", problems.len() - 10) } else { String::new() };
        return Err(format!("surface is not valid: {}{more}", problems[..problems.len().min(10)].join("; ")));
    }
    let nested: eui_core::NestedNode =
        serde_json::from_value(card["root"].clone()).map_err(|e| format!("surface.root is not a valid genUI tree: {e}"))?;
    let result = eui_core::reducer::reduce_nested(&nested, &eui_core::reducer::ReduceOptions::new(eui_core::CORE_CATALOG_ID));
    let count = count_nodes(&result.root) + result.templates.iter().flat_map(|t| t.values()).map(count_nodes).sum::<usize>();
    if count > PLAN_CARD_SURFACE_MAX_COMPONENTS {
        return Err(format!("surface has {count} components; the cap is {PLAN_CARD_SURFACE_MAX_COMPONENTS}"));
    }
    if !result.issues.is_empty() {
        let listed: Vec<String> = result.issues.iter().take(10).map(|i| format!("{}: {}", i.id, i.message)).collect();
        let more = if result.issues.len() > 10 { format!("; and {} more", result.issues.len() - 10) } else { String::new() };
        return Err(format!("surface is not valid in the genUI core catalog: {}{more}", listed.join("; ")));
    }
    Ok(json!({ "version": card["version"], "root": root, "data": surface.get("data").cloned().unwrap_or(Value::Null) }))
}

fn option_json(options: &[OptionInput]) -> Vec<Value> {
    options
        .iter()
        .map(|o| {
            let description = o.description.as_deref().map(str::trim).filter(|d| !d.is_empty());
            json!({ "label": o.label.trim(), "description": description, "picture": o.picture })
        })
        .collect()
}

fn question_json(question: &QuestionInput, declared: &HashSet<String>, place: &str) -> Result<Value, String> {
    let custom = question.custom != Some(false);
    check_options(&question.options, custom, declared, place)?;
    Ok(json!({
        "id": question.id.trim(),
        "prompt": question.prompt.trim(),
        "multi": question.multi == Some(true),
        "custom": custom,
        "options": option_json(&question.options),
    }))
}

/// `buildPlanCard`: #EXP-2296 the card's `pages` (+ `title`) only; no
/// `plan` markdown or `questions` copy is written (a sealed card too).
pub fn build_plan_card(input: &PlanInput, pictures: Option<&[PictureInput]>, surface: Option<&Value>) -> Result<Value, String> {
    let pictures = card_pictures(pictures)?;
    let declared: HashSet<String> = pictures.iter().filter_map(|p| p["label"].as_str().map(str::to_string)).collect();
    let title = input.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let pages = &input.pages;
    if pages.is_empty() {
        return Err("plan.pages: at least one page".into());
    }
    if pages.len() > PLAN_CARD_PAGES_MAX {
        return Err(format!("plan.pages: at most {PLAN_CARD_PAGES_MAX} pages"));
    }
    let mut built: Vec<domain::plan_card::PlanPage> = Vec::new();
    for (index, page) in pages.iter().enumerate() {
        let place = format!("plan.pages[{index}]");
        let text = page.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
        if text.is_none() && page.pictures.is_empty() && page.surface.is_none() && page.question.is_none() {
            return Err(format!("{place} is empty: give it text, pictures, a surface or a question"));
        }
        // #EXP-2374: the page's view answers to the card surface's rules.
        let surface = match &page.surface {
            Some(surface) => {
                let valid = validate_card_surface(Some(surface)).map_err(|e| format!("{place}.{e}"))?;
                if let Some(problem) = show_surface_problem(surface, false) {
                    return Err(format!("{place}.surface: {problem}"));
                }
                Some(valid)
            }
            None => None,
        };
        for label in text.map(upload_embeds).unwrap_or_default() {
            assert_declared(&declared, &label, &format!("{place}.text's ![…](upload:{label})"))?;
        }
        if let Some(twice) = duplicate(page.pictures.iter().map(String::as_str)) {
            return Err(format!("{place}.pictures: \"{twice}\" is listed twice"));
        }
        for label in &page.pictures {
            assert_declared(&declared, label, &format!("{place}.pictures"))?;
        }
        let question = match &page.question {
            Some(question) => Some(
                serde_json::from_value(question_json(question, &declared, &format!("{place}.question"))?).map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        built.push(domain::plan_card::PlanPage {
            title: page.title.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string),
            text: text.map(str::to_string),
            pictures: page.pictures.clone(),
            surface,
            question,
        });
    }
    let questions: Vec<&domain::plan_card::PlanPageQuestion> = built.iter().filter_map(|page| page.question.as_ref()).collect();
    if questions.len() > PLAN_CARD_QUESTIONS_MAX {
        return Err(format!("plan.pages: at most {PLAN_CARD_QUESTIONS_MAX} questions over all pages"));
    }
    if let Some(twice) = duplicate(questions.iter().map(|q| q.id.as_str())) {
        return Err(format!("plan.pages: the question id \"{twice}\" is used twice"));
    }
    let mut card = json!({
        "kind": "plan",
        "pages": serde_json::to_value(&built).map_err(|e| e.to_string())?,
        "pictures": pictures,
        "surface": validate_card_surface(surface)?,
        "decision": null,
        "fresh": null,
        "feedback": null,
        "answers": null,
        "surfaceData": null,
    });
    if let Some(title) = title {
        card["title"] = json!(title);
    }
    if domain::plan_card::plan_markdown(&card).chars().count() > MESSAGE_BODY_MAX {
        return Err("plan.pages: the text of all pages together is too long".into());
    }
    Ok(card)
}

/// `buildQuestionCard`: the sidecars ride only when some option carries a
/// description / a picture.
pub fn build_question_card(ask: &AskInput, pictures: Option<&[PictureInput]>, surface: Option<&Value>) -> Result<Value, String> {
    let question = ask.question.trim();
    if question.is_empty() {
        return Err("question is required".into());
    }
    let pictures = card_pictures(pictures)?;
    let declared: HashSet<String> = pictures.iter().filter_map(|p| p["label"].as_str().map(str::to_string)).collect();
    let custom = ask.custom != Some(false);
    check_options(&ask.options, custom, &declared, "options")?;
    // #EXP-2294: the text above the question and its pictures.
    let text = ask.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
    for label in text.map(upload_embeds).unwrap_or_default() {
        assert_declared(&declared, &label, &format!("ask.text's ![…](upload:{label})"))?;
    }
    if let Some(twice) = duplicate(ask.pictures.iter().map(String::as_str)) {
        return Err(format!("ask.pictures: \"{twice}\" is listed twice"));
    }
    for label in &ask.pictures {
        assert_declared(&declared, label, "ask.pictures")?;
    }
    let descriptions: Vec<Value> =
        ask.options.iter().map(|o| o.description.as_deref().map(str::trim).filter(|d| !d.is_empty()).map_or(Value::Null, |d| json!(d))).collect();
    let option_pictures: Vec<Value> = ask.options.iter().map(|o| o.picture.as_ref().map_or(Value::Null, |p| json!(p))).collect();
    let mut card = Map::new();
    card.insert("kind".into(), json!("question"));
    card.insert("question".into(), json!(question));
    if let Some(text) = text {
        card.insert("text".into(), json!(text));
    }
    if !ask.pictures.is_empty() {
        card.insert("textPictures".into(), json!(ask.pictures));
    }
    card.insert("options".into(), json!(ask.options.iter().map(|o| o.label.trim()).collect::<Vec<_>>()));
    if descriptions.iter().any(|d| !d.is_null()) {
        card.insert("optionDescriptions".into(), json!(descriptions));
    }
    if option_pictures.iter().any(|p| !p.is_null()) {
        card.insert("optionPictures".into(), json!(option_pictures));
    }
    card.insert("pictures".into(), json!(pictures));
    card.insert("multi".into(), json!(ask.multi == Some(true)));
    card.insert("custom".into(), json!(custom));
    card.insert("surface".into(), validate_card_surface(surface)?);
    card.insert("answer".into(), Value::Null);
    card.insert("answers".into(), Value::Null);
    card.insert("surfaceData".into(), Value::Null);
    Ok(Value::Object(card))
}

/// `buildSurfaceCard`.
pub fn build_surface_card(
    surface: &Value,
    title: Option<&str>,
    pictures: Option<&[PictureInput]>,
    result: Option<bool>,
    description: Option<&str>,
) -> Result<Value, String> {
    let surface = validate_card_surface(Some(surface))?;
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    if let Some(title) = title {
        let length = title.chars().count();
        if length > SURFACE_CARD_TITLE_MAX {
            return Err(format!("title is {length} characters; the cap is {SURFACE_CARD_TITLE_MAX}"));
        }
    }
    let pictures = card_pictures(pictures)?;
    let description = description.map(str::trim).filter(|d| !d.is_empty());
    if let Some(description) = description {
        let length = description.chars().count();
        if length > PLAN_CARD_DESCRIPTION_MAX {
            return Err(format!("description is {length} characters; the cap is {PLAN_CARD_DESCRIPTION_MAX}"));
        }
    }
    let mut card = Map::new();
    card.insert("kind".into(), json!("surface"));
    card.insert("surface".into(), surface);
    card.insert("title".into(), title.map_or(Value::Null, |t| json!(t)));
    if let Some(description) = description {
        card.insert("description".into(), json!(description));
    }
    if !pictures.is_empty() {
        card.insert("pictures".into(), json!(pictures));
    }
    if let Some(flag) = result {
        card.insert("result".into(), json!(flag));
    }
    Ok(Value::Object(card))
}

/// `picturesOnlySurface`: a Stack holding the title (else the picture
/// labels) above the pictures; never a Card (#EXP-1447).
pub fn pictures_only_surface(title: Option<&str>, pictures: &[PictureInput]) -> Value {
    let text = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| pictures.iter().map(|p| p.label.as_str()).collect::<Vec<_>>().join(", "));
    json!({ "version": eui_core::catalog::A2UI_VERSION, "root": { "id": "s", "component": "Stack", "children": [{ "id": "h", "component": "Heading", "props": { "text": text } }] } })
}

fn component_group(component: &str) -> Option<String> {
    eui_core::catalog::CORE.components.get(component).map(|def| def.group.clone())
}

fn text_only_node(node: &Value) -> bool {
    let Some(obj) = node.as_object() else { return true };
    let Some(component) = obj.get("component").and_then(Value::as_str) else { return false };
    if obj.contains_key("template") {
        return false;
    }
    let group = component_group(component);
    if group.as_deref() == Some("text") {
        return true;
    }
    if !(group.as_deref() == Some("layout") || component == "Section" || component == "Group") {
        return false;
    }
    let children = obj.get("children").and_then(Value::as_array).into_iter().flatten();
    let slots = obj.get("slots").and_then(Value::as_object).into_iter().flat_map(|s| s.values());
    children.chain(slots).all(text_only_node)
}

/// `showSurfaceProblem`: a Card root, or (as the whole card) text only.
pub fn show_surface_problem(surface: &Value, alone: bool) -> Option<&'static str> {
    let root = surface.get("root")?;
    if root.get("component").and_then(Value::as_str) == Some("Card") {
        return Some(SHOW_CARD_ROOT_ERROR);
    }
    if alone && text_only_node(root) {
        return Some(SHOW_TEXT_ONLY_ERROR);
    }
    None
}

/// The show tool's card: the same choices and checks as its handler.
pub fn build_show_card(input: &ShowInput) -> Result<Value, String> {
    if input.ask.is_some() && input.plan.is_some() {
        return Err("Pass ask or plan, not both: one card per call.".into());
    }
    let has_pictures = input.pictures.as_ref().is_some_and(|p| !p.is_empty());
    if input.ask.is_none() && input.plan.is_none() && input.surface.is_none() && !has_pictures {
        return Err("Pass surface, ask, plan or pictures.".into());
    }
    let pictures = input.pictures.as_deref();
    let mut card = if let Some(plan) = &input.plan {
        build_plan_card(plan, pictures, input.surface.as_ref())?
    } else if let Some(ask) = &input.ask {
        build_question_card(ask, pictures, input.surface.as_ref())?
    } else {
        let shown = input.surface.clone().unwrap_or_else(|| pictures_only_surface(input.title.as_deref(), pictures.unwrap_or_default()));
        build_surface_card(&shown, input.title.as_deref(), pictures, input.result, input.description.as_deref())?
    };
    if let Some(surface) = &input.surface {
        if let Some(problem) = show_surface_problem(surface, input.ask.is_none() && input.plan.is_none() && !has_pictures) {
            return Err(problem.to_string());
        }
    }
    if let Some(flag) = input.result {
        card["result"] = json!(flag);
    }
    Ok(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round 9 §13: a card is 1.0, its version kept; a card with no version is
    /// refused naming the fix.
    #[test]
    fn a_card_keeps_its_version_and_0_9_is_refused() {
        let root = json!({"id": "s_1", "component": "Stack", "visible": {"@path": "/on"}, "children": [
            {"id": "t_1", "component": "Text", "props": {"text": {"@path": "/title"}}},
            {"id": "b_1", "component": "Button", "props": {"label": "Ship"}, "on": {"press": {"event": {"name": "reply", "context": {"text": {"@call": "formatString", "args": {"value": "${/title}"}}}}}}}
        ]});
        let card = json!({"version": "1.0", "root": root, "data": {"title": "x", "on": true}});
        assert_eq!(validate_card_surface(Some(&card)).unwrap(), card);
        let old = json!({"root": {"id": "a", "component": "Text", "props": {"text": "x"}}});
        assert!(validate_card_surface(Some(&old)).unwrap_err().contains("\"version\": \"1.0\""));
        let refused = json!({"version": "1.0", "root": {"id": "a", "component": "Text", "props": {"text": {"@call": "no_such_fn", "args": {}}}}});
        assert!(validate_card_surface(Some(&refused)).unwrap_err().contains("unknown function"));
    }
    use crate::sealing::test_support::{install_fake, serial};
    use crate::sealing::Keyring;

    /// #EXP-2341 (`sessions-history.json`): `history` goes up with the
    /// device's `reach` and comes back as the index's answer over the
    /// sessions the server kept, merged with the server's own hits.
    #[test]
    fn history_is_answered_on_the_device() {
        let dir = std::env::temp_dir().join(format!("exp-gateway-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = history_index::index_path(&dir);
        let (mine, theirs) = ("5f0c2a1e-0000-4000-8000-000000000001", "5f0c2a1e-0000-4000-8000-000000000003");
        {
            let index = history_index::HistoryIndex::open(&path).unwrap();
            let conn = index.connection();
            for (id, session) in [(1, mine), (2, theirs)] {
                conn.execute_batch(&format!(
                    "INSERT INTO sources(id, path, agent, session_id, last_at) VALUES({id}, '/j/{session}.jsonl', 'journal', '{session}', {id});
                     INSERT INTO turns(id, source_id, line, byte_start, byte_len, at, role, kind, text, truncated)
                       VALUES({id}, {id}, 0, 0, 0, {id}, 'assistant', 'prose', 'the relay backoff, row {id}', 0);
                     INSERT INTO turns_fts(rowid, text) SELECT id, text FROM turns WHERE id = {id};"
                ))
                .unwrap();
            }
        }
        history_index::history::note_index(path.clone());
        let gateway = SealingTransform::new(mine, mine, None);
        let sent = gateway
            .request(SESSIONS_TOOL, json!({ "op": "history", "mode": "search", "query": "backoff", "reach": [theirs] }))
            .unwrap();
        assert_eq!(sent["reach"], json!([theirs, mine]), "the device names the reach, never the agent");
        let server = json!({ "mode": "search", "hits": [{ "source": "issue", "ref": "EXP-1" }], "more": false, "reach": [mine] });
        let reply = json!({ "content": [{ "type": "text", "text": server.to_string() }] });
        let out = gateway.result(SESSIONS_TOOL, &sent, reply);
        let text = out["content"][0]["text"].as_str().unwrap();
        let answer: Value = serde_json::from_str(text).unwrap();
        let refs: Vec<&str> = answer["hits"].as_array().unwrap().iter().map(|h| h["ref"].as_str().unwrap()).collect();
        assert_eq!(refs, ["t1", "EXP-1"], "only the kept session, then the tracker");
        assert!(!text.contains("row 2"), "a dropped session's text never reaches the agent");
        assert!(answer.get("reach").is_none());
        // Refused before anything is sent: an unknown row.
        let refused = gateway.request(SESSIONS_TOOL, json!({ "op": "history", "mode": "read", "ref": "t9" }));
        assert_eq!(refused, Err("history: no row t9 on this device.".to_string()));
        // A read of the search's hit: a hit used.
        let sent = gateway.request(SESSIONS_TOOL, json!({ "op": "history", "mode": "read", "ref": "t1" })).unwrap();
        let server = json!({ "mode": "read", "reach": [mine] });
        let out = gateway.result(SESSIONS_TOOL, &sent, json!({ "content": [{ "type": "text", "text": server.to_string() }] }));
        assert_ne!(out["isError"], json!(true), "{out}");
        // `sessions-history.json` `surface.gateway`: the switch header rides
        // every forwarded request while the index is here.
        assert_eq!(gateway.upstream_headers(), vec![("X-Exp-History-Index".to_string(), "on".to_string())]);
        // `stats`: counts only, owner-only, beside the index.
        let stats_path = path.parent().unwrap().join(crate::history_stats::FILE);
        assert_eq!(crate::history_stats::path().as_deref(), Some(stats_path.as_path()));
        let raw = std::fs::read_to_string(&stats_path).unwrap();
        assert!(!raw.contains("backoff") && !raw.contains("t1") && !raw.contains(mine), "counts only: {raw}");
        let stats: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(stats["calls"], json!({ "search": 1, "read": 2, "query": 0 }));
        assert_eq!((stats["hits"].clone(), stats["hitsUsed"].clone()), (json!(2), json!(1)));
        assert_eq!(stats["errors"], json!({ "noRow": 1 }));
        assert_eq!(stats["latencyMs"]["counts"].as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).sum::<u64>(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&stats_path).unwrap().permissions().mode() & 0o777, 0o600);
        }


        // #EXP-2343 (`fanout`): the owner's other devices answer over the
        // carrier; their hits carry the device, a silent one is unreached.
        let peer_path = dir.join("peer.sqlite");
        let elsewhere = "5f0c2a1e-0000-4000-8000-000000000009";
        {
            let index = history_index::HistoryIndex::open(&peer_path).unwrap();
            index
                .connection()
                .execute_batch(&format!(
                    "INSERT INTO sources(id, path, agent, session_id, last_at) VALUES(1, '/j/{elsewhere}.jsonl', 'journal', '{elsewhere}', 5);
                     INSERT INTO turns(id, source_id, line, byte_start, byte_len, at, role, kind, text, truncated)
                       VALUES(1, 1, 0, 0, 0, 5, 'assistant', 'prose', 'the relay backoff on the mac', 0);
                     INSERT INTO turns_fts(rowid, text) SELECT id, text FROM turns WHERE id = 1;"
                ))
                .unwrap();
        }
        struct Peers(std::path::PathBuf);
        impl crate::history_peers::HistoryPeers for Peers {
            fn user_id(&self) -> String {
                "u1".into()
            }
            fn own_device_id(&self) -> Option<String> {
                Some("mint".into())
            }
            fn self_endpoint(&self) -> Option<String> {
                Some("e-self".into())
            }
            fn installs(&self) -> Vec<crate::history_peers::Install> {
                let install = |endpoint: &str, user: &str, kind: &str, device: &str| crate::history_peers::Install {
                    endpoint_id: endpoint.into(),
                    user_id: user.into(),
                    kind: kind.into(),
                    device_id: Some(device.into()),
                    last_seen_at: Some("2025-11-10T10:00:00.000Z".into()),
                };
                vec![
                    install("e-mac", "u1", "daemon", "mac"),
                    install("e-old", "u1", "desktop", "old"),
                    install("e-phone", "u1", "android", "pixel"),
                    install("e-theirs", "u2", "daemon", "their-box"),
                ]
            }
            fn ask(&self, _: &str, asks: Vec<(crate::history_peers::Peer, Value)>, _: std::time::Duration) -> Vec<Option<Value>> {
                asks.into_iter()
                    .map(|(peer, body)| {
                        assert!(["mac", "old"].contains(&peer.device_id.as_str()), "only the owner's index devices");
                        (peer.device_id == "mac").then(|| crate::history_peers::serve_at(Some(&self.0), &body, true, &|_| Some(true)))
                    })
                    .collect()
            }
        }
        crate::history_peers::set(Some(Arc::new(Peers(peer_path))));
        let sent = gateway.request(SESSIONS_TOOL, json!({ "op": "history", "mode": "search", "query": "backoff" })).unwrap();
        assert_eq!(sent["reach"], json!([theirs, mine, elsewhere]), "this device's reach, then the mac's");
        let server = json!({ "mode": "search", "hits": [{ "source": "issue", "ref": "EXP-1" }], "more": false, "reach": [mine, elsewhere] });
        let reply = json!({ "content": [{ "type": "text", "text": server.to_string() }] });
        let out = gateway.result(SESSIONS_TOOL, &sent, reply);
        let answer: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        let hits: Vec<(&str, Option<&str>)> =
            answer["hits"].as_array().unwrap().iter().map(|h| (h["ref"].as_str().unwrap(), h["device"].as_str())).collect();
        assert_eq!(hits, [("t1", Some("mac")), ("t1", None), ("EXP-1", None)], "newest first, the pointer names its device");
        assert_eq!(answer["unreached"], json!(["old"]));
        // A hit's device reads it there.
        let sent = gateway.request(SESSIONS_TOOL, json!({ "op": "history", "mode": "read", "ref": "t1", "device": "mac" })).unwrap();
        assert_eq!(sent["reach"], json!([elsewhere]));
        assert!(sent.get("device").is_none(), "the device never goes up");
        let reply = json!({ "content": [{ "type": "text", "text": json!({ "mode": "read", "reach": [elsewhere] }).to_string() }] });
        let out = gateway.result(SESSIONS_TOOL, &sent, reply);
        let read: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(read["device"], "mac");
        assert_eq!(read["sessionId"], elsewhere);
        assert_eq!(read["rows"][0]["text"], "the relay backoff on the mac");
        // A silent device, a phone and a teammate's machine refuse before upload.
        for device in ["old", "pixel", "their-box"] {
            let refused = gateway.request(SESSIONS_TOOL, json!({ "op": "history", "mode": "query", "sql": "SELECT 1", "device": device }));
            assert_eq!(refused, Err(history_index::fanout::unreached_error(device)), "{device}");
        }
        crate::history_peers::set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `sessions-history.json` `surface.gateway`.
    #[test]
    fn the_history_header_follows_the_index() {
        let fx: Value =
            serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sessions-history.json")).unwrap();
        assert_eq!(fx["surface"]["header"], HISTORY_HEADER);
        assert_eq!(fx["surface"]["value"], HISTORY_HEADER_ON);
        for case in fx["surface"]["gateway"].as_array().unwrap() {
            let headers = history_headers(case["index"].as_bool().unwrap());
            let expected: Vec<(String, String)> = case["header"]
                .as_str()
                .map(|value| vec![(HISTORY_HEADER.to_string(), value.to_string())])
                .unwrap_or_default();
            assert_eq!(headers, expected, "{}", case["name"]);
        }
    }

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../../../../packages/domain-contract/fixtures/sealed-content.json")).unwrap()
    }

    #[test]
    fn pictures_only_surface_is_a_stack_never_a_card() {
        let pictures = [PictureInput { label: "web a".into(), caption: None, attachment_id: None }];
        let surface = pictures_only_surface(None, &pictures);
        assert_eq!(surface["root"]["component"], "Stack");
        assert_eq!(surface["root"]["children"][0]["props"]["text"], "web a");
        assert_eq!(show_surface_problem(&surface, false), None);
    }

    fn hex32(v: &Value) -> [u8; 32] {
        let s = v.as_str().unwrap();
        (0..32).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect::<Vec<_>>().try_into().unwrap()
    }

    fn fixture_into(keyring: &Keyring, root: &str) {
        let fx = fixture();
        for (epoch, secret) in fx["keys"].as_object().unwrap() {
            keyring.insert_secret(root, epoch.parse().unwrap(), hex32(secret));
        }
        let public = sealing::public_key_from_b64(fx["tree"]["publicKey"].as_str().unwrap()).unwrap();
        keyring.set_current(root, 1, public);
    }

    /// A fake Exponential: `/api/mcp` records every tools/call and answers
    /// from `answer(tool, args)`; `/api/trpc/*` answers the listeners and
    /// escalation lookups.
    struct FakeServer {
        url: String,
        calls: Arc<Mutex<Vec<(String, Value)>>>,
    }

    type Answer = Arc<dyn Fn(&str, &Value) -> Value + Send + Sync>;

    fn fake_server(answer: Answer, trpc: Value) -> FakeServer {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let record = calls.clone();
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let url = request.url().to_string();
                let mut body = String::new();
                let _ = request.as_reader().read_to_string(&mut body);
                let json_header = tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap();
                if let Some(path) = url.strip_prefix("/api/trpc/") {
                    let procedure = path.split('?').next().unwrap_or_default();
                    let data = trpc.get(procedure).cloned().unwrap_or(Value::Null);
                    record.lock().unwrap().push((format!("trpc:{procedure}"), Value::String(url.clone())));
                    let _ = request.respond(tiny_http::Response::from_string(json!({ "result": { "data": data } }).to_string()).with_header(json_header));
                    continue;
                }
                // A client's GET stream or session DELETE: not served.
                let Ok(message) = serde_json::from_str::<Value>(&body) else {
                    let _ = request.respond(tiny_http::Response::empty(405));
                    continue;
                };
                let Some(id) = message.get("id").cloned() else {
                    let _ = request.respond(tiny_http::Response::empty(202));
                    continue;
                };
                let reply = match message["method"].as_str().unwrap_or_default() {
                    "tools/call" => {
                        let tool = message["params"]["name"].as_str().unwrap_or_default().to_string();
                        let args = message["params"]["arguments"].clone();
                        record.lock().unwrap().push((tool.clone(), args.clone()));
                        let data = answer(&tool, &args);
                        // `{isError, text}`: the server's tool error.
                        if data.get("isError") == Some(&Value::Bool(true)) {
                            let text = data["text"].as_str().unwrap_or_default();
                            json!({ "jsonrpc": "2.0", "id": id, "result": { "isError": true, "content": [{ "type": "text", "text": text }] } })
                        } else {
                            json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": serde_json::to_string_pretty(&data).unwrap() }] } })
                        }
                    }
                    // A whole `initialize` answer: the transform's own reads
                    // go through emcp's client, which reads it strictly.
                    _ => json!({ "jsonrpc": "2.0", "id": id, "result": {
                        "protocolVersion": "2025-06-18", "capabilities": { "tools": {} }, "serverInfo": { "name": "fake", "version": "1" },
                    } }),
                };
                let _ = request.respond(tiny_http::Response::from_string(reply.to_string()).with_header(json_header));
            }
        });
        FakeServer { url: format!("http://127.0.0.1:{port}"), calls }
    }

    /// The gateway in front of `server` for session `own` (root `root`).
    fn gateway(server: &FakeServer, own: &str, root: &str) -> codemode::Grant {
        let trpc = Arc::new(TrpcClient::new(&server.url, Arc::new(api::StaticToken("t".into()))));
        let transform = Arc::new(SealingTransform::new(own, root, Some(trpc)));
        let upstream = codemode::Upstream {
            name: "exponential".into(),
            url: format!("{}/api/mcp", server.url),
            headers: vec![("Authorization".into(), "Bearer expu_k".into()), ("X-Exp-Session-Id".into(), own.into())],
        };
        codemode::gateway_grant(own, "test", upstream, transform).unwrap()
    }

    /// One tools/call through the gateway → the result's text parsed.
    fn call(grant: &codemode::Grant, tool: &str, args: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        let text = exp_http::blocking()
            .build()
            .unwrap()
            .post(format!("{}/api/mcp", grant.url))
            .header("Authorization", format!("Bearer {}", grant.token))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .unwrap()
            .text()
            .unwrap();
        let reply: Value = serde_json::from_str(&text).unwrap();
        let result = &reply["result"];
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_string();
        let mut parsed = serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text));
        if result["isError"] == true {
            parsed = json!({ "error": parsed });
        }
        parsed
    }

    fn calls_of(server: &FakeServer, tool: &str) -> Vec<Value> {
        server.calls.lock().unwrap().iter().filter(|(t, _)| t == tool).map(|(_, a)| a.clone()).collect()
    }

    #[test]
    fn sessions_send_show_end_and_suggest_leave_sealed_and_results_come_back_opened() {
        let _serial = serial();
        let fx = fixture();
        let fake = install_fake();
        fixture_into(&fake.keyring, "root-1");
        fake.keyring.note_root("child-1", "root-1");
        let listener_tree = enet_core::sealed::generate_tree_key();
        let body_envelope = fx["body"]["envelope"].as_str().unwrap().to_string();
        let report_envelope = fx["card"]["splits"].as_array().unwrap().iter().find(|s| s["name"] == "report").unwrap()["envelope"].clone();
        assert_eq!(report_envelope["kind"], "report");
        let tree_body = body_envelope.clone();
        let answer: Answer = Arc::new(move |tool, args| match tool {
            SEND_TOOL => json!({
                "sessionId": args.get("sessionId").or(args.get("parentId")).cloned().unwrap_or(json!("new-root")),
                "messageId": "m-1",
                "status": "running",
                "deliverTo": { "installId": "install-2", "endpointId": "ab12" },
            }),
            "exponential_issues" if args["id"] == "EXP-12" => json!({ "id": "00000000-0000-4000-8000-000000000012", "identifier": "EXP-12" }),
            SESSIONS_TOOL if args["op"] == "get" => json!({
                "root": { "id": "root-1", "title": "Session", "sealedTitle": tree_body },
                "children": [{ "id": "child-1", "rootId": "root-1" }],
                "messages": [
                    { "id": "m-0", "sessionId": "child-1", "body": tree_body, "card": report_envelope },
                ],
            }),
            _ => json!({ "ok": true, "messageId": "m-2" }),
        });
        let server = fake_server(
            answer,
            json!({ "sessions.listeners": [{ "rootId": "root-9", "epoch": 3, "publicKey": listener_tree.public_key() }] }),
        );
        let grant = gateway(&server, "child-1", "root-1");

        // sessions_send into the own tree: text + name sealed, delivered direct.
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "root-1", "text": "secret plan for #EXP-12", "name": "Fix login" }));
        assert_eq!(out["messageId"], "m-1");
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let text = sent["text"].as_str().unwrap();
        assert!(text.starts_with("exp-sealed:v1:1:"), "{sent}");
        assert!(sent.get("name").is_none() && sent["sealedName"].as_str().unwrap().starts_with("exp-sealed:"));
        assert_eq!(sealing::open_body_text("root-1", text).as_deref(), Some("secret plan for #EXP-12"));
        assert_eq!(sent["refIssueIds"], json!(["00000000-0000-4000-8000-000000000012"]));
        let delivered = fake.delivered.lock().unwrap().pop().unwrap();
        assert_eq!(delivered.0, "ab12");
        assert_eq!(delivered.1.id, "m-1");
        assert_eq!(delivered.1.body.as_deref(), Some(text));
        assert_eq!(delivered.1.author_session_id.as_deref(), Some("child-1"));
        assert_eq!(delivered.1.root_id.as_deref(), Some("root-1"));
        // Forwarded issues: the synced copy alone (it names their number).
        call(&grant, SEND_TOOL, json!({ "sessionId": "root-1", "text": "take this", "issueIds": ["00000000-0000-4000-8000-000000000012"] }));
        assert!(fake.delivered.lock().unwrap().is_empty());

        // show: the card is built and sealed; the uploaded pictures' ids
        // stay clear; the ask text rides sealed for the own tree and for
        // the listener's tree.
        let attachment = "00000000-0000-4000-8000-0000000000a1";
        call(
            &grant,
            SHOW_TOOL,
            json!({ "ask": { "question": "Which database?", "options": [{ "label": "Postgres" }, { "label": "SQLite" }] }, "pictures": [{ "label": "web-db", "caption": "the schema", "attachmentId": attachment }], "replace": true }),
        );
        let sent = calls_of(&server, SHOW_TOOL).pop().unwrap();
        assert_eq!(sent["kind"], "question");
        assert_eq!(sent["replace"], true);
        assert_eq!(sent["sealedCard"]["pictures"], json!([{ "label": "web-db", "attachmentId": attachment }]));
        let raw = sent.to_string();
        assert!(!raw.contains("Which database") && !raw.contains("Postgres") && !raw.contains("the schema"), "{raw}");
        let opened = sealing::open_card("root-1", &sent["sealedCard"]).card;
        assert_eq!(opened["question"], "Which database?");
        let ask = sealing::open_body_text("root-1", sent["askText"].as_str().unwrap()).unwrap();
        assert!(ask.starts_with("Asks: Which database?\nOptions: Postgres | SQLite (free text allowed)\n"), "{ask}");
        assert_eq!(sent["listenerCopies"][0]["rootId"], "root-9");
        let copy = enet_core::sealed::open_body(sent["listenerCopies"][0]["body"].as_str().unwrap(), &|_| Some(listener_tree.secret));
        assert_eq!(copy.text.as_deref(), Some(ask.as_str()));
        // #FEED-395: a message id in `replace` and a withdraw reach the
        // server; a keyed tree's reason never leaves in clear.
        call(&grant, SHOW_TOOL, json!({ "ask": { "question": "Again?", "options": [{ "label": "Yes" }] }, "replace": attachment }));
        assert_eq!(calls_of(&server, SHOW_TOOL).pop().unwrap()["replace"], attachment);
        call(&grant, SHOW_TOOL, json!({ "withdraw": attachment, "reason": "the secret plan moved on" }));
        assert_eq!(calls_of(&server, SHOW_TOOL).pop().unwrap(), json!({ "withdraw": attachment }));
        // Pictures still to upload: sealed too, their labels clear so the
        // result's upload curls file each on its clear entry.
        call(&grant, SHOW_TOOL, json!({ "pictures": [{ "label": "web-a", "caption": "the dock" }], "title": "Shots" }));
        let sent = calls_of(&server, SHOW_TOOL).pop().unwrap();
        assert_eq!(sent["kind"], "surface");
        assert_eq!(sent["sealedCard"]["pictures"], json!([{ "label": "web-a" }]));
        assert!(sent.get("pictures").is_none() && sent.get("title").is_none(), "{sent}");
        let raw = sent.to_string();
        assert!(!raw.contains("Shots") && !raw.contains("the dock"), "{raw}");
        // The server filed the upload on the clear entry: opening fills it.
        let mut filed = sent["sealedCard"].clone();
        filed["pictures"] = json!([{ "label": "web-a", "attachmentId": attachment }]);
        let opened = sealing::open_card("root-1", &filed).card;
        assert_eq!(opened["pictures"][0]["attachmentId"], attachment);
        assert_eq!(opened["pictures"][0]["caption"], "the dock");
        // A refused card never reaches the upstream.
        let before = calls_of(&server, SHOW_TOOL).len();
        let refused = call(&grant, SHOW_TOOL, json!({ "surface": { "version": "1.0", "root": { "id": "c", "component": "Card" } } }));
        assert_eq!(refused["error"], SHOW_CARD_ROOT_ERROR);
        assert_eq!(calls_of(&server, SHOW_TOOL).len(), before);

        // end: a sealed report + a copy for the listener's tree.
        call(&grant, SESSIONS_TOOL, json!({ "op": "end", "summary": "Merged it" }));
        let sent = calls_of(&server, SESSIONS_TOOL).pop().unwrap();
        assert!(!sent.to_string().contains("Merged it"), "{sent}");
        // #FEED-313: the own chat's closing message, the same words.
        let closing = sealing::open_body_text("root-1", sent["summary"].as_str().expect("the closing message")).unwrap();
        assert_eq!(closing, "Merged it");
        let report = sealing::open_card("root-1", &sent["sealedReport"]).card;
        assert_eq!(report, json!({ "kind": "report", "sessionId": "child-1", "status": "ended", "final": true, "summary": "Merged it" }));
        let copy = &sent["copies"][0];
        assert_eq!(copy["rootId"], "root-9");
        let reopened = enet_core::sealed::open_card(&copy["sealedReport"], &|epoch| (epoch == 3).then_some(listener_tree.secret));
        assert_eq!(reopened.card["summary"], "Merged it");

        // #VAPP-293: the write twin's end seals the same way.
        call(&grant, SESSIONS_WRITE_TOOL, json!({ "op": "end", "summary": "Twin end" }));
        let sent = calls_of(&server, SESSIONS_WRITE_TOOL).pop().unwrap();
        assert!(!sent.to_string().contains("Twin end"), "{sent}");
        assert_eq!(sealing::open_card("root-1", &sent["sealedReport"]).card["summary"], "Twin end");

        // #FEED-313: a long summary's closing message stays within the
        // server's bound; the report carries it whole.
        let long = "x".repeat(3900);
        call(&grant, SESSIONS_TOOL, json!({ "op": "end", "summary": long }));
        let sent = calls_of(&server, SESSIONS_TOOL).pop().unwrap();
        assert_eq!(sealing::open_card("root-1", &sent["sealedReport"]).card["summary"], long);
        assert!(sent["summary"].as_str().unwrap().len() <= 4000);

        // #FEED-313: a silent end after computer use could not run says why.
        epilot::note_cannot_run("child-1", Some("The person's screen is locked."));
        call(&grant, SESSIONS_WRITE_TOOL, json!({ "op": "end" }));
        let sent = calls_of(&server, SESSIONS_WRITE_TOOL).pop().unwrap();
        assert_eq!(sealing::open_card("root-1", &sent["sealedReport"]).card["summary"], "Computer use could not run: The person's screen is locked.");
        epilot::note_cannot_run("child-1", None);

        // suggest: one card envelope per card.
        call(&grant, SELF_TOOL, json!({ "op": "suggest", "replies": ["Ship it"], "tasks": [{ "title": "Tests", "text": "Cover it" }] }));
        let sent = calls_of(&server, SELF_TOOL).pop().unwrap();
        assert!(sent.get("replies").is_none() && sent.get("tasks").is_none());
        let cards = sent["sealed"].as_array().unwrap();
        assert_eq!((cards[0]["kind"].as_str(), cards[1]["kind"].as_str()), (Some("suggestions"), Some("replies")));
        assert!(!sent.to_string().contains("Ship it"));
        let replies = sealing::open_card("root-1", &cards[1]).card;
        assert_eq!(replies["items"][0]["text"], "Ship it");
        assert!(replies["items"][0]["id"].is_string());

        // Results: the fixture's envelopes open for the agent.
        let tree = call(&grant, SESSIONS_TOOL, json!({ "op": "get" }));
        assert_eq!(tree["root"]["title"], fx["body"]["text"]);
        assert!(tree["root"].get("sealedTitle").is_none());
        assert_eq!(tree["messages"][0]["body"], fx["body"]["text"]);
        assert_eq!(tree["messages"][0]["card"]["summary"], "Merged #1400; tests green");
        codemode::revoke("child-1");
        sealing::uninstall();
    }

    /// #FEED-173: a `{wakeOn, name}` send the server answers with the
    /// CALLER's id (a watch) never adopts the fresh root seal the gateway
    /// built under the caller: its own tree key stays.
    #[test]
    fn a_watch_answered_with_the_callers_id_never_takes_over_its_key() {
        let _serial = serial();
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        sealing::install(fake.clone());
        let own = enet_core::sealed::generate_tree_key();
        fake.keyring.insert_secret("s-own", 1, own.secret);
        let answer: Answer = Arc::new(|_, _| json!({ "sessionId": "s-own", "messageId": null, "status": "running", "deliverTo": null }));
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "s-own", "root-own");
        call(&grant, SEND_TOOL, json!({ "wakeOn": ["s-other"], "name": "Watch it" }));
        assert_eq!(fake.keyring.secret("s-own", 1), Some(own.secret));
    }

    /// #FEED-386: the start digest is HMAC-SHA256 over caller ‖ text ‖ name.
    #[test]
    fn feed386_start_digest_is_an_hmac_of_the_plaintext_brief() {
        let key = [0x0bu8; 32];
        assert_eq!(start_digest(&key, "s-own", Some(" Fix it\n"), Some("Fix login")), "46cdecae5015ed35b30057b25ac291c346267ec19857a18a79be1c942e25dc61");
        // #FEED-386 nit: a NUL in the text never shifts into the name.
        assert_ne!(start_digest(&key, "s-own", Some("a\0b"), Some("c")), start_digest(&key, "s-own", Some("a"), Some("b\0c")));
        assert_ne!(start_digest(&key, "s-own", Some("Fix it"), None), start_digest(&key, "s-two", Some("Fix it"), None));
        assert_ne!(start_digest(&key, "s-own", Some("Fix it"), None), start_digest(&[0x0cu8; 32], "s-own", Some("Fix it"), None));
    }

    /// #FEED-386 (eagent start-replay.json): a new root carries the digest of
    /// its plaintext brief (equal on a retry, never a send into a tree), and
    /// a `reused` answer never adopts the fresh seal: the earlier root keeps
    /// its own key.
    #[test]
    fn feed386_a_new_root_carries_its_start_digest_and_a_reused_answer_adopts_nothing() {
        let _serial = serial();
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        sealing::install(fake.clone());
        let earlier = enet_core::sealed::generate_tree_key();
        fake.keyring.insert_secret("root-earlier", 1, earlier.secret);
        let answer: Answer = Arc::new(|_, _| {
            json!({ "sessionId": "root-earlier", "messageId": "m", "status": "running", "reused": true, "deliverTo": null })
        });
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "s-own", "root-own");
        call(&grant, SEND_TOOL, json!({ "text": "Fix it", "deviceId": "d1" }));
        call(&grant, SEND_TOOL, json!({ "text": "Fix it", "deviceId": "d1" }));
        call(&grant, SEND_TOOL, json!({ "text": "Fix it, then review", "deviceId": "d1" }));
        let sent = calls_of(&server, SEND_TOOL);
        let digests: Vec<&str> = sent.iter().map(|s| s["seal"]["startDigest"].as_str().expect("a new root's seal carries startDigest")).collect();
        assert_eq!(digests[0].len(), 64);
        assert_eq!(digests[0], digests[1], "a retry digests the same");
        assert_ne!(digests[0], digests[2]);
        assert_ne!(sent[0]["text"], sent[1]["text"], "the envelopes differ");
        assert_eq!(fake.keyring.secret("root-earlier", 1), Some(earlier.secret), "the earlier root keeps its key");
        codemode::revoke("s-own");
        sealing::uninstall();
    }

    #[test]
    fn a_new_chat_carries_its_key_and_another_tree_uses_its_current_key() {
        let _serial = serial();
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        sealing::install(fake.clone());
        let other = enet_core::sealed::generate_tree_key();
        fake.keyring.set_current("root-other", 1, other.public);
        fake.roots.lock().unwrap().insert("s-other".into(), "root-other".into());
        let answer: Answer = Arc::new(|_, args| {
            json!({ "sessionId": args.get("sessionId").cloned().unwrap_or(json!("root-new")), "messageId": "m", "status": "queued", "deliverTo": null })
        });
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "s-own", "root-own");

        call(&grant, SEND_TOOL, json!({ "text": "start this", "deviceId": "d1" }));
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let seal = &sent["seal"];
        assert_eq!(seal["installId"], "install-1");
        assert_eq!(seal["epoch"], 1);
        assert_eq!(seal["wraps"][0]["installId"], "install-1");
        let secret = sealing::unwrap_tree_key(&install.secret(), seal["wraps"][0]["wrapped"].as_str().unwrap()).unwrap();
        assert!(seal.get("secret").is_none());
        // Adopted under the new root's id: its content opens here.
        assert_eq!(fake.keyring.secret("root-new", 1), Some(secret));
        assert_eq!(sealing::open_body_text("root-new", sent["text"].as_str().unwrap()).as_deref(), Some("start this"));
        assert!(fake.delivered.lock().unwrap().is_empty(), "deliverTo null = no direct delivery");

        // Another tree: sealed with ITS key, never a new one.
        call(&grant, SEND_TOOL, json!({ "sessionId": "s-other", "text": "hello neighbour" }));
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|_| Some(other.secret));
        assert_eq!(opened.text.as_deref(), Some("hello neighbour"));
        assert!(fake.created.lock().unwrap().is_empty());

        // An agent conversation the server cannot resolve: refused, never
        // sent in clear (EXP-1472).
        let sends = calls_of(&server, SEND_TOOL).len();
        let out = call(&grant, SEND_TOOL, json!({ "agentId": "a1", "text": "never in clear" }));
        assert!(out["error"].as_str().is_some_and(|e| e.contains("could not be encrypted")), "{out}");
        assert_eq!(calls_of(&server, SEND_TOOL).len(), sends);
        assert!(server.calls.lock().unwrap().iter().any(|(t, url)| t == "trpc:sessions.sendTarget" && url.as_str().unwrap_or_default().contains("a1")));
        codemode::revoke("s-own");
        sealing::uninstall();
    }

    /// #EXP-2123 (install-trust.json `keyMaker` newRoot = `refused`): an
    /// install that waits for approval starts no chat (no seal, nothing
    /// sent); the server's refusal of an inline seal reads the no-key
    /// refusal, never the raw text.
    #[test]
    fn a_waiting_install_starts_no_chat_and_the_servers_refusal_reads_no_key() {
        let _serial = serial();
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        fake.waits.store(true, std::sync::atomic::Ordering::SeqCst);
        sealing::install(fake.clone());
        let answer: Answer = Arc::new(|_, _| {
            json!({ "isError": true, "text": enet_core::key_maker::KEY_MAKER_REFUSAL })
        });
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "s-own", "root-own");
        let out = call(&grant, SEND_TOOL, json!({ "text": "start this", "deviceId": "d1" }));
        assert_eq!(out["error"], sealing::NO_KEY_REFUSAL, "{out}");
        assert!(calls_of(&server, SEND_TOOL).is_empty(), "nothing left this device");
        // Approved here, but the server still lists it as waiting.
        fake.waits.store(false, std::sync::atomic::Ordering::SeqCst);
        let out = call(&grant, SEND_TOOL, json!({ "text": "start this", "deviceId": "d1" }));
        assert!(calls_of(&server, SEND_TOOL).pop().unwrap()["seal"].is_object());
        assert_eq!(out["error"], sealing::NO_KEY_REFUSAL, "{out}");
        assert_eq!(fake.keyring.current("root-new"), None, "no root adopted");
        codemode::revoke("s-own");
        sealing::uninstall();
    }

    /// #FEED-215: a child sends into another tree whose row this install
    /// never synced (the real key holder has no root lookup of its own): the
    /// gateway asks the server for the tree (`sessions get`, 0 messages) and
    /// seals with that tree's key instead of failing "unknown session root".
    #[test]
    fn a_child_resolves_an_unsynced_trees_root_through_the_server() {
        let _serial = serial();
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        sealing::install(fake.clone());
        let far = enet_core::sealed::generate_tree_key();
        fake.keyring.set_current("root-far", 2, far.public);
        let answer: Answer = Arc::new(|tool, args| match tool {
            SESSIONS_TOOL if args["op"] == "get" && args["id"] == "s-far" => json!({
                "root": { "id": "root-far", "title": "Lead" },
                "children": [{ "id": "s-far", "rootId": "root-far" }],
                "messages": [],
            }),
            SESSIONS_TOOL if args["op"] == "get" => json!("Session not found"),
            _ => json!({ "sessionId": args["sessionId"], "messageId": "m", "status": "running", "deliverTo": null }),
        });
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "c-1", "root-own");

        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "s-far", "text": "hello lead" }));
        assert_eq!(out["messageId"], "m", "{out}");
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|_| Some(far.secret));
        assert_eq!(opened.text.as_deref(), Some("hello lead"));
        let gets = calls_of(&server, SESSIONS_TOOL);
        assert_eq!(gets.len(), 1, "{gets:?}");
        assert_eq!(gets[0]["messages"], 0, "the lookup reads no messages (marks nothing read)");
        assert_eq!(fake.keyring.root_of("s-far").as_deref(), Some("root-far"));

        // Learned: the next send needs no lookup.
        call(&grant, SEND_TOOL, json!({ "sessionId": "s-far", "text": "again" }));
        assert_eq!(calls_of(&server, SESSIONS_TOOL).len(), 1);
        codemode::revoke("c-1");
        sealing::uninstall();
    }

    /// #EXP-2592: a short id this device never synced is resolved by the
    /// server (`sessions get {id: <8 hex>, messages: 0}`, emcp ids.json):
    /// the answered tree is learned and the send goes out sealed to the
    /// full id, instead of "this device knows no single session".
    #[test]
    fn a_short_id_unknown_here_resolves_through_the_server() {
        let _serial = serial();
        const FAR: &str = "d634c614-0dd8-4dd9-8c39-0b54eed585ea";
        const FAR_ROOT: &str = "156f33cd-aaeb-441b-99fa-720198a2aeda";
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        sealing::install(fake.clone());
        let far = enet_core::sealed::generate_tree_key();
        fake.keyring.set_current(FAR_ROOT, 1, far.public);
        let answer: Answer = Arc::new(|tool, args| match tool {
            SESSIONS_TOOL if args["op"] == "get" && args["id"] == "d634c614" => json!({
                "root": { "id": FAR_ROOT, "title": "Lead" },
                "children": [{ "id": FAR, "rootId": FAR_ROOT }],
                "messages": [],
            }),
            SESSIONS_TOOL if args["op"] == "get" => json!("Session not found"),
            _ => json!({ "sessionId": args["sessionId"], "messageId": "m", "status": "running", "deliverTo": null }),
        });
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "c-2", "root-own");
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "d634c614", "text": "hello" }));
        assert_eq!(out["messageId"], "m", "{out}");
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        assert_eq!(sent["sessionId"], FAR, "the full id goes out");
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|_| Some(far.secret));
        assert_eq!(opened.text.as_deref(), Some("hello"));
        codemode::revoke("c-2");
        sealing::uninstall();
    }

    /// #EXP-2389: agents name sessions by their 8-character short id
    /// (`65606414`); the gateway knew full ids only, so every such send
    /// failed "unknown session root … try again in a moment" (52 on mint in
    /// a week). A unique prefix of a known session (or of the caller itself)
    /// now goes out as that full id; one nothing here knows, and a full id
    /// the server does not resolve, fail saying a retry cannot help.
    #[test]
    fn a_short_session_id_resolves_to_the_full_one_and_a_real_miss_is_not_transient() {
        let _serial = serial();
        const OWN: &str = "1b1ca526-7808-4deb-b981-5c6f9d6d2a6e";
        const OWN_ROOT: &str = "7ff05912-4741-4b6b-89a7-a13724307b07";
        const FAR: &str = "65606414-0dd8-4dd9-8c39-0b54eed585ea";
        const FAR_ROOT: &str = "156f33cd-aaeb-441b-99fa-720198a2aeda";
        const GONE: &str = "2d0b54bf-0000-0000-0000-000000000000";
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        sealing::install(fake.clone());
        let far = enet_core::sealed::generate_tree_key();
        fake.keyring.set_current(FAR_ROOT, 3, far.public);
        let own = enet_core::sealed::generate_tree_key();
        fake.keyring.set_current(OWN_ROOT, 1, own.public);
        // A synced row of the other tree (another coordinator's child).
        fake.keyring.note_root(FAR, FAR_ROOT);
        let answer: Answer = Arc::new(|tool, args| match tool {
            SESSIONS_TOOL if args["op"] == "get" => json!("Session not found"),
            _ => json!({ "sessionId": args["sessionId"], "messageId": "m", "status": "running", "deliverTo": null }),
        });
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, OWN, OWN_ROOT);

        // A message to another tree's session by its short id.
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "65606414", "text": "hello lead" }));
        assert_eq!(out["messageId"], "m", "{out}");
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        assert_eq!(sent["sessionId"], FAR, "the full id goes out");
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|_| Some(far.secret));
        assert_eq!(opened.text.as_deref(), Some("hello lead"));

        // A child start under the caller itself, by its short id.
        let out = call(&grant, SEND_TOOL, json!({ "parentId": "1b1ca526", "deviceId": "d1", "text": "child brief" }));
        assert_eq!(out["messageId"], "m", "{out}");
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        assert_eq!(sent["parentId"], OWN);
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|_| Some(own.secret));
        assert_eq!(opened.text.as_deref(), Some("child brief"));
        assert!(calls_of(&server, SESSIONS_TOOL).is_empty(), "known locally: no server lookup");

        // A short id nothing here knows: refused, and not as transient.
        let before = calls_of(&server, SEND_TOOL).len();
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "d22feeb5", "text": "lost" }));
        let err = out["error"].as_str().unwrap_or_default().to_string();
        assert!(err.contains("not a full session id") && err.contains("cannot help"), "{out}");
        assert!(!err.contains("try again in a moment"), "{out}");

        // A full id the server does not resolve: refused with the reason.
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": GONE, "text": "lost" }));
        let err = out["error"].as_str().unwrap_or_default().to_string();
        assert!(err.contains(GONE) && err.contains("cannot help"), "{out}");
        assert!(!err.contains("try again in a moment"), "{out}");
        assert_eq!(calls_of(&server, SEND_TOOL).len(), before, "nothing left this device");
        codemode::revoke(OWN);
        sealing::uninstall();
    }

    #[test]
    fn short_ids_are_hex_prefixes_only() {
        assert!(is_short_id("65606414"));
        assert!(is_short_id("65606414-0dd8"));
        assert!(!is_short_id("65606414-0dd8-4dd9-8c39-0b54eed585ea"), "a full id");
        assert!(!is_short_id("s-far"));
        assert!(!is_short_id("abc"));
        assert!(!is_short_id("----"));
    }

    /// #EXP-1483: a new chat's key is wrapped for its target device at
    /// creation, so that device's pickup opens the brief without waiting
    /// for a pending pass; a device with no known seal key keeps the old
    /// fallback (this install's wrap alone).
    #[test]
    fn a_new_chat_wraps_its_key_for_the_target_device() {
        let _serial = serial();
        let install = enet_core::PushKeypair::generate();
        let target = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService {
            install_public: Some(install.public()),
            device_installs: vec![("d-target".into(), "install-target".into(), sealing::b64url_encode(&target.public()))],
            ..Default::default()
        });
        sealing::install(fake.clone());
        let answer: Answer = Arc::new(|_, _| json!({ "sessionId": "root-new", "messageId": "m", "status": "queued", "deliverTo": null }));
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "s-own", "root-own");

        call(&grant, SEND_TOOL, json!({ "text": "start this", "deviceId": "d-target" }));
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let wraps = sent["seal"]["wraps"].as_array().unwrap();
        assert_eq!(wraps.iter().map(|w| w["installId"].as_str().unwrap()).collect::<Vec<_>>(), ["install-1", "install-target"]);
        let secret = sealing::unwrap_tree_key(&target.secret(), wraps[1]["wrapped"].as_str().unwrap()).unwrap();
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|_| Some(secret));
        assert_eq!(opened.text.as_deref(), Some("start this"));

        // A device without a known seal key: this install's wrap alone.
        call(&grant, SEND_TOOL, json!({ "text": "start that", "deviceId": "d-unknown" }));
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let wraps = sent["seal"]["wraps"].as_array().unwrap();
        assert_eq!(wraps.len(), 1);
        assert_eq!(wraps[0]["installId"], "install-1");
        codemode::revoke("s-own");
        sealing::uninstall();
    }

    /// #FEED-188: an idle chat older than sealing is only keyed at a
    /// claim, and the send is what would wake its device: the sender keys it.
    #[test]
    fn a_send_into_a_keyless_tree_keys_it_and_never_goes_out_plaintext() {
        let _serial = serial();
        let fake = install_fake();
        fake.roots.lock().unwrap().insert("s-a".into(), "root-a".into());
        let answer: Answer = Arc::new(|_, _| json!({ "sessionId": "s-a", "messageId": "m", "status": "running", "deliverTo": null }));
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "s-own", "root-own");

        call(&grant, SEND_TOOL, json!({ "sessionId": "s-a", "text": "PONG-7731" }));
        assert_eq!(*fake.created.lock().unwrap(), vec!["root-a".to_string()]);
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|epoch| fake.keyring.secret("root-a", epoch));
        assert_eq!(opened.text.as_deref(), Some("PONG-7731"));

        codemode::revoke("s-own");
        sealing::uninstall();
    }

    /// A keyless tree this install may not key (not a reader): a claim's key
    /// is waited for; #EDE-97: none within the wait = the send fails,
    /// nothing leaves (never plaintext).
    #[test]
    fn a_send_into_a_keyless_tree_it_may_not_key_waits_then_fails_never_plaintext() {
        let _serial = serial();
        let fake = install_fake();
        sealing::set_send_key_wait(std::time::Duration::from_millis(800));
        fake.roots.lock().unwrap().insert("s-a".into(), "root-a".into());
        fake.not_reader_of.lock().unwrap().push("root-a".into());
        let answer: Answer = Arc::new(|_, _| json!({ "sessionId": "s-a", "messageId": "m", "status": "running", "deliverTo": null }));
        let server = fake_server(answer, json!({}));
        let grant = gateway(&server, "s-own", "root-own");

        // Nobody keys root-a: the send fails, nothing leaves.
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "s-a", "text": "PONG-7731" }));
        assert!(out["error"].as_str().is_some_and(|e| e.contains("was not sent")), "{out}");
        assert!(calls_of(&server, SEND_TOOL).is_empty());

        // Its device keys it meanwhile (the claim): the send waits and seals.
        let tree = enet_core::sealed::generate_tree_key();
        let keyring_owner = fake.clone();
        let keyer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            keyring_owner.keyring.set_current("root-a", 1, tree.public);
        });
        call(&grant, SEND_TOOL, json!({ "sessionId": "s-a", "text": "PONG-7731" }));
        keyer.join().unwrap();
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let opened = enet_core::sealed::open_body(sent["text"].as_str().unwrap(), &|_| Some(tree.secret));
        assert_eq!(opened.text.as_deref(), Some("PONG-7731"));
        assert!(fake.created.lock().unwrap().is_empty(), "a tree it may not key is never keyed here");

        sealing::set_send_key_wait(sealing::SEND_KEY_WAIT);
        codemode::revoke("s-own");
        sealing::uninstall();
    }

    #[test]
    fn a_send_to_an_agent_or_app_seals_to_its_conversation() {
        let _serial = serial();
        let install = enet_core::PushKeypair::generate();
        let fake = Arc::new(crate::sealing::test_support::FakeService { install_public: Some(install.public()), ..Default::default() });
        sealing::install(fake.clone());
        let answer: Answer = Arc::new(|_, _| json!({ "sessionId": "conv-1", "messageId": "m", "status": "idle", "deliverTo": null }));

        // A keyed agent conversation: sealed to ITS current key, no new key.
        let conversation = enet_core::sealed::generate_tree_key();
        let server = fake_server(
            answer.clone(),
            json!({ "sessions.sendTarget": { "rootId": "conv-1", "epoch": 2, "publicKey": conversation.public_key(), "brief": null } }),
        );
        let grant = gateway(&server, "s-own", "root-own");
        call(&grant, SEND_TOOL, json!({ "agentId": "a1", "text": "review #EXP-1" }));
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        assert!(sent.get("seal").is_none(), "{sent}");
        let text = sent["text"].as_str().unwrap();
        assert!(text.starts_with("exp-sealed:v1:2:"), "{text}");
        let opened = enet_core::sealed::open_body(text, &|epoch| (epoch == 2).then_some(conversation.secret));
        assert_eq!(opened.text.as_deref(), Some("review #EXP-1"));
        assert_eq!(sent["agentId"], "a1");
        assert!(fake.created.lock().unwrap().is_empty());
        codemode::revoke("s-own");

        // A new app editor session: a fresh key rides as `seal`, the brief
        // is composed in, and the key is adopted under the new root.
        let server = fake_server(
            answer,
            json!({ "sessions.sendTarget": { "rootId": null, "epoch": null, "publicKey": null, "brief": "You edit the app Notes." } }),
        );
        let grant = gateway(&server, "s-own", "root-own");
        call(&grant, SEND_TOOL, json!({ "appId": "app-1", "text": " make it blue " }));
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        assert_eq!(sent["seal"]["installId"], "install-1");
        let secret = sealing::unwrap_tree_key(&install.secret(), sent["seal"]["wraps"][0]["wrapped"].as_str().unwrap()).unwrap();
        assert_eq!(fake.keyring.secret("conv-1", 1), Some(secret));
        assert_eq!(
            sealing::open_body_text("conv-1", sent["text"].as_str().unwrap()).as_deref(),
            Some("You edit the app Notes.\n\nmake it blue")
        );
        assert!(!sent.to_string().contains("blue"));
        codemode::revoke("s-own");
        sealing::uninstall();
    }

    #[test]
    fn an_answer_reseals_the_whole_card_and_an_escalation_seals_for_the_target() {
        let _serial = serial();
        let fx = fixture();
        let fake = install_fake();
        fixture_into(&fake.keyring, "root-1");
        let agent_tree = enet_core::sealed::generate_tree_key();
        fake.keyring.set_current("root-agent", 1, agent_tree.public);
        let open_question = fx["card"]["splits"][0]["envelope"].clone();
        let answer: Answer = Arc::new(move |tool, args| match tool {
            SESSIONS_TOOL if args["op"] == "get" => json!({
                "root": { "id": "root-1" },
                "children": [{ "id": "child-1" }],
                "messages": [{ "id": "q-1", "sessionId": "child-1", "card": open_question, "answeredAt": null }],
            }),
            _ => json!({ "sessionId": "child-1", "messageId": null, "status": "running" }),
        });
        let server = fake_server(answer, json!({ "sessions.escalateTarget": { "rootId": "root-agent" } }));
        let grant = gateway(&server, "root-1", "root-1");

        call(&grant, SEND_TOOL, json!({ "sessionId": "child-1", "answer": { "answers": ["Postgres"] } }));
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let sealed_card = sent["answer"]["sealedCard"].clone();
        assert_eq!(sent["answer"].as_object().unwrap().keys().collect::<Vec<_>>(), ["messageId", "sealedCard"]);
        assert_eq!(sent["answer"]["messageId"], "q-1");
        assert_eq!(sealed_card["answered"], true);
        assert!(!sent.to_string().contains("Postgres"), "{sent}");
        let card = sealing::open_card("root-1", &sealed_card).card;
        assert_eq!(card["answer"], "Postgres");
        assert_eq!(card["answers"], json!(["Postgres"]));
        assert_eq!(card["question"], "Which database?");
        // An invalid answer is refused before the upstream.
        let refused = call(&grant, SEND_TOOL, json!({ "sessionId": "child-1", "answer": { "answers": ["Postgres", "SQLite"] } }));
        assert_eq!(refused["error"], "This question takes one answer");

        call(&grant, SESSIONS_TOOL, json!({ "op": "escalate", "messageId": "q-1" }));
        let sent = calls_of(&server, SESSIONS_TOOL).into_iter().rev().find(|a| a["op"] == "escalate").unwrap();
        assert_eq!(sent["messageId"], "q-1");
        let opened = enet_core::sealed::open_card(&sent["sealedCard"], &|_| Some(agent_tree.secret));
        assert_eq!(opened.card["question"], "Which database?");
        assert!(server.calls.lock().unwrap().iter().any(|(t, _)| t == "trpc:sessions.escalateTarget"));
        codemode::revoke("root-1");
        sealing::uninstall();
    }

    /// #FEED-184, end to end through the gateway's HTTP: an agent on device
    /// A (a team agent, launched while A's key holder was still coming)
    /// sends text to, and answers the open question card in, a SEALED
    /// chat it started that runs on device B. Device B holds the tree
    /// secret; A holds it too (its starter's wrap) once its holder runs.
    /// Nothing reaches the server in clear, and B opens both.
    #[test]
    fn an_agent_on_device_a_messages_and_answers_a_sealed_chat_on_device_b() {
        let _serial = serial();
        sealing::uninstall();
        sealing::set_service_wait(std::time::Duration::from_secs(10));
        // Device B's tree key for the chat (root-b, child child-b).
        let tree = enet_core::sealed::generate_tree_key();
        let question = enet_core::sealed::seal_card(
            &tree.public,
            1,
            &json!({ "kind": "question", "question": "Ship 0.14.96 now?", "options": ["Yes", "No"], "multi": false, "custom": true }),
        )
        .unwrap();
        let answer: Answer = Arc::new(move |tool, args| match tool {
            SESSIONS_TOOL if args["op"] == "get" => json!({
                "root": { "id": "root-b" },
                "children": [{ "id": "child-b" }],
                "messages": [{ "id": "q-b", "sessionId": "child-b", "card": question, "answeredAt": null }],
            }),
            _ => json!({ "sessionId": args["sessionId"], "messageId": "m-b", "status": "running", "deliverTo": null }),
        });
        let server = fake_server(answer, json!({}));
        // Device A: eNet started, the install not registered yet.
        sealing::expect_service(true);
        let grant = gateway(&server, "agent-a", "agent-a");

        // A's key holder comes up while the send waits for it.
        let holder = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let fake = Arc::new(crate::sealing::test_support::FakeService::default());
            fake.keyring.insert_secret("root-b", 1, tree.secret);
            fake.keyring.set_current("root-b", 1, tree.public);
            fake.roots.lock().unwrap().insert("child-b".into(), "root-b".into());
            fake.roots.lock().unwrap().insert("root-b".into(), "root-b".into());
            sealing::install(fake);
        });
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "child-b", "text": "PING-184 from the Assistant" }));
        holder.join().unwrap();
        assert!(out.get("error").is_none(), "{out}");
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        let text = sent["text"].as_str().unwrap();
        assert!(text.starts_with(SEALED_BODY_PREFIX), "{text}");
        let opened_on_b = enet_core::sealed::open_body(text, &|_| Some(tree.secret));
        assert_eq!(opened_on_b.text.as_deref(), Some("PING-184 from the Assistant"));

        // The open question card of the chat: answered, re-sealed whole.
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "child-b", "answer": { "answers": ["Yes"] } }));
        assert!(out.get("error").is_none(), "{out}");
        let sent = calls_of(&server, SEND_TOOL).pop().unwrap();
        assert_eq!(sent["answer"]["messageId"], "q-b");
        assert!(sent["answer"].get("answers").is_none() && sent["answer"].get("answer").is_none(), "{sent}");
        let card = enet_core::sealed::open_card(&sent["answer"]["sealedCard"], &|_| Some(tree.secret)).card;
        assert_eq!(card["answer"], "Yes");
        assert_eq!(card["question"], "Ship 0.14.96 now?");
        for (tool, args) in server.calls.lock().unwrap().iter() {
            let args = args.to_string();
            assert!(!args.contains("PING-184") && !args.contains("\"Yes\""), "{tool} went out in clear: {args}");
        }

        codemode::revoke("agent-a");
        sealing::uninstall();
        sealing::expect_service(false);
        sealing::set_service_wait(sealing::SERVICE_WAIT);
    }

    /// #EXP-2118: an agent launched before its device's key holder runs (or
    /// is even expected: the daemon's first seconds) keeps its gateway
    /// route; a card in that window is refused here, one while the holder is
    /// coming waits for it and goes sealed. Nothing reaches the server in clear.
    #[test]
    fn a_holder_that_comes_up_after_the_launch_seals_the_agents_cards() {
        let _serial = serial();
        sealing::uninstall();
        sealing::expect_service(false);
        sealing::set_service_wait(std::time::Duration::from_secs(10));
        let server = fake_server(Arc::new(|_, _| json!({ "messageId": "m" })), json!({}));
        let grant = gateway(&server, "boot-2118", "boot-2118");
        let show = || call(&grant, SHOW_TOOL, json!({ "plan": { "pages": [{ "text": "CLEAR-2118" }] } }));
        let out = show();
        assert!(out["error"].as_str().is_some_and(|e| e.contains("key holder is not running")), "{out}");
        assert!(calls_of(&server, SHOW_TOOL).is_empty());

        // The same agent, the same route: the holder comes up.
        sealing::expect_service(true);
        let tree = enet_core::sealed::generate_tree_key();
        let holder = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let fake = Arc::new(crate::sealing::test_support::FakeService::default());
            fake.keyring.insert_secret("boot-2118", 1, tree.secret);
            fake.keyring.set_current("boot-2118", 1, tree.public);
            fake.roots.lock().unwrap().insert("boot-2118".into(), "boot-2118".into());
            sealing::install(fake);
        });
        let out = show();
        holder.join().unwrap();
        assert!(out.get("error").is_none(), "{out}");
        let sent = calls_of(&server, SHOW_TOOL).pop().unwrap();
        let card = enet_core::sealed::open_card(&sent["sealedCard"], &|_| Some(tree.secret)).card;
        assert_eq!(card["pages"][0]["text"], "CLEAR-2118");
        assert!(card.get("plan").is_none(), "pages only (#EXP-2296)");
        for (tool, args) in server.calls.lock().unwrap().iter() {
            assert!(!args.to_string().contains("CLEAR-2118"), "{tool} went out in clear: {args}");
        }
        codemode::revoke("boot-2118");
        sealing::uninstall();
        sealing::expect_service(false);
        sealing::set_service_wait(sealing::SERVICE_WAIT);
    }

    /// #FEED-184: a key holder that is coming but never runs refuses the
    /// send and the answer (nothing in clear); #EDE-97: none coming at all
    /// refuses too.
    #[test]
    fn a_coming_key_holder_that_never_runs_refuses_instead_of_sending_in_clear() {
        let _serial = serial();
        sealing::uninstall();
        sealing::set_service_wait(std::time::Duration::from_millis(400));
        let sealed_card = enet_core::sealed::seal_card(
            &enet_core::sealed::generate_tree_key().public,
            1,
            &json!({ "kind": "question", "question": "Q?", "options": ["A"], "custom": true }),
        )
        .unwrap();
        let answer: Answer = Arc::new(move |tool, args| match tool {
            SESSIONS_TOOL if args["op"] == "get" => json!({
                "root": { "id": "root-b" },
                "messages": [{ "id": "q-b", "sessionId": "child-b", "card": sealed_card, "answeredAt": null }],
            }),
            _ => json!({ "sessionId": "child-b", "messageId": "m", "status": "running" }),
        });
        let server = fake_server(answer, json!({}));
        sealing::expect_service(true);
        let grant = gateway(&server, "agent-a", "agent-a");
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "child-b", "text": "CLEAR-184" }));
        assert!(out["error"].as_str().is_some_and(|e| e.contains("not running yet")), "{out}");
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "child-b", "answer": { "answers": ["A"] } }));
        assert!(out["error"].as_str().is_some_and(|e| e.contains("not running yet")), "{out}");
        assert!(calls_of(&server, SEND_TOOL).is_empty());

        // A holder that runs but cannot open the card: refused too.
        let fake = install_fake();
        fake.roots.lock().unwrap().insert("child-b".into(), "root-b".into());
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "child-b", "answer": { "answers": ["A"] } }));
        assert!(out["error"].as_str().is_some_and(|e| e.contains("could not be opened")), "{out}");
        assert!(calls_of(&server, SEND_TOOL).is_empty());
        sealing::uninstall();

        // #EDE-97: no key holder will ever come (eNet off): still refused,
        // never plaintext...
        sealing::expect_service(false);
        let out = call(&grant, SEND_TOOL, json!({ "sessionId": "child-b", "text": "NOT-PLAIN" }));
        assert!(out["error"].as_str().is_some_and(|e| e.contains("key holder is not running")), "{out}");
        assert!(calls_of(&server, SEND_TOOL).is_empty());
        // (Only a clear tree takes plaintext: see
        // `without_a_key_holder_a_send_into_a_sealed_tree_fails_here_with_what_to_do`;
        // the clear set is process-global, so not root-b here.)
        codemode::revoke("agent-a");
        sealing::set_service_wait(sealing::SERVICE_WAIT);
    }

    #[test]
    fn opening_merges_filed_pictures_and_locks_what_cannot_open() {
        let _serial = serial();
        let fake = install_fake();
        let card = json!({ "kind": "plan", "pages": [{ "text": "p" }], "pictures": [
            { "label": "web-a", "caption": "Before", "attachmentId": null },
            { "label": "web-b", "caption": "After", "attachmentId": "att-b", "width": 4 },
        ] });
        let transform = SealingTransform::new("s", "r", None);
        let sealed = transform.seal_card("r", &card).unwrap();
        assert_eq!(
            sealed["pictures"],
            json!([{ "label": "web-a" }, { "label": "web-b", "attachmentId": "att-b" }]),
            "the projection only: a picture still to upload by its label"
        );
        let none = transform.seal_card("r", &json!({ "kind": "plan", "pages": [{ "text": "p" }], "pictures": [{ "caption": "x", "attachmentId": null }] })).unwrap();
        assert!(none.get("pictures").is_none());
        let opened = open_card_for_agent("r", &sealed, None, true);
        assert!(opened.get("locked").is_none());
        assert_eq!(opened["pictures"], card["pictures"], "the sealed pictures stay whole");
        // web-a uploaded later (the server filed it on its clear entry; a
        // clear id never replaces a sealed one).
        let mut filed = sealed.clone();
        filed["pictures"] = json!([{ "label": "web-a", "attachmentId": "att-a" }, { "label": "web-b", "attachmentId": "att-x" }]);
        let opened = open_card_for_agent("r", &filed, None, true);
        assert_eq!(opened["pictures"][0]["attachmentId"], "att-a");
        assert_eq!(opened["pictures"][0]["caption"], "Before");
        assert_eq!(opened["pictures"][1]["attachmentId"], "att-b");
        // Another tree's content: locked, the clear part kept.
        let other = enet_core::sealed::generate_tree_key();
        let foreign = enet_core::sealed::seal_card(&other.public, 1, &json!({ "kind": "report", "summary": "x" })).unwrap();
        let body = enet_core::sealed::seal_body(&other.public, 1, "hidden").unwrap();
        let result = transform.result(
            "exponential_sessions",
            &json!({}),
            json!({ "content": [{ "type": "text", "text": json!({ "id": "m", "rootId": "r2", "body": body, "card": foreign }).to_string() }] }),
        );
        let out: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(out["body"], sealing::LOCKED_TEXT);
        assert_eq!(out["card"], json!({ "kind": "report", "locked": sealing::LOCKED_TEXT }));
        assert_eq!(fake.keyring.root_of("m").as_deref(), Some("r2"), "id + rootId pairs are learned");
        sealing::uninstall();
    }

    // --- card builders vs the TS reference --------------------------------

    fn stack() -> Value {
        json!({ "version": "1.0", "root": { "id": "s", "component": "Stack", "children": [
            { "id": "r", "component": "Row", "props": { "title": "Tests" }, "slots": { "trailing": { "id": "g", "component": "Badge", "props": { "text": "Green" } } } }
        ] } })
    }

    #[test]
    fn the_plan_card_matches_build_plan_card() {
        let input = ShowInput::parse(&json!({
            "plan": { "title": " Paged ", "pages": [
                { "title": "Layout", "text": " The card. ", "pictures": ["web-a"] },
                { "question": { "id": " scope ", "prompt": "Scope?", "options": [{ "label": " All ", "description": " every board " }, { "label": "One" }] } },
            ] },
            "pictures": [{ "label": "web-a", "caption": "  " }],
        }))
        .unwrap();
        let card = build_show_card(&input).unwrap();
        let question = json!({ "id": "scope", "prompt": "Scope?", "multi": false, "custom": true, "options": [
            { "label": "All", "description": "every board", "picture": null },
            { "label": "One", "description": null, "picture": null },
        ] });
        // #EXP-2296: pages only, no `plan` markdown or `questions` copy.
        assert_eq!(
            card,
            json!({
                "kind": "plan",
                "title": "Paged",
                "pages": [
                    { "title": "Layout", "text": "The card.", "pictures": ["web-a"], "question": null },
                    { "title": null, "text": null, "pictures": [], "question": question },
                ],
                "pictures": [{ "label": "web-a", "attachmentId": null, "width": null, "height": null, "caption": null }],
                "surface": null,
                "decision": null, "fresh": null, "feedback": null, "answers": null, "surfaceData": null,
            })
        );
        assert_eq!(domain::plan_card::plan_pages(&card).len(), 2);
        assert_eq!(domain::plan_card::plan_markdown(&card), "## Layout\n\nThe card.\n\n![web-a](upload:web-a)");
        let undeclared = ShowInput::parse(&json!({ "plan": { "pages": [{ "text": "![x](upload:web-b)" }] } })).unwrap();
        assert_eq!(
            build_show_card(&undeclared).unwrap_err(),
            "plan.pages[0].text's ![…](upload:web-b) names the picture \"web-b\", which is not in pictures: declare it as {label: \"web-b\"}"
        );
        let twice = ShowInput::parse(&json!({ "plan": { "pages": [
            { "question": { "id": "a", "prompt": "A", "options": [{ "label": "x" }] } }, { "question": { "id": "a", "prompt": "B", "options": [{ "label": "y" }] } }
        ] } }))
        .unwrap();
        assert_eq!(build_show_card(&twice).unwrap_err(), "plan.pages: the question id \"a\" is used twice");
    }

    /// #EXP-2296: the old `plan: {text, questions}` input is refused with the
    /// server's message; any other unknown field names itself.
    #[test]
    fn the_old_plan_text_input_is_refused() {
        for old in [
            json!({ "plan": { "text": "p" } }),
            json!({ "plan": { "text": "p", "pages": [{ "text": "x" }] } }),
            json!({ "plan": { "pages": [{ "text": "x" }], "questions": [] } }),
        ] {
            assert_eq!(ShowInput::parse(&old).unwrap_err(), PLAN_TEXT_INPUT_GONE);
        }
        assert_eq!(
            ShowInput::parse(&json!({ "plan": { "pages": [{ "text": "x" }], "steps": 1 } })).unwrap_err(),
            "plan: unknown field steps; plan takes title + pages"
        );
        assert_eq!(ShowInput::parse(&json!({ "plan": { "title": "T" } })).unwrap_err(), "plan.pages: expected an array");
        assert_eq!(build_show_card(&ShowInput::parse(&json!({ "plan": { "pages": [] } })).unwrap()).unwrap_err(), "plan.pages: at least one page");
    }

    #[test]
    fn a_paged_plan_page_needs_content() {
        let empty = ShowInput::parse(&json!({ "plan": { "pages": [{ "title": "Only a title" }] } })).unwrap();
        assert_eq!(build_show_card(&empty).unwrap_err(), "plan.pages[0] is empty: give it text, pictures, a surface or a question");
        let undeclared = ShowInput::parse(&json!({ "plan": { "pages": [{ "pictures": ["web-b"] }] } })).unwrap();
        assert!(build_show_card(&undeclared).unwrap_err().contains("\"web-b\""));
        let ask = ShowInput::parse(&json!({
            "ask": { "question": "Which?", "options": [{ "label": "A" }], "text": " Two drafts. ", "pictures": ["web-a"] },
            "pictures": [{ "label": "web-a" }],
        }))
        .unwrap();
        let card = build_show_card(&ask).unwrap();
        assert_eq!(card["text"], json!("Two drafts."));
        assert_eq!(card["textPictures"], json!(["web-a"]));
    }

    #[test]
    fn a_page_surface_is_validated_and_stored_only_when_set() {
        let input = ShowInput::parse(&json!({
            "plan": { "title": "Paged", "pages": [
                { "title": "Layout", "text": "The card.", "surface": stack() },
                { "surface": stack() },
                { "text": "No view." },
            ] },
        }))
        .unwrap();
        let card = build_show_card(&input).unwrap();
        let stored = validate_card_surface(Some(&stack())).unwrap();
        assert_eq!(
            card["pages"],
            json!([
                { "title": "Layout", "text": "The card.", "pictures": [], "surface": stored, "question": null },
                { "title": null, "text": null, "pictures": [], "surface": stored, "question": null },
                { "title": null, "text": "No view.", "pictures": [], "question": null },
            ])
        );
        // Never in the markdown; a surface-only page is a page.
        assert!(card.get("plan").is_none());
        assert_eq!(domain::plan_card::plan_markdown(&card), "## Layout\n\nThe card.\n\nNo view.");
        let pages = domain::plan_card::plan_pages(&card);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[1].surface.as_ref(), Some(&stored));
        assert_eq!(pages[2].surface, None);
        let strict = ShowInput::parse(&json!({ "plan": { "pages": [{ "surface": { "version": "1.0", "root": {}, "extra": 1 } }] } }));
        assert_eq!(strict.unwrap_err(), "plan.pages[0].surface: unrecognized key \"extra\"");
        let card_root = ShowInput::parse(&json!({ "plan": { "pages": [{ "text": "x" }, { "surface": { "version": "1.0", "root": { "id": "c", "component": "Card" } } }] } })).unwrap();
        assert_eq!(build_show_card(&card_root).unwrap_err(), format!("plan.pages[1].surface: {SHOW_CARD_ROOT_ERROR}"));
        let old = ShowInput::parse(&json!({ "plan": { "pages": [{ "surface": { "root": { "id": "s", "component": "Stack" } } }] } })).unwrap();
        assert!(build_show_card(&old).unwrap_err().starts_with("plan.pages[0].surface"));
    }

    #[test]
    fn the_question_card_matches_build_question_card() {
        let input = ShowInput::parse(&json!({
            "ask": { "question": "Which?", "options": [{ "label": "A", "picture": "web-a" }, { "label": "B" }], "multi": true },
            "pictures": [{ "label": "web-a", "caption": "Look" }],
            "result": false,
        }))
        .unwrap();
        let card = build_show_card(&input).unwrap();
        assert_eq!(
            card,
            json!({
                "kind": "question", "question": "Which?", "options": ["A", "B"],
                "optionPictures": ["web-a", null],
                "pictures": [{ "label": "web-a", "attachmentId": null, "width": null, "height": null, "caption": "Look" }],
                "multi": true, "custom": true, "surface": null, "answer": null, "answers": null, "surfaceData": null,
                "result": false,
            })
        );
        let closed = ShowInput::parse(&json!({ "ask": { "question": "Q", "options": [], "custom": false } })).unwrap();
        assert_eq!(
            build_show_card(&closed).unwrap_err(),
            "options has no options and custom: false, so it cannot be answered: add options or allow custom"
        );
        let both = ShowInput::parse(&json!({ "ask": { "question": "Q", "options": [] }, "plan": { "pages": [{ "text": "p" }] } })).unwrap();
        assert_eq!(build_show_card(&both).unwrap_err(), "Pass ask or plan, not both: one card per call.");
        assert!(ShowInput::parse(&json!({ "bogus": 1 })).unwrap_err().contains("unrecognized key \"bogus\""));
        assert!(ShowInput::parse(&json!({ "pictures": [{ "label": "web chats" }] })).is_err());
        assert!(ShowInput::parse(&json!({ "replace": 1 })).is_err());
    }

    /// #FEED-395: the gateway refused `withdraw` because only the server's
    /// schema had learnt it.
    #[test]
    fn show_takes_every_argument_the_server_offers() {
        fn schemas<'a>(value: &'a Value, out: &mut Vec<&'a Map<String, Value>>) {
            match value {
                Value::Object(obj) => {
                    if obj.get("name").and_then(Value::as_str) == Some(SHOW_TOOL) {
                        out.extend(obj.get("inputSchema").and_then(|s| s.get("properties")).and_then(Value::as_object));
                    }
                    obj.values().for_each(|v| schemas(v, out));
                }
                Value::Array(items) => items.iter().for_each(|v| schemas(v, out)),
                _ => {}
            }
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../web/src/lib/emcp/__snapshots__/tool-surface.json");
        let surface: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut found = Vec::new();
        schemas(&surface, &mut found);
        assert!(!found.is_empty(), "no {SHOW_TOOL} in the tool surface");
        let written_here = ["sealedCard", "kind", "askText", "listenerCopies"];
        for key in found.iter().flat_map(|properties| properties.keys()) {
            assert!(written_here.contains(&key.as_str()) || SHOW_KEYS.contains(&key.as_str()), "the gateway refuses `{key}`");
        }
    }

    #[test]
    fn the_surface_card_matches_build_surface_card_and_the_show_checks() {
        let input = ShowInput::parse(&json!({ "surface": stack(), "title": " Results ", "description": " Before and after " })).unwrap();
        let card = build_show_card(&input).unwrap();
        let mut surface = stack();
        surface["data"] = Value::Null;
        assert_eq!(card, json!({ "kind": "surface", "surface": surface, "title": "Results", "description": "Before and after" }));

        // Pictures alone: a Card holding the title.
        let pictures = ShowInput::parse(&json!({ "pictures": [{ "label": "web-chats" }, { "label": "ios-chats" }] })).unwrap();
        let card = build_show_card(&pictures).unwrap();
        assert_eq!(card["surface"]["root"]["children"][0]["props"]["text"], "web-chats, ios-chats");
        assert_eq!(card["pictures"].as_array().unwrap().len(), 2);
        assert!(card.get("result").is_none());

        // Text only alone is refused; a Card root is refused.
        let text = ShowInput::parse(&json!({ "surface": { "version": "1.0", "root": { "id": "s", "component": "Stack", "children": [{ "id": "t", "component": "Text", "props": { "text": "hi" } }] } } })).unwrap();
        assert_eq!(build_show_card(&text).unwrap_err(), SHOW_TEXT_ONLY_ERROR);
        // Not a node / an unknown component: the reducer's verdict.
        let bad = ShowInput::parse(&json!({ "surface": { "version": "1.0", "root": { "component": "Stack" } } })).unwrap();
        assert_eq!(build_show_card(&bad).unwrap_err(), "surface.root must be a genUI node: {id, component, props?, children?}");
        let unknown = ShowInput::parse(&json!({ "surface": { "version": "1.0", "root": { "id": "s", "component": "Stack", "children": [{ "id": "x", "component": "Blink" }] } } })).unwrap();
        assert!(build_show_card(&unknown).unwrap_err().starts_with("surface is not valid in the genUI core catalog: "));
        let empty = ShowInput::parse(&json!({})).unwrap();
        assert_eq!(build_show_card(&empty).unwrap_err(), "Pass surface, ask, plan or pictures.");
    }

    #[test]
    fn answered_cards_match_card_answer() {
        let plan = json!({ "kind": "plan", "pages": [{ "text": "p" }, { "question": { "id": "scope", "prompt": "Scope?", "options": [{ "label": "All" }], "custom": false } }] });
        let input = json!({ "decision": "approved", "fresh": true, "feedback": " go ", "answers": { "scope": [" All "] } });
        let out = answered_card(&plan, input.as_object().unwrap()).unwrap();
        assert_eq!(out["decision"], "approved");
        assert_eq!(out["fresh"], true);
        assert_eq!(out["feedback"], "go");
        assert_eq!(out["answers"], json!({ "scope": ["All"] }));
        let missing = json!({ "decision": "approved" });
        assert_eq!(answered_card(&plan, missing.as_object().unwrap()).unwrap_err(), "Answer every question to approve");
        let question = json!({ "kind": "question", "question": "Q", "options": ["A", "B"], "multi": true });
        let out = answered_card(&question, json!({ "answers": ["A", "B"] }).as_object().unwrap()).unwrap();
        assert_eq!(out["answer"], "A, B");
        let free = answered_card(&question, json!({ "answer": " typed " }).as_object().unwrap()).unwrap();
        assert_eq!(free["answer"], "typed");
        assert_eq!(free["answers"], json!(["typed"]));
    }

    #[test]
    fn issue_refs_finds_each_identifier_once() {
        assert_eq!(issue_refs("Fix #EXP-12 and #APP-3, again #EXP-12; not a#EXP-1 or #exp-2 or #EXP-"), ["EXP-12", "APP-3"]);
    }

    #[test]
    fn the_plan_ask_text_matches_bus_ask_text() {
        let card = json!({ "kind": "plan", "pages": [{ "text": "1. One" }, { "question": { "id": "scope", "prompt": "Scope?", "options": [{ "label": "All" }, { "label": "One" }] } }] });
        assert_eq!(
            ask_text("s-1", &card),
            "Proposes a plan:\n\n1. One\n\nQuestions:\n- scope: Scope? (All | One)\n\nDecide with exponential_sessions_send({sessionId: \"s-1\", answer: {…}}) where answer = {decision: \"approved\" | \"rejected\", answers: {\"<question id>\": [\"<option>\"]}, feedback: \"<text>\"} if it is yours to decide; otherwise end your turn, a person decides in the card."
        );
    }

    #[test]
    fn upload_embeds_finds_every_label() {
        assert_eq!(upload_embeds("![a](upload:web-a) and ![b](upload:ios-b) ![c](upload:bad label)"), ["web-a", "ios-b"]);
    }

    /// #FEED-185: a process with no key holder (and none coming) that knows
    /// the target tree is sealed refuses the send on the device with what to
    /// do, never sends it in clear; a keyless tree still takes plaintext.
    #[test]
    fn without_a_key_holder_a_send_into_a_sealed_tree_fails_here_with_what_to_do() {
        let _serial = serial();
        sealing::uninstall();
        sealing::expect_service(false);
        let tree = sealing::generate_tree_key();
        sealing::note_sessions(&[
            domain::rows::SessionRow {
                id: "root-185".into(),
                seal_public_key: Some(sealing::b64url_encode(&tree.public)),
                seal_epoch: Some(1),
                ..Default::default()
            },
            domain::rows::SessionRow { id: "child-185".into(), root_id: Some("root-185".into()), parent_id: Some("root-185".into()), ..Default::default() },
            domain::rows::SessionRow { id: "plain-185".into(), ..Default::default() },
            domain::rows::SessionRow { id: "clear-185".into(), clear_tree: true, ..Default::default() },
        ]);
        let transform = SealingTransform::new("root-185", "root-185", None);
        for target in ["child-185", "root-185"] {
            let err = transform.request(SEND_TOOL, json!({ "sessionId": target, "text": "PING-185" })).unwrap_err();
            assert!(err.contains("key holder is not running") && err.contains("restart"), "{err}");
            assert!(!err.contains("update"), "{err}");
        }
        // #FEED-192: an end still goes, its summary stays on this device
        // (an end with no summary goes as given).
        let ended = transform.request(SESSIONS_TOOL, json!({ "op": "end", "summary": "done" })).unwrap();
        assert_eq!(ended, json!({ "op": "end" }));
        let bare = transform.request(SESSIONS_TOOL, json!({ "op": "end" })).unwrap();
        assert_eq!(bare, json!({ "op": "end" }));
        // #EDE-97: a keyless tree fails as well (no silent plaintext)...
        let other = SealingTransform::new("plain-185", "plain-185", None);
        let err = other.request(SEND_TOOL, json!({ "sessionId": "plain-185", "text": "not legal" })).unwrap_err();
        assert!(err.contains("key holder is not running"), "{err}");
        let err = other.request(SHOW_TOOL, json!({ "ask": { "question": "Q?", "options": [{ "label": "A" }] } })).unwrap_err();
        assert!(err.contains("key holder is not running"), "{err}");
        // ...a new session too (never started in clear through the gateway)...
        let err = other.request(SEND_TOOL, json!({ "text": "a new chat" })).unwrap_err();
        assert!(err.contains("a new session was not sent"), "{err}");
        // ...only a clear tree takes plaintext.
        let clear = SealingTransform::new("clear-185", "clear-185", None);
        let out = clear.request(SEND_TOOL, json!({ "sessionId": "clear-185", "text": "clear is legal" })).unwrap();
        assert_eq!(out["text"], "clear is legal");
        let ended = clear.request(SESSIONS_TOOL, json!({ "op": "end", "summary": "done" })).unwrap();
        assert_eq!(ended["summary"], "done");
    }

    /// #FEED-185 / #EDE-97: a send to an agent (or app) conversation with
    /// no key holder fails here, keyed, keyless or not known; only a clear
    /// conversation goes as given.
    #[test]
    fn without_a_key_holder_a_send_to_a_keyed_agent_conversation_fails_here() {
        let _serial = serial();
        sealing::uninstall();
        sealing::expect_service(false);
        let tree = sealing::generate_tree_key();
        let answer: Answer = Arc::new(|_, _| json!({ "ok": true }));
        let keyed = fake_server(
            answer.clone(),
            json!({ "sessions.sendTarget": { "rootId": "agent-root-185", "epoch": 1, "publicKey": sealing::b64url_encode(&tree.public) } }),
        );
        let trpc = Arc::new(TrpcClient::new(&keyed.url, Arc::new(api::StaticToken("t".into()))));
        let transform = SealingTransform::new("own-185", "own-185", Some(trpc));
        let agent = "00000000-0000-4000-8000-000000000185";
        let err = transform.request(SEND_TOOL, json!({ "agentId": agent, "text": "PING-185" })).unwrap_err();
        assert!(err.contains("key holder is not running") && err.contains("restart"), "{err}");

        let keyless = fake_server(answer, json!({ "sessions.sendTarget": { "rootId": "agent-root-2", "epoch": null, "publicKey": null } }));
        let trpc = Arc::new(TrpcClient::new(&keyless.url, Arc::new(api::StaticToken("t".into()))));
        let transform = SealingTransform::new("own-185", "own-185", Some(trpc));
        let err = transform.request(SEND_TOOL, json!({ "agentId": agent, "text": "not legal" })).unwrap_err();
        assert!(err.contains("key holder is not running"), "{err}");

        let unknown = SealingTransform::new("own-185", "own-185", None);
        let err = unknown.request(SEND_TOOL, json!({ "agentId": agent, "text": "not known here" })).unwrap_err();
        assert!(err.contains("key holder is not running"), "{err}");

        sealing::note_clear_tree("agent-root-clear");
        let clear = fake_server(
            Arc::new(|_, _| json!({ "ok": true })),
            json!({ "sessions.sendTarget": { "rootId": "agent-root-clear", "epoch": null, "publicKey": null } }),
        );
        let trpc = Arc::new(TrpcClient::new(&clear.url, Arc::new(api::StaticToken("t".into()))));
        let transform = SealingTransform::new("own-185", "own-185", Some(trpc));
        let out = transform.request(SEND_TOOL, json!({ "agentId": agent, "text": "clear is legal" })).unwrap();
        assert_eq!(out["text"], "clear is legal");
    }
}
