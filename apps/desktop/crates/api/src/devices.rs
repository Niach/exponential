//! Typed `devices.*` tRPC mirrors (EXP-403 registered devices). Shapes
//! verified against `apps/web/src/lib/trpc/devices.ts`.
//!
//! Desktops call [`register`] from control-channel start (kind `desktop`);
//! the headless `exponential` daemon registers as kind `server` and then
//! [`heartbeat`]s to keep `last_seen_at` fresh — `ok: false` from a
//! heartbeat means the row was removed in the UI and the caller should
//! re-register. Registration is best-effort everywhere: a failed register
//! must never break control-channel start (callers ignore the error).
//!
//! There is no read side here any more (EXP-485): the "My devices" rows
//! stream over the synced `devices` shape, and [`latest_versions`] is the
//! one query left — instance config (`CLIENT_LATEST_VERSION_*`) that sync
//! cannot carry. [`DeviceEntry`] stays as the shape the UI maps synced rows
//! into.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::trpc::TrpcClient;

/// `devices.register` input. `kind` is `"desktop"` or `"server"`;
/// `platform` is `std::env::consts::OS` (`linux`/`macos`/`windows`);
/// `version` is the marketing version (registering also CONSUMES a pending
/// web "Update" request server-side).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterDevice<'a> {
    pub device_id: &'a str,
    pub label: &'a str,
    pub kind: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<&'a str>,
    /// Runnable agents (installed AND signed in since EXP-409).
    pub agents: &'a [String],
    /// EXP-409: installed but signed out. Skipped when empty so older
    /// servers with a strict input schema never see the field.
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    pub unauthed_agents: &'a [String],
    /// EXP-749: the subset of `agents` that can run on the ACP engine here.
    /// ALWAYS sent by a build that knows about it, empty list included — the
    /// column's NULL means "an older build registered this row, assume every
    /// agent", so an omitted field and an empty one are different answers.
    /// Remote pickers never FILTER on it; they say which agents cannot run
    /// a session on that machine (EXP-773: there is no fallback transport).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acp_agents: Option<&'a [String]>,
    pub caps: &'a [String],
    /// EXP-481: this machine's launch defaults, applied server-side ONLY as
    /// a first-ever seed (the server copy is authoritative after that). The
    /// `coding::remote_admin::defaults_wire` JSON, passed as a raw value —
    /// `api` deliberately does not depend on `coding`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_defaults: Option<&'a serde_json::Value>,
    /// EXP-484: who is signed in to each agent CLI here
    /// (`coding::agent_usage`'s `agentAccounts` map, passed as a raw value —
    /// `api` deliberately does not depend on `coding`). Skipped when absent,
    /// and the server leaves the column untouched on conflict, so an older
    /// build's re-register never blanks a row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_accounts: Option<&'a serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<&'a str>,
    /// EXP-1196: the device readiness block (`coding::device_doctor`'s
    /// `DeviceDoctor`, as a raw value). Skipped when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doctor: Option<&'a serde_json::Value>,
    /// #EXP-2248: the device's Models report (`etalk::device_models`, as a
    /// raw value). Skipped when absent (the column stays as it was).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<&'a serde_json::Value>,
    /// EXP-1417: the first register of a fresh LAUNCH of this build. Only a
    /// launch brings back a machine its owner removed; a heartbeat-miss
    /// recovery, a re-dial or an advertisement refresh sends `false`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub launch: bool,
    /// FEED-154: proof this process holds the machine key
    /// ([`crate::device_identity::cli_device_key`]). Without it the row
    /// registers but cannot share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<&'a crate::device_identity::KeyProof>,
}

#[derive(Debug, Deserialize)]
struct OkResult {
    // Decoded for envelope validation; register/rename callers don't branch
    // on it (their failures surface as HTTP errors).
    #[serde(default)]
    #[allow(dead_code)]
    ok: bool,
}

/// `devices.register` output (EXP-481): the CURRENT server copy of the
/// launch defaults (post-seed) so the device converges immediately instead
/// of waiting a heartbeat. Every field defaulted: an unset column is
/// omitted.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterResult {
    #[serde(default)]
    pub ok: bool,
    /// EXP-1417: the owner removed this machine; nothing was written. The
    /// next LAUNCH of the build registers it again.
    #[serde(default)]
    pub removed: bool,
    /// FEED-154: the key proof landed and this account holds the machine's
    /// pinned key (it may share the machine).
    #[serde(default)]
    pub key_accepted: bool,
    #[serde(default)]
    pub launch_defaults: Option<serde_json::Value>,
    #[serde(default)]
    pub launch_defaults_updated_at: Option<String>,
}

/// `devices.register` — upsert this machine for the signed-in user.
pub fn register(trpc: &TrpcClient, input: &RegisterDevice) -> Result<RegisterResult, ApiError> {
    trpc.mutation("devices.register", input)
}

/// The `{deviceId}` body shared by `remove` and `requestUpdate`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceIdInput<'a> {
    device_id: &'a str,
}

/// `devices.heartbeat` input (EXP-411): the live-session count rides every
/// beat so a pending update request can read "queued behind sessions"
/// instead of spinning forever.
/// EXP-481: `defaults_synced_at` is the launch-defaults stamp this device
/// last converged to (`null` = never) — the server answers the current copy
/// only when it differs, keeping the steady-state beat tiny.
/// EXP-484 widened it with the two agent-status columns; both are skipped
/// when absent, so a beat that has nothing new to say keeps its historic
/// byte-for-byte body (and the server leaves the columns alone).
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatInput<'a> {
    pub device_id: &'a str,
    pub active_sessions: u32,
    /// ALWAYS present (`null` = never converged).
    pub defaults_synced_at: Option<&'a str>,
    /// `coding::agent_usage`'s `agentAccounts` map, as a raw value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_accounts: Option<&'a serde_json::Value>,
    /// Its `agentUsage` map. The server stamps `agent_usage_at` when this
    /// rides along — which is why hosts only send it when it CHANGED.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_usage: Option<&'a serde_json::Value>,
    /// EXP-1196: the device readiness block, sent only when its items
    /// CHANGED since the last send (like `agent_usage`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doctor: Option<&'a serde_json::Value>,
    /// #EXP-2248: the Models report, sent only when it CHANGED since the
    /// last accepted beat (like `doctor`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<&'a serde_json::Value>,
    /// NEW-5: the session ids this host process runs right now (cap
    /// [`LIVE_SESSION_IDS_CAP`]). Present = the server treats a `busy`
    /// session on this device that is NOT listed as a dead process
    /// (idle + `blocked: stuck`); absent = no claim either way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_session_ids: Option<&'a [String]>,
    /// EXP-1374: for each live session whose engine this host runs, the
    /// wall-clock time of its last activity (FEED-25: any agent output,
    /// tool call, terminal output) — the server's stuck clock reads it.
    /// Skipped when `None` or empty.
    #[serde(skip_serializing_if = "skip_activity")]
    pub session_activity: Option<&'a [SessionActivity]>,
    /// #FEED-321: this host drains for an update's restart (new turns wait
    /// for the new process): why a queued root reads unclaimed meanwhile.
    /// Skipped when false (the historic body).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draining_for_update: bool,
}

/// EXP-1374: one `sessionActivity` entry of the heartbeat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionActivity {
    pub session_id: String,
    /// ISO-8601 UTC (`2026-10-26T12:00:00.000Z`).
    pub at: String,
}

fn skip_activity(activity: &Option<&[SessionActivity]>) -> bool {
    activity.is_none_or(|activity| activity.is_empty())
}

/// NEW-5: the server's cap on [`HeartbeatInput::live_session_ids`] — a
/// host with more live sessions omits the field rather than truncate it.
pub const LIVE_SESSION_IDS_CAP: usize = 1000;

/// EXP-481: one pending owner→device command riding the heartbeat response.
/// Rows stay pending server-side until `completeCommand` — redelivery on a
/// missed cycle is free idempotency, so executors must tolerate a repeat.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingCommand {
    pub id: String,
    /// `agent_login` | `agent_login_code` | `agent_usage_refresh` |
    /// `agent_profile_remove` | `agent_profile_sign_out` |
    /// `update_now` | `agent_update`; unknown kinds are completed `ok: false`
    /// ("unsupported") by the executor, never dropped silently.
    #[serde(default)]
    pub kind: String,
    /// `agent_login`: `{agent, switch?, profileId?}` (all STRINGS —
    /// the payload column is a `Record<string,string>`); `agent_login_code`: `{agent, code}`
    /// (EXP-765). `agent_usage_refresh`: `{agent, profileId}` — force
    /// the usage collector past its shared TTL (never past the rate-limit
    /// floor; the reply names the next allowed time when hot).
    /// `agent_profile_remove` (EXP-862) and `agent_profile_sign_out`
    /// (EXP-1137) carry the same `{agent, profileId}`: delete the machine's
    /// copy of that login, or sign it out and keep it (never the account).
    /// `update_now` (FEED-36): `{}` — end every live session and apply the
    /// queued daemon self-update. `agent_update`: `{agent}` — run that agent
    /// CLI's own self-updater here (`coding::update_agent`) and re-probe the
    /// doctor so the heartbeat's `agent_accounts.<agent>.version` moves;
    /// the completion names the version move.
    #[serde(default)]
    pub payload: serde_json::Value,
}

/// `devices.heartbeat` output: `ok: false` = the row is gone (removed from
/// the UI) — re-register; `update_requested` = the web "Update" button was
/// clicked — check for a new release, update + restart when one exists, and
/// re-register either way to consume the request. EXP-481: the beat is also
/// the device's WORK PULL — pending commands ride every response, and the
/// authoritative launch defaults ride it when the device's stamp is stale.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatResult {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub update_requested: bool,
    #[serde(default)]
    pub commands: Vec<PendingCommand>,
    #[serde(default)]
    pub launch_defaults: Option<serde_json::Value>,
    #[serde(default)]
    pub launch_defaults_updated_at: Option<String>,
    /// NEW-67: the member's voice settings, on every beat.
    #[serde(default)]
    pub voice: Option<etalk::voice::VoiceSettings>,
    /// #AOS-4: the person's model per job, on every beat: `Some(None)` = no
    /// row yet, `None` = an older server.
    #[serde(default, deserialize_with = "stated")]
    pub model_jobs: Option<Option<crate::model_jobs::StoredModelJobs>>,
    /// EXP-1417: `ok: false` because the owner REMOVED the machine: do not
    /// re-register until the next launch (the server refuses it anyway).
    #[serde(default)]
    pub removed: bool,
}

/// Tells a stated null from a missing key.
fn stated<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// `devices.heartbeat` — bump `last_seen_at`, report the live-session count
/// (EXP-411) and pull pending work (EXP-481).
pub fn heartbeat(
    trpc: &TrpcClient,
    input: &HeartbeatInput,
) -> Result<HeartbeatResult, ApiError> {
    trpc.mutation("devices.heartbeat", input)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenameInput<'a> {
    device_id: &'a str,
    label: &'a str,
}

/// `devices.rename` — the EXPLICIT label write. `register` deliberately
/// never overwrites an existing row's label (a re-register must not stomp a
/// user's rename with the hostname default), so the daemon's `--label` flag
/// lands through here.
pub fn rename(trpc: &TrpcClient, device_id: &str, label: &str) -> Result<(), ApiError> {
    let _: OkResult = trpc.mutation("devices.rename", &RenameInput { device_id, label })?;
    Ok(())
}

/// `devices.setIcon` (EXP-924) — the owner-picked glyph for one of the
/// caller's OWN machines (a name from `contract::DEVICE_ICON_VALUES`; `None`
/// clears it back to the kind default). Like [`rename`], the result lands
/// through the `devices` shape rather than this response.
pub fn set_icon(
    trpc: &TrpcClient,
    device_id: &str,
    icon: Option<&str>,
) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        icon: Option<&'a str>,
    }
    let _: OkResult = trpc.mutation("devices.setIcon", &Input { device_id, icon })?;
    Ok(())
}

/// One rendered machine row. Since EXP-485 nothing decodes this off the
/// wire — the UI maps SYNCED `devices` rows into it — but every field past
/// `deviceId` stays defaulted so a narrower source reads as "unknown"
/// rather than blanking the row.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEntry {
    pub device_id: String,
    #[serde(default)]
    pub device_label: String,
    /// `"desktop"` or `"server"` — an unknown value renders as a desktop.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub agents: Vec<String>,
    /// EXP-409: installed-but-signed-out agents — shown with a "sign in"
    /// hint, never offered in pickers.
    #[serde(default)]
    pub unauthed_agents: Vec<String>,
    #[serde(default)]
    pub caps: Vec<String>,
    /// Connected to the steer relay right now.
    #[serde(default)]
    pub online: bool,
    /// ISO timestamp of the last register/heartbeat; `None` for a relay-only
    /// device that predates the registry.
    #[serde(default)]
    pub last_seen_at: Option<String>,
    /// `false` = relay presence only, so it has no registry row to rename,
    /// remove or update.
    #[serde(default)]
    pub registered: bool,
    #[serde(default)]
    pub version: Option<String>,
    /// An Update click is pending — the device consumes it on its next
    /// register.
    #[serde(default)]
    pub update_requested: bool,
    /// EXP-411: the pending request is parked behind live coding sessions on
    /// the machine — render "Update queued", not an endless spinner.
    #[serde(default)]
    pub update_blocked: bool,
    /// FEED-36: the live-session count the machine last reported — what a
    /// queued update is parked behind ("Update now" names it).
    #[serde(default)]
    pub active_sessions: u32,
    /// EXP-481: the launch defaults — live advertisement when online, the
    /// persisted server copy when offline (`None` = never set).
    #[serde(default)]
    pub launch_defaults: Option<serde_json::Value>,
    /// FEED-33: every team this device is shared with (empty = private).
    #[serde(default)]
    pub shared_team_ids: Vec<String>,
    /// EXP-622: the caller's default machine — always false on a teammate's
    /// shared row (that flag is its owner's preference).
    #[serde(default)]
    pub is_default: bool,
    /// EXP-432: set only on teammates' shared rows — the device owner.
    #[serde(default)]
    pub owner: Option<DeviceOwner>,
    /// EXP-849: the machine's `agentAccounts` map, verbatim — the Devices row
    /// lists its logins' health (EXP-1560: `ui::machines::device_attention`, login
    /// PROFILES only), which is the one thing `agents`/`unauthed_agents` cannot express: a CLI
    /// that still names an account the provider has revoked is in neither
    /// list. Absent from `devices.list` (which never sent it); the desktop
    /// fills it from the SYNCED row it builds these entries from.
    #[serde(default)]
    pub agent_accounts: Option<serde_json::Value>,
}

/// The owning user of a teammate's shared row (EXP-432).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceOwner {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

impl DeviceEntry {
    /// The headless `exponential` daemon (the only kind that self-updates).
    pub fn is_server(&self) -> bool {
        self.kind == "server"
    }
}

/// Informational `CLIENT_LATEST_VERSION_*` values (`None` when unset
/// server-side).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestVersions {
    #[serde(default)]
    pub desktop: Option<String>,
    #[serde(default)]
    pub cli: Option<String>,
}

/// `devices.latestVersions` — query, no input. The device ROWS stream over
/// the `devices` shape (EXP-485); the only thing left that sync cannot carry
/// is this instance-level config pair, so it is its own tiny query.
pub fn latest_versions(trpc: &TrpcClient) -> Result<LatestVersions, ApiError> {
    trpc.query("devices.latestVersions")
}

/// #AOS-2 `devices.mine` row: one of the caller's own computers, for arcOS's
/// join screen (which logins and computers Exponential already has).
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MyDevice {
    pub device_id: String,
    pub label: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub public_key: Option<String>,
    /// As stored; a NULL column decodes to empty.
    #[serde(default, deserialize_with = "null_map")]
    pub agent_accounts: serde_json::Map<String, serde_json::Value>,
}

fn null_map<'de, D>(deserializer: D) -> Result<serde_json::Map<String, serde_json::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<serde_json::Map<String, serde_json::Value>>::deserialize(deserializer)?.unwrap_or_default())
}

/// `devices.mine` — query, no input: the caller's own device rows, ordered
/// by label.
pub fn mine(trpc: &TrpcClient) -> Result<Vec<MyDevice>, ApiError> {
    trpc.query("devices.mine")
}

/// EXP-1111 `devices.createInstallToken` output: the one-time `expi_…` token
/// the server card's install command carries as `EXP_INSTALL_TOKEN`, and its
/// ISO-8601 expiry (15 minutes).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallToken {
    pub token: String,
    pub expires_at: String,
}

/// `devices.createInstallToken` — mutation, no input. Rate limited
/// server-side; callers treat any failure as "no token" (EXP-1169).
pub fn create_install_token(trpc: &TrpcClient) -> Result<InstallToken, ApiError> {
    trpc.mutation_no_input("devices.createInstallToken")
}

#[derive(Deserialize)]
struct RemoveSignsOut {
    devices: Option<String>,
}

/// `devices.removeSignsOut`: the other listed devices a Remove signs out, in
/// words (`None` = none).
pub fn remove_signs_out(trpc: &TrpcClient, device_id: &str) -> Result<Option<String>, ApiError> {
    let answer: RemoveSignsOut = trpc.query_with_input("devices.removeSignsOut", &DeviceIdInput { device_id })?;
    Ok(answer.devices)
}

/// `devices.remove` — drop the registry row. A still-running daemon
/// re-registers on its next heartbeat, and a live relay connection is
/// untouched.
pub fn remove(trpc: &TrpcClient, device_id: &str) -> Result<(), ApiError> {
    let _: OkResult = trpc.mutation("devices.remove", &DeviceIdInput { device_id })?;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestUpdateInput<'a> {
    device_id: &'a str,
    end_sessions: bool,
}

/// `devices.requestUpdate` — flag the device; its next heartbeat picks the
/// request up, self-updates when a newer release exists, and its following
/// register consumes the flag either way. FEED-36: `end_sessions` also
/// queues an `update_now` command (cap `update-now`): the daemon ends every
/// live session instead of waiting for them to end or idle out.
pub fn request_update(trpc: &TrpcClient, device_id: &str, end_sessions: bool) -> Result<(), ApiError> {
    let _: OkResult = trpc.mutation(
        "devices.requestUpdate",
        &RequestUpdateInput { device_id, end_sessions },
    )?;
    Ok(())
}

/// #EXP-2248 `devices.modelCommand` (device-models.json `commands`): queue
/// `action` (`download` | `retry` | `remove` | `activate`) on `model_id` for
/// one of the caller's OWN machines (`device_id` = its steer id). The
/// device runs it on its next beat, re-reports and completes the row.
/// Returns the queued command's id.
///
/// #EXP-2302: `from_device_id` = a peer row's source (the owner's other
/// device the model is pulled from; `download` only).
pub fn model_command(
    trpc: &TrpcClient,
    device_id: &str,
    action: &str,
    model_id: &str,
    from_device_id: Option<&str>,
) -> Result<String, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        action: &'a str,
        model_id: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        from_device_id: Option<&'a str>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Queued {
        #[serde(default)]
        command_id: Option<String>,
    }
    let queued: Queued = trpc.mutation("devices.modelCommand", &Input { device_id, action, model_id, from_device_id })?;
    Ok(queued.command_id.unwrap_or_default())
}

/// #EXP-2302 `devices.privateModels`: the `ui` items of the caller's OWN
/// devices (the server keeps them out of the synced `devices.models`):
/// (deviceId, items).
pub fn private_models(trpc: &TrpcClient) -> Result<Vec<(String, Vec<serde_json::Value>)>, ApiError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Device {
        device_id: String,
        #[serde(default)]
        items: Vec<serde_json::Value>,
    }
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        devices: Vec<Device>,
    }
    let answer: Answer = trpc.query("devices.privateModels")?;
    Ok(answer.devices.into_iter().map(|d| (d.device_id, d.items)).collect())
}

/// `devices.setShared` (EXP-432, FEED-33): toggle ONE team in or out of a
/// SERVER device's share set. `shared: true` adds `team_id`, `false` removes
/// it; the other teams in the set are untouched, so a device can be shared
/// with several teams at once.
pub fn set_shared(
    trpc: &TrpcClient,
    device_id: &str,
    team_id: &str,
    shared: bool,
) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        team_id: &'a str,
        shared: bool,
    }
    let _: OkResult = trpc.mutation(
        "devices.setShared",
        &Input {
            device_id,
            team_id,
            shared,
        },
    )?;
    Ok(())
}

/// `devices.dropShare` (FEED-149): a team OWNER drops a teammate's share of
/// a machine from `team_id`. `id` is the `devices` ROW id (two legacy rows
/// can carry the same machine id); the owner's other teams are untouched.
pub fn drop_share(trpc: &TrpcClient, id: &str, team_id: &str) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        id: &'a str,
        team_id: &'a str,
    }
    let _: OkResult = trpc.mutation("devices.dropShare", &Input { id, team_id })?;
    Ok(())
}

/// #EXP-2161 `devices.setAssistantTeam` (member-space.json THE OPT-IN):
/// let `team_id`'s members run their Assistant on this SERVER device
/// (`allowed`, the owner only, the team already shared and the doctor's
/// `member_space` item `ok`; else PRECONDITION_FAILED with its detail) or
/// stop it (their spaces end).
pub fn set_assistant_team(trpc: &TrpcClient, device_id: &str, team_id: &str, allowed: bool) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        team_id: &'a str,
        allowed: bool,
    }
    let _: OkResult = trpc.mutation("devices.setAssistantTeam", &Input { device_id, team_id, allowed })?;
    Ok(())
}

/// #EXP-2231 `devices.setSandbox` (device-sandbox.json `toggleCases`): the
/// device's owner turns the sandbox on or off, an owner of a team it is
/// shared with only on (`id` = that teammate's ROW id; `None` = the
/// caller's own row).
pub fn set_sandbox(trpc: &TrpcClient, device_id: &str, sandbox: bool, id: Option<&str>) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        sandbox: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<&'a str>,
    }
    let _: OkResult = trpc.mutation("devices.setSandbox", &Input { device_id, sandbox, id })?;
    Ok(())
}

/// #EXP-2231 `devices.setSandboxHosts` (`hostCases`): the owner's allowed
/// LAN `host:port` list (each through `validHost`, the server normalises).
pub fn set_sandbox_hosts(trpc: &TrpcClient, device_id: &str, hosts: &[String]) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        hosts: &'a [String],
    }
    let _: OkResult = trpc.mutation("devices.setSandboxHosts", &Input { device_id, hosts })?;
    Ok(())
}

/// #EXP-2161 `devices.dropAssistantTeam`: an OWNER of `team_id` switches its
/// members' Assistants off on a device they do not own (`id` = the ROW id).
pub fn drop_assistant_team(trpc: &TrpcClient, id: &str, team_id: &str) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        id: &'a str,
        team_id: &'a str,
    }
    let _: OkResult = trpc.mutation("devices.dropAssistantTeam", &Input { id, team_id })?;
    Ok(())
}

/// `devices.setDefault` (EXP-622) — mark one of the caller's OWN machines as
/// their default, the row every device picker prefills. The server clears the
/// flag on their other machines in the same transaction, so the result lands
/// through the `devices` shape rather than this response.
pub fn set_default(trpc: &TrpcClient, device_id: &str, is_default: bool) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        is_default: bool,
    }
    let _: OkResult = trpc.mutation(
        "devices.setDefault",
        &Input {
            device_id,
            is_default,
        },
    )?;
    Ok(())
}

/// `devices.merge` (#EXP-2919): moves what the desktop app's device `from`
/// held onto its computer's service `into`. Both installs' keys sign
/// [`merge_message`], so only a process on that computer can ask.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeDevices {
    pub from: String,
    pub into: String,
    pub signed_at: String,
    pub machine: MachineProof,
    pub install: InstallProof,
    /// Only name what would move.
    pub dry_run: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineProof {
    pub public_key: String,
    pub signature: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProof {
    pub endpoint_id: String,
    pub signature: String,
}

/// The bytes both keys sign, byte for byte the server's `deviceMergeMessage`.
pub fn merge_message(user_id: &str, from: &str, into: &str, public_key: &str, endpoint_id: &str, signed_at: &str) -> String {
    format!("exponential-device-merge:v1\n{user_id}\n{from}\n{into}\n{public_key}\n{endpoint_id}\n{signed_at}")
}

/// `devices.merge`'s answer; `moved` / `left_out` = the ids, as sent.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum MergeAnswer {
    /// `from` is no device of the account (any more).
    Nothing,
    /// Ask again: `from` still reports, or the service is not ready.
    Waiting { reason: String },
    #[serde(rename_all = "camelCase")]
    Planned { moved: serde_json::Value, left_out: serde_json::Value },
    #[serde(rename_all = "camelCase")]
    Merged { moved: serde_json::Value, left_out: serde_json::Value },
}

pub fn merge(trpc: &TrpcClient, input: &MergeDevices) -> Result<MergeAnswer, ApiError> {
    trpc.mutation("devices.merge", input)
}

/// `devices.setLaunchDefaults` output (EXP-481). `conflict: true` = the CAS
/// stamp was stale — the caller ADOPTS the returned server copy (server
/// wins offline-concurrent races, deterministically).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetLaunchDefaultsResult {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub conflict: bool,
    #[serde(default)]
    pub launch_defaults: Option<serde_json::Value>,
    #[serde(default)]
    pub launch_defaults_updated_at: Option<String>,
}

/// The CAS arm of `devices.setLaunchDefaults` (EXP-481).
#[derive(Clone, Copy, Debug)]
pub enum ExpectedStamp<'a> {
    /// UI edit — unconditional last-write-wins (the field is omitted).
    Unconditional,
    /// Device push — expect exactly this server stamp (`None` = expect the
    /// column NULL); a mismatch answers `conflict` + the current copy.
    Expect(Option<&'a str>),
}

/// The REQUEST form of a launch-defaults object. EXP-1158: `defaultAgent` is
/// the device's LAST USED agent and only the DEVICE writes it — a device
/// push ([`ExpectedStamp::Expect`]) sends it, a UI edit
/// ([`ExpectedStamp::Unconditional`]) omits it and the server carries the
/// stored value forward.
fn launch_defaults_request(
    launch_defaults: &serde_json::Value,
    expected: ExpectedStamp,
) -> serde_json::Value {
    let mut request = launch_defaults.clone();
    if let (ExpectedStamp::Unconditional, Some(object)) = (expected, request.as_object_mut()) {
        object.remove("defaultAgent");
    }
    request
}

/// `devices.setLaunchDefaults` — write the server-authoritative launch
/// defaults. `launch_defaults` is the `coding::remote_admin::defaults_wire`
/// JSON (raw value — `api` does not depend on `coding`).
pub fn set_launch_defaults(
    trpc: &TrpcClient,
    device_id: &str,
    launch_defaults: &serde_json::Value,
    expected: ExpectedStamp,
) -> Result<SetLaunchDefaultsResult, ApiError> {
    let mut input = serde_json::json!({
        "deviceId": device_id,
        "launchDefaults": launch_defaults_request(launch_defaults, expected),
    });
    if let ExpectedStamp::Expect(stamp) = expected {
        input["expectedUpdatedAt"] = match stamp {
            Some(stamp) => serde_json::Value::String(stamp.to_string()),
            None => serde_json::Value::Null,
        };
    }
    trpc.mutation("devices.setLaunchDefaults", &input)
}

/// One row of `devices.reportWorktrees` (EXP-481) — the device's worktree
/// inventory, full current set per report (the server diff-upserts).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeReportEntry<'a> {
    pub repo_full_name: &'a str,
    pub branch: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_identifier: Option<&'a str>,
    /// `.exp-agents` marker ids; omitted = pre-marker worktree (any agent
    /// may resume).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<&'a [String]>,
    /// `clean` | `untracked` | `tracked` (the server degrades anything newer
    /// to `unknown`).
    pub dirty: &'a str,
    pub busy: bool,
}

/// #EXP-2582 one lane grant the machine's job queue made to a waiting
/// session (`lane` = ios | android | heavy | light).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneGrant {
    pub session_id: String,
    pub lane: String,
}

/// #EXP-2582 `devices.laneGrants` — the server fires each granted session's
/// `lane:<class>` watch (eagent lanes.json WAKE ON GRANT); answers the woken
/// session ids.
pub fn lane_grants(trpc: &TrpcClient, grants: &[LaneGrant]) -> Result<Vec<String>, ApiError> {
    #[derive(Serialize)]
    struct Input<'a> {
        grants: &'a [LaneGrant],
    }
    #[derive(Deserialize)]
    struct Output {
        #[serde(default)]
        woken: Vec<String>,
    }
    let out: Output = trpc.mutation("devices.laneGrants", &Input { grants })?;
    Ok(out.woken)
}

/// `devices.reportWorktrees` — replace this device's persisted inventory.
pub fn report_worktrees(
    trpc: &TrpcClient,
    device_id: &str,
    worktrees: &[WorktreeReportEntry],
) -> Result<(), ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        worktrees: &'a [WorktreeReportEntry<'a>],
    }
    let _: OkResult = trpc.mutation(
        "devices.reportWorktrees",
        &Input {
            device_id,
            worktrees,
        },
    )?;
    Ok(())
}

/// #FEED-295 `devices.reportTransfer`: a machine's progress or outcome of a
/// device-to-device transfer (`file_send` / `file_receive`). Only the
/// receiver's `done` makes the transfer done.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReport {
    pub transfer_id: String,
    /// `send` | `receive`.
    pub role: String,
    /// `running` | `done` | `failed`.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The transfer's status after a report: `ok: false` = it had already ended
/// (`done`, `failed`, `cancelled`), so the machine stops.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct TransferAnswer {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub status: String,
}

/// `devices.reportTransfer` (#FEED-295).
pub fn report_transfer(trpc: &TrpcClient, report: &TransferReport) -> Result<TransferAnswer, ApiError> {
    trpc.mutation("devices.reportTransfer", report)
}

/// `devices.completeCommand` — report a pulled command's outcome. `ok:
/// false` in the RESULT means the row was already terminal (a redelivered
/// duplicate raced the first completion, or the requester cancelled it):
/// EXP-1626 returns it as `Ok(false)` so a caller can say so (`Ok(true)` =
/// the row took this outcome).
pub fn complete_command(
    trpc: &TrpcClient,
    command_id: &str,
    ok: bool,
    message: Option<&str>,
) -> Result<bool, ApiError> {
    #[derive(Deserialize)]
    struct Updated {
        #[serde(default)]
        ok: bool,
    }
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        command_id: &'a str,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<&'a str>,
    }
    let updated: Updated = trpc.mutation(
        "devices.completeCommand",
        &Input {
            command_id,
            ok,
            message,
        },
    )?;
    Ok(updated.ok)
}

/// `devices.createCommand` output.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct CreatedCommand {
    #[serde(default)]
    pub id: String,
}

/// `devices.createCommand` for an `agent_login` (EXP-484) — ask one of the
/// CALLER's own machines to run `agent`'s sign-in flow. The device signs in
/// inside a fresh staging dir and commits the login into the profile of its
/// EMAIL, so there is nothing to sign out of first (no `switch`).
///
/// `profile_id` = the INTENDED profile (a row's "Sign in"), read by the
/// device's duplicate check only; absent = "Add account". A blank id or the
/// retired `system` is never named; it rides only when set, so a plain
/// sign-in is `{deviceId, kind, agent}`. There is no import (EXP-1532: every
/// profile signs in on its own).
pub fn create_agent_login_command(
    trpc: &TrpcClient,
    device_id: &str,
    agent: &str,
    profile_id: Option<&str>,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        profile_id: Option<&'a str>,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_login",
            agent,
            profile_id: profile_id
                .map(str::trim)
                .filter(|id| !id.is_empty() && *id != "system"),
        },
    )
}

/// EXP-1533/1626 — `devices.createCommand` for "Persist login" (or its
/// renewal) on claude login `profile_id` of one of the caller's own
/// machines: the same `agent_login` (link + code hand-off), flagged
/// `longLived`, so the machine runs `claude setup-token` and attaches the
/// one-year token it prints to THAT profile. Always names the profile:
/// every sign-in is the browser login, persisting is an option on an
/// existing one.
pub fn create_long_lived_login_command(
    trpc: &TrpcClient,
    device_id: &str,
    profile_id: &str,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
        profile_id: &'a str,
        long_lived: bool,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_login",
            agent: "claude",
            profile_id: profile_id.trim(),
            long_lived: true,
        },
    )
}

/// EXP-1626 — `devices.createCommand` for an `agent_login_cancel`: the
/// requester closed its sign-in dialog before the login landed, so the
/// machine stops the run of `login_command_id` (unless a code already went
/// in). The server fails that row at once while it is still pending.
pub fn create_login_cancel_command(
    trpc: &TrpcClient,
    device_id: &str,
    agent: &str,
    login_command_id: &str,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
        login_command_id: &'a str,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_login_cancel",
            agent,
            login_command_id,
        },
    )
}

/// `devices.createCommand` for an `agent_login_code` (EXP-765) — hand the
/// authorization code claude's browser page showed back to the machine whose
/// `agent_login` is still waiting for it at "Paste code here if prompted".
/// The device types it into that login PTY and completes the command at
/// once; the signed-in flip follows on the synced row after the re-probe.
pub fn create_agent_login_code_command(
    trpc: &TrpcClient,
    device_id: &str,
    agent: &str,
    code: &str,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
        code: &'a str,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_login_code",
            agent,
            code,
        },
    )
}

/// `devices.createCommand` for an `agent_usage_refresh` (EXP-792) — ask one
/// of the CALLER's own machines to re-read `agent`'s usage windows NOW
/// instead of on the poll cadence (`profile_id` = the agent profile, `system`
/// for the ambient one). The device forces the collector past its shared
/// TTL but never past the 429 floor; a hot refusal completes `ok: false` with
/// the next allowed time. Gated server-side on the `agent-usage-refresh` cap.
pub fn create_agent_usage_refresh_command(
    trpc: &TrpcClient,
    device_id: &str,
    agent: &str,
    profile_id: &str,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
        profile_id: &'a str,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_usage_refresh",
            agent,
            profile_id,
        },
    )
}

/// `devices.createCommand` for an `agent_update` — ask one of the CALLER's
/// own machines to run `agent`'s self-updater (`claude update` /
/// `codex update`) and report the version move. A repeat while one is queued
/// reuses the pending row.
pub fn create_agent_update_command(
    trpc: &TrpcClient,
    device_id: &str,
    agent: &str,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_update",
            agent,
        },
    )
}

/// `devices.createCommand` for an `agent_profile_remove` (EXP-862) — ask one
/// of the CALLER's own machines to delete its copy of `profile_id`'s login for
/// `agent`.
///
/// What goes is the machine's login: the profile's config dir (credentials
/// included) and its index row. The ACCOUNT is untouched — no `codex logout`,
/// which would revoke it server-wide, and nothing leaves the machine. It rides
/// the `agent-login` and `account-remove` caps (the server gates on both: a
/// build that cannot run it would leave the row pending forever), and the
/// device refuses the ambient login and any profile a live run is using.
pub fn create_agent_profile_remove_command(
    trpc: &TrpcClient,
    device_id: &str,
    agent: &str,
    profile_id: &str,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
        profile_id: &'a str,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_profile_remove",
            agent,
            profile_id,
        },
    )
}

/// `devices.createCommand` for an `agent_profile_sign_out` (EXP-1137) — ask
/// one of the CALLER's own machines to sign `profile_id`'s login for `agent`
/// out and keep its row.
///
/// The machine runs claude's own `auth logout` inside that profile's config
/// dir, or deletes codex's credential file (never `codex logout`, which would
/// revoke the account server-wide); the profile stays for a later sign-in.
/// It rides the `agent-login` and `account-sign-out` caps (the server gates
/// on both), and the device refuses a login a live run is on. The same cap
/// lets `agent_profile_remove` take the ambient login (`system`): signed out
/// there and hidden until it signs in again.
pub fn create_agent_profile_sign_out_command(
    trpc: &TrpcClient,
    device_id: &str,
    agent: &str,
    profile_id: &str,
) -> Result<CreatedCommand, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        device_id: &'a str,
        kind: &'a str,
        agent: &'a str,
        profile_id: &'a str,
    }
    trpc.mutation(
        "devices.createCommand",
        &Input {
            device_id,
            kind: "agent_profile_sign_out",
            agent,
            profile_id,
        },
    )
}

/// One `device_commands` row (`devices.getCommand` / `devices.listCommands`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandRow {
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    /// `pending` → `done` | `failed`.
    #[serde(default)]
    pub status: String,
    /// Device-reported message (prune summary, refusal reason).
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
}

impl CommandRow {
    pub fn is_terminal(&self) -> bool {
        self.status == "done" || self.status == "failed"
    }
}

/// `devices.getCommand` — the issuing UI's poll target while a command is in
/// flight.
pub fn get_command(trpc: &TrpcClient, command_id: &str) -> Result<CommandRow, ApiError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Input<'a> {
        command_id: &'a str,
    }
    trpc.query_with_input("devices.getCommand", &Input { command_id })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #AOS-4: no row yet and a server that doesn't know the key are two.
    #[test]
    fn a_beat_tells_no_model_row_from_an_older_server() {
        let read = |json: &str| serde_json::from_str::<HeartbeatResult>(json).unwrap().model_jobs;
        assert_eq!(read(r#"{"ok":true}"#), None);
        assert_eq!(read(r#"{"ok":true,"modelJobs":null}"#), Some(None));
        let row = read(r#"{"ok":true,"modelJobs":{"jobs":{"fallback":{"kind":"off"}},"updatedAt":"s"}}"#);
        assert_eq!(row.unwrap().unwrap().jobs.fallback, Some(domain::model_jobs::ModelPick::Off));
    }
    use crate::trpc::tests::one_shot_server;
    use crate::StaticToken;
    use std::sync::Arc;
    use std::time::Duration;

    fn client(base: &str) -> TrpcClient {
        TrpcClient::new(base, Arc::new(StaticToken("tok".to_string())))
    }

    /// The same bytes as the server's (`lib/device-merge.test.ts`).
    #[test]
    fn merge_message_is_the_servers() {
        let (key, endpoint) = ("aa".repeat(32), "bb".repeat(32));
        assert_eq!(
            merge_message("user-1", "app-1", "service-1", &key, &endpoint, "2026-12-22T04:00:00.000Z"),
            format!("exponential-device-merge:v1\nuser-1\napp-1\nservice-1\n{key}\n{endpoint}\n2026-12-22T04:00:00.000Z")
        );
    }

    #[test]
    fn merge_answers_decode() {
        let of = |json: &str| serde_json::from_str::<MergeAnswer>(json).unwrap();
        assert_eq!(of(r#"{"status":"nothing"}"#), MergeAnswer::Nothing);
        assert_eq!(of(r#"{"status":"waiting","reason":"busy"}"#), MergeAnswer::Waiting { reason: "busy".into() });
        let empty = serde_json::json!({});
        assert_eq!(
            of(r#"{"status":"merged","moved":{},"leftOut":{}}"#),
            MergeAnswer::Merged { moved: empty.clone(), left_out: empty }
        );
    }

    #[test]
    fn mine_queries_the_wire_path_and_decodes_null_key_and_accounts() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":[{"deviceId":"dev-a","label":"a-mac","kind":"desktop","publicKey":"abcd","agentAccounts":{"claude":{"profiles":[]}}},{"deviceId":"dev-b","label":"b-box","kind":"server","publicKey":null,"agentAccounts":null},{"deviceId":"dev-c","label":"c"}]}}"#,
        );
        let rows = mine(&client(&base)).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/devices.mine HTTP/1.1"), "{request}");
        let mut accounts = serde_json::Map::new();
        accounts.insert("claude".into(), serde_json::json!({ "profiles": [] }));
        assert_eq!(
            rows,
            vec![
                MyDevice {
                    device_id: "dev-a".into(),
                    label: "a-mac".into(),
                    kind: "desktop".into(),
                    public_key: Some("abcd".into()),
                    agent_accounts: accounts,
                },
                MyDevice {
                    device_id: "dev-b".into(),
                    label: "b-box".into(),
                    kind: "server".into(),
                    public_key: None,
                    agent_accounts: serde_json::Map::new(),
                },
                MyDevice {
                    device_id: "dev-c".into(),
                    label: "c".into(),
                    kind: String::new(),
                    public_key: None,
                    agent_accounts: serde_json::Map::new(),
                },
            ]
        );
    }

    #[test]
    fn latest_versions_queries_the_wire_path_and_tolerates_absent_values() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"desktop":"0.9.0","cli":"0.5.0"}}}"#,
        );
        let latest = latest_versions(&client(&base)).unwrap();
        assert_eq!(latest.desktop.as_deref(), Some("0.9.0"));
        assert_eq!(latest.cli.as_deref(), Some("0.5.0"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/devices.latestVersions HTTP/1.1"));

        // Unset server-side: every field reads as "unknown", never as a
        // decode failure.
        let (base, _captured) =
            one_shot_server(200, r#"{"result":{"data":{"desktop":null}}}"#);
        let latest = latest_versions(&client(&base)).unwrap();
        assert_eq!(latest.desktop, None);
        assert_eq!(latest.cli, None);
    }

    #[test]
    fn heartbeat_posts_device_id_sessions_and_defaults_stamp() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"ok":true,"updateRequested":false}}}"#,
        );
        let result = heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                active_sessions: 2,
                ..HeartbeatInput::default()
            },
        )
        .unwrap();
        assert!(result.ok);
        assert!(!result.update_requested);
        assert!(result.commands.is_empty(), "no commands field = none queued");
        assert!(result.launch_defaults.is_none());
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.heartbeat HTTP/1.1"));
        // `defaultsSyncedAt` is ALWAYS present (null = never converged) —
        // the server includes defaults only on a stamp mismatch.
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","activeSessions":2,"defaultsSyncedAt":null}"#
        ));
    }

    #[test]
    fn heartbeat_decodes_commands_and_defaults() {
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"ok":true,"updateRequested":false,"commands":[{"id":"cmd-1","kind":"agent_usage_refresh","payload":{"agent":"claude","profileId":"system"}},{"id":"cmd-2","kind":"update_now","payload":{}}],"launchDefaults":{"defaultAgent":"codex"},"launchDefaultsUpdatedAt":"2026-08-11T10:00:00.000Z"}}}"#,
        );
        let result = heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                active_sessions: 0,
                defaults_synced_at: Some("2026-08-01T00:00:00.000Z"),
                ..HeartbeatInput::default()
            },
        )
        .unwrap();
        assert_eq!(result.commands.len(), 2);
        assert_eq!(result.commands[0].kind, "agent_usage_refresh");
        assert_eq!(result.commands[0].payload["profileId"], "system");
        assert_eq!(result.commands[1].kind, "update_now");
        assert_eq!(
            result.launch_defaults.as_ref().unwrap()["defaultAgent"],
            "codex"
        );
        assert_eq!(
            result.launch_defaults_updated_at.as_deref(),
            Some("2026-08-11T10:00:00.000Z")
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","activeSessions":0,"defaultsSyncedAt":"2026-08-01T00:00:00.000Z"}"#
        ));
    }

    /// EXP-484: the agent-status columns ride the beat only when the host
    /// has something new to say — and then in this exact order.
    #[test]
    fn heartbeat_posts_agent_status_when_present() {
        let accounts = serde_json::json!({"claude": {"signedIn": true}});
        let usage = serde_json::json!({"claude": {"stale": false}});
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                active_sessions: 1,
                defaults_synced_at: None,
                agent_accounts: Some(&accounts),
                agent_usage: Some(&usage),
                doctor: None,
                models: None,
                live_session_ids: None,
                session_activity: None,
                draining_for_update: false,
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","activeSessions":1,"defaultsSyncedAt":null,"agentAccounts":{"claude":{"signedIn":true}},"agentUsage":{"claude":{"stale":false}}}"#
        ));

        // One half alone is a valid beat (accounts change on a login,
        // usage on its own cadence).
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                active_sessions: 0,
                agent_usage: Some(&usage),
                ..HeartbeatInput::default()
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!request.contains("agentAccounts"), "{request}");
        assert!(request.contains(r#""agentUsage""#));
    }

    /// NEW-5: `liveSessionIds` rides only when the host sets it (an empty
    /// list included — it claims "nothing runs here"), last in the body.
    #[test]
    fn heartbeat_posts_live_session_ids_only_when_set() {
        let ids = vec!["s-1".to_string(), "s-2".to_string()];
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                active_sessions: 2,
                live_session_ids: Some(&ids),
                ..HeartbeatInput::default()
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","activeSessions":2,"defaultsSyncedAt":null,"liveSessionIds":["s-1","s-2"]}"#
        ));

        let empty: Vec<String> = Vec::new();
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                live_session_ids: Some(&empty),
                ..HeartbeatInput::default()
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#""liveSessionIds":[]}"#), "{request}");

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(&client(&base), &HeartbeatInput { device_id: "dev-1", ..HeartbeatInput::default() })
            .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!request.contains("liveSessionIds"), "{request}");
    }

    /// EXP-1374: `sessionActivity` rides only when non-empty, last in the
    /// body.
    #[test]
    fn heartbeat_posts_session_activity_only_when_non_empty() {
        let activity = vec![SessionActivity {
            session_id: "s-1".to_string(),
            at: "2026-10-26T12:00:00.000Z".to_string(),
        }];
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                active_sessions: 1,
                session_activity: Some(&activity),
                ..HeartbeatInput::default()
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            request.ends_with(
                r#""sessionActivity":[{"sessionId":"s-1","at":"2026-10-26T12:00:00.000Z"}]}"#
            ),
            "{request}"
        );

        let empty: Vec<SessionActivity> = Vec::new();
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(
            &client(&base),
            &HeartbeatInput {
                device_id: "dev-1",
                session_activity: Some(&empty),
                ..HeartbeatInput::default()
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!request.contains("sessionActivity"), "{request}");
    }

    /// #FEED-321: a draining host says so; otherwise the body is unchanged.
    #[test]
    fn heartbeat_posts_draining_only_while_draining() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(&client(&base), &HeartbeatInput { device_id: "dev-1", draining_for_update: true, ..HeartbeatInput::default() })
            .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#""drainingForUpdate":true}"#), "{request}");
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        heartbeat(&client(&base), &HeartbeatInput { device_id: "dev-1", ..HeartbeatInput::default() }).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!request.contains("drainingForUpdate"), "{request}");
    }

    /// EXP-484: registration carries the accounts (never the usage — the
    /// first beat brings that) and stays byte-identical without them.
    #[test]
    fn register_posts_agent_accounts() {
        let accounts = serde_json::json!({"codex": {"signedIn": false}});
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        register(
            &client(&base),
            &RegisterDevice {
                device_id: "dev-1",
                label: "buildbox",
                kind: "server",
                platform: None,
                agents: &[],
                unauthed_agents: &[],
                acp_agents: None,
                caps: &[],
                launch_defaults: None,
                agent_accounts: Some(&accounts),
                version: None,
                doctor: None,
                models: None,
                launch: false,
                key: None,
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.register HTTP/1.1"));
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","label":"buildbox","kind":"server","agents":[],"caps":[],"agentAccounts":{"codex":{"signedIn":false}}}"#
        ));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        register(
            &client(&base),
            &RegisterDevice {
                device_id: "dev-1",
                label: "buildbox",
                kind: "server",
                platform: None,
                agents: &[],
                unauthed_agents: &[],
                acp_agents: None,
                caps: &[],
                launch_defaults: None,
                agent_accounts: None,
                version: None,
                doctor: None,
                models: None,
                launch: false,
                key: None,
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!request.contains("agentAccounts"), "{request}");
    }

    /// EXP-1417 + FEED-154: a launch register says so and carries the key
    /// proof; the response's `removed` / `keyAccepted` decode.
    #[test]
    fn register_posts_launch_and_the_key_proof() {
        let proof = crate::device_identity::KeyProof {
            public_key: "ab".repeat(32),
            signed_at: "2026-10-28T10:00:00.000Z".to_string(),
            signature: "cd".repeat(64),
        };
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"ok":false,"removed":true,"keyAccepted":false}}}"#,
        );
        let result = register(
            &client(&base),
            &RegisterDevice {
                device_id: "dev-1",
                label: "buildbox",
                kind: "server",
                platform: None,
                agents: &[],
                unauthed_agents: &[],
                acp_agents: None,
                caps: &[],
                launch_defaults: None,
                agent_accounts: None,
                version: None,
                doctor: None,
                models: None,
                launch: true,
                key: Some(&proof),
            },
        )
        .unwrap();
        assert!(result.removed);
        assert!(!result.key_accepted);
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.contains(r#""launch":true"#), "{request}");
        assert!(
            request.contains(&format!(
                r#""key":{{"publicKey":"{}","signedAt":"2026-10-28T10:00:00.000Z","signature":"{}"}}"#,
                "ab".repeat(32),
                "cd".repeat(64)
            )),
            "{request}"
        );
    }

    /// EXP-749: the ACP-ready subset rides the register. An EMPTY list is a
    /// real answer ("nothing here speaks ACP") and must reach the wire — the
    /// column's NULL is reserved for builds that never said anything, and
    /// the pickers read the two differently.
    #[test]
    fn register_posts_the_acp_ready_subset() {
        let agents = vec!["claude".to_string(), "codex".to_string()];
        let acp = vec!["claude".to_string()];
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        register(
            &client(&base),
            &RegisterDevice {
                device_id: "dev-1",
                label: "buildbox",
                kind: "server",
                platform: None,
                agents: &agents,
                unauthed_agents: &[],
                acp_agents: Some(&acp),
                caps: &[],
                launch_defaults: None,
                agent_accounts: None,
                version: None,
                doctor: None,
                models: None,
                launch: false,
                key: None,
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","label":"buildbox","kind":"server","agents":["claude","codex"],"acpAgents":["claude"],"caps":[]}"#
        ), "{request}");

        // Empty is sent; absent is omitted entirely.
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        register(
            &client(&base),
            &RegisterDevice {
                device_id: "dev-1",
                label: "buildbox",
                kind: "server",
                platform: None,
                agents: &agents,
                unauthed_agents: &[],
                acp_agents: Some(&[]),
                caps: &[],
                launch_defaults: None,
                agent_accounts: None,
                version: None,
                doctor: None,
                models: None,
                launch: false,
                key: None,
            },
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.contains(r#""acpAgents":[]"#), "{request}");
    }

    /// EXP-484: the queued login command names its agent and whether it is a
    /// switch — `switch` is a JSON BOOLEAN on the wire (the server encodes
    /// the payload's string form).
    /// EXP-1137: the sign-out rides the same `{agent, profileId}` wire as
    /// the removal, under its own kind.
    #[test]
    fn agent_profile_sign_out_command_posts_agent_and_profile() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"cmd-9"}}}"#);
        let created =
            create_agent_profile_sign_out_command(&client(&base), "dev-1", "codex", "system")
                .unwrap();
        assert_eq!(created.id, "cmd-9");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.createCommand HTTP/1.1"));
        assert!(
            request.ends_with(
                r#"{"deviceId":"dev-1","kind":"agent_profile_sign_out","agent":"codex","profileId":"system"}"#
            ),
            "{request}"
        );
    }

    #[test]
    fn agent_login_command_posts_agent_and_intended_profile() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"cmd-7"}}}"#);
        let created = create_agent_login_command(&client(&base), "dev-1", "codex", None).unwrap();
        assert_eq!(created.id, "cmd-7");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.createCommand HTTP/1.1"));
        assert!(request.ends_with(r#"{"deviceId":"dev-1","kind":"agent_login","agent":"codex"}"#));

        // The intended profile rides when named; blank and the retired
        // `system` never do.
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"cmd-8"}}}"#);
        create_agent_login_command(&client(&base), "dev-1", "claude", Some("0a1b2c3d"))
            .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","kind":"agent_login","agent":"claude","profileId":"0a1b2c3d"}"#
        ));
        for unnamed in ["system", "  "] {
            let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"cmd-8c"}}}"#);
            create_agent_login_command(&client(&base), "dev-1", "claude", Some(unnamed))
                .unwrap();
            let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(request.ends_with(r#"{"deviceId":"dev-1","kind":"agent_login","agent":"claude"}"#));
        }
    }

    /// EXP-1533/1626: Persist login is claude's `agent_login` on a
    /// profile, flagged `longLived`.
    #[test]
    fn long_lived_login_command_posts_the_profile_and_the_flag() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"cmd-ll"}}}"#);
        let created = create_long_lived_login_command(&client(&base), "dev-1", " 0a1b2c3d ").unwrap();
        assert_eq!(created.id, "cmd-ll");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        // EXP-1626: the profile it persists, and nothing else (no name).
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","kind":"agent_login","agent":"claude","profileId":"0a1b2c3d","longLived":true}"#
        ));
    }

    /// EXP-1626: a cancel names the agent and the login command to stop;
    /// `completeCommand`'s `{ok:false}` (row no longer pending) reads false.
    #[test]
    fn login_cancel_command_posts_the_login_command_id() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"cmd-x"}}}"#);
        let created = create_login_cancel_command(&client(&base), "dev-1", "claude", "cmd-ll").unwrap();
        assert_eq!(created.id, "cmd-x");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","kind":"agent_login_cancel","agent":"claude","loginCommandId":"cmd-ll"}"#
        ));
        let (base, _captured) = one_shot_server(200, r#"{"result":{"data":{"ok":false}}}"#);
        assert!(!complete_command(&client(&base), "cmd-x", true, Some("x")).unwrap());
    }

    /// EXP-765: the code goes back as its own command kind, beside the agent
    /// whose login is waiting for it.
    #[test]
    fn agent_login_code_command_posts_agent_and_code() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"id":"cmd-9"}}}"#);
        let created =
            create_agent_login_code_command(&client(&base), "dev-1", "claude", "abc#xyz").unwrap();
        assert_eq!(created.id, "cmd-9");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.createCommand HTTP/1.1"));
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","kind":"agent_login_code","agent":"claude","code":"abc#xyz"}"#
        ));
    }

    /// FEED-33: the toggle form. One team per call, `shared` says which way;
    /// there is no clearing-null form any more.
    /// FEED-149: keyed by the devices ROW id plus the team.
    #[test]
    fn drop_share_posts_the_row_and_team() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true,"txid":7}}}"#);
        drop_share(&client(&base), "row-1", "team-9").unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.dropShare HTTP/1.1"));
        assert!(request.ends_with(r#"{"id":"row-1","teamId":"team-9"}"#));
    }

    #[test]
    fn set_shared_posts_the_per_team_toggle() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        set_shared(&client(&base), "dev-1", "team-9", true).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.setShared HTTP/1.1"));
        assert!(request.ends_with(r#"{"deviceId":"dev-1","teamId":"team-9","shared":true}"#));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        set_shared(&client(&base), "dev-1", "team-9", false).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"deviceId":"dev-1","teamId":"team-9","shared":false}"#));
    }

    #[test]
    fn set_launch_defaults_carries_the_cas_arm() {
        let defaults = serde_json::json!({"defaultAgent": "codex"});
        // Unconditional (UI edit): the CAS key is omitted entirely.
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"ok":true,"launchDefaults":{"defaultAgent":"codex"},"launchDefaultsUpdatedAt":"2026-08-11T10:00:00.000Z"}}}"#,
        );
        let result = set_launch_defaults(
            &client(&base),
            "dev-1",
            &defaults,
            ExpectedStamp::Unconditional,
        )
        .unwrap();
        assert!(result.ok && !result.conflict);
        assert_eq!(
            result.launch_defaults_updated_at.as_deref(),
            Some("2026-08-11T10:00:00.000Z")
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.setLaunchDefaults HTTP/1.1"));
        assert!(!request.contains("expectedUpdatedAt"));

        // Device push expecting NULL: explicit null on the wire.
        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"ok":false,"conflict":true,"launchDefaults":{"defaultAgent":"claude"},"launchDefaultsUpdatedAt":"2026-08-12T09:00:00.000Z"}}}"#,
        );
        let result = set_launch_defaults(
            &client(&base),
            "dev-1",
            &defaults,
            ExpectedStamp::Expect(None),
        )
        .unwrap();
        assert!(result.conflict, "stale stamp answers the server copy to adopt");
        assert_eq!(
            result.launch_defaults.as_ref().unwrap()["defaultAgent"],
            "claude"
        );
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.contains(r#""expectedUpdatedAt":null"#));
    }

    #[test]
    fn a_ui_edit_never_sends_the_last_used_agent() {
        // EXP-1158: only the device writes `defaultAgent`.
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        set_launch_defaults(
            &client(&base),
            "dev-1",
            &serde_json::json!({"defaultAgent": "codex", "agents": {}}),
            ExpectedStamp::Unconditional,
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        let body = &request[request.find("\r\n\r\n").unwrap() + 4..];
        let sent: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({ "deviceId": "dev-1", "launchDefaults": {"agents": {}} })
        );

        // The device push carries it, and nothing else is added.
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        set_launch_defaults(
            &client(&base),
            "dev-1",
            &serde_json::json!({"defaultAgent": "codex"}),
            ExpectedStamp::Expect(Some("2026-10-01T00:00:00.000Z")),
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        let body = &request[request.find("\r\n\r\n").unwrap() + 4..];
        let sent: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(sent["launchDefaults"], serde_json::json!({"defaultAgent": "codex"}));
    }

    #[test]
    fn report_worktrees_serializes_the_inventory() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        let agents = vec!["claude".to_string()];
        report_worktrees(
            &client(&base),
            "dev-1",
            &[
                WorktreeReportEntry {
                    repo_full_name: "acme/web",
                    branch: "exp/EXP-7",
                    issue_identifier: Some("EXP-7"),
                    agents: Some(&agents),
                    dirty: "clean",
                    busy: true,
                },
                WorktreeReportEntry {
                    repo_full_name: "acme/web",
                    branch: "exp/batch-a1b2c3d4",
                    issue_identifier: None,
                    agents: None,
                    dirty: "untracked",
                    busy: false,
                },
            ],
        )
        .unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.reportWorktrees HTTP/1.1"));
        assert!(request.ends_with(
            r#"{"deviceId":"dev-1","worktrees":[{"repoFullName":"acme/web","branch":"exp/EXP-7","issueIdentifier":"EXP-7","agents":["claude"],"dirty":"clean","busy":true},{"repoFullName":"acme/web","branch":"exp/batch-a1b2c3d4","dirty":"untracked","busy":false}]}"#
        ));
    }

    #[test]
    fn command_lifecycle_bindings_round_trip() {
        let (base, captured) =
            one_shot_server(200, r#"{"result":{"data":{"id":"cmd-9"}}}"#);
        // EXP-1020: the worktree emitter is gone (no client queues those
        // kinds any more), so the lifecycle rides the agent-update one —
        // `complete_command` / `get_command` below are what the DEVICE side
        // still calls for every kind, worktree commands from an older
        // client included.
        let created = create_agent_update_command(&client(&base), "dev-1", "claude").unwrap();
        assert_eq!(created.id, "cmd-9");
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.createCommand HTTP/1.1"));
        assert!(request
            .ends_with(r#"{"deviceId":"dev-1","kind":"agent_update","agent":"claude"}"#));

        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        assert!(complete_command(&client(&base), "cmd-9", false, Some("Uncommitted changes")).unwrap());
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.completeCommand HTTP/1.1"));
        assert!(request.ends_with(
            r#"{"commandId":"cmd-9","ok":false,"message":"Uncommitted changes"}"#
        ));

        let (base, captured) = one_shot_server(
            200,
            r#"{"result":{"data":{"id":"cmd-9","kind":"agent_update","payload":{"agent":"claude"},"status":"done","result":"Updated claude","completedAt":"2026-08-11T10:00:00.000Z","createdAt":"2026-08-11T09:59:00.000Z"}}}"#,
        );
        let row = get_command(&client(&base), "cmd-9").unwrap();
        assert!(row.is_terminal());
        assert_eq!(row.result.as_deref(), Some("Updated claude"));
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("GET /api/trpc/devices.getCommand"));
    }

    #[test]
    fn remove_posts_device_id() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        remove(&client(&base), "dev-1").unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.remove HTTP/1.1"));
        assert!(request.ends_with(r#"{"deviceId":"dev-1"}"#));
    }

    #[test]
    fn request_update_posts_device_id() {
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        request_update(&client(&base), "dev-1", false).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.starts_with("POST /api/trpc/devices.requestUpdate HTTP/1.1"));
        assert!(request.ends_with(r#"{"deviceId":"dev-1","endSessions":false}"#), "{request}");
        let (base, captured) = one_shot_server(200, r#"{"result":{"data":{"ok":true}}}"#);
        request_update(&client(&base), "dev-1", true).unwrap();
        let request = captured.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(request.ends_with(r#"{"deviceId":"dev-1","endSessions":true}"#), "{request}");
    }
}
