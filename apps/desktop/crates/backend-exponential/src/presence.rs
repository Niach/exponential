//! Presence and device commands over tRPC: the runner core's
//! [`DeviceAdvert`] / [`Beat`] as `devices.register` / `devices.heartbeat`,
//! their answers back as [`Registered`] / [`BeatAnswer`] (#EXP-2750). The
//! advert's and the beat's `extra` carry Exponential's own blocks by wire
//! name (`launchDefaults`, `agentAccounts`, `agentUsage`, `doctor`,
//! `models`, `key`); the beat's answer carries `voice`.

use api::trpc::TrpcClient;
use runner_core::backend::{Activity, Beat, BeatAnswer, DeviceAdvert, DeviceCommand, Registered};
use runner_core::work::WorkError;

/// `devices.register`.
pub fn register(trpc: &TrpcClient, advert: &DeviceAdvert) -> Result<Registered, WorkError> {
    let key: Option<api::device_identity::KeyProof> =
        advert.extra.get("key").and_then(|key| serde_json::from_value(key.clone()).ok());
    let result = api::devices::register(
        trpc,
        &api::devices::RegisterDevice {
            device_id: &advert.device_id,
            label: &advert.label,
            kind: &advert.kind,
            platform: advert.platform.as_deref(),
            agents: &advert.agents,
            unauthed_agents: &advert.unauthed_agents,
            acp_agents: advert.acp_agents.as_deref(),
            caps: &advert.caps,
            launch_defaults: advert.extra.get("launchDefaults"),
            agent_accounts: advert.extra.get("agentAccounts"),
            version: advert.version.as_deref(),
            doctor: advert.extra.get("doctor"),
            models: advert.extra.get("models"),
            launch: advert.launch,
            key: key.as_ref(),
        },
    )?;
    Ok(Registered {
        removed: result.removed,
        key_accepted: result.key_accepted,
        launch_defaults: result.launch_defaults,
        launch_defaults_stamp: result.launch_defaults_updated_at,
    })
}

/// `devices.heartbeat`.
pub fn beat(trpc: &TrpcClient, beat: &Beat) -> Result<BeatAnswer, WorkError> {
    let activity: Vec<api::devices::SessionActivity> = beat
        .session_activity
        .iter()
        .map(|Activity { session_id, at }| api::devices::SessionActivity { session_id: session_id.clone(), at: at.clone() })
        .collect();
    let result = api::devices::heartbeat(
        trpc,
        &api::devices::HeartbeatInput {
            device_id: &beat.device_id,
            active_sessions: beat.active_sessions,
            defaults_synced_at: beat.defaults_synced_at.as_deref(),
            agent_accounts: beat.extra.get("agentAccounts"),
            agent_usage: beat.extra.get("agentUsage"),
            doctor: beat.extra.get("doctor"),
            models: beat.extra.get("models"),
            live_session_ids: beat.live_session_ids.as_deref(),
            session_activity: Some(&activity),
            draining_for_update: beat.draining_for_update,
        },
    )?;
    let mut extra = serde_json::Map::new();
    if let Some(voice) = result.voice.and_then(|voice| serde_json::to_value(voice).ok()) {
        extra.insert("voice".to_string(), voice);
    }
    if let Some(Ok(jobs)) = result.model_jobs.map(serde_json::to_value) {
        extra.insert("modelJobs".to_string(), jobs);
    }
    Ok(BeatAnswer {
        ok: result.ok,
        update_requested: result.update_requested,
        commands: result
            .commands
            .into_iter()
            .map(|command| DeviceCommand { id: command.id, kind: command.kind, payload: command.payload })
            .collect(),
        launch_defaults: result.launch_defaults,
        launch_defaults_stamp: result.launch_defaults_updated_at,
        extra,
        removed: result.removed,
    })
}

/// The beat's `voice` block (the member's voice settings), when it came.
pub fn beat_voice(answer: &BeatAnswer) -> Option<etalk::voice::VoiceSettings> {
    answer.extra.get("voice").and_then(|voice| serde_json::from_value(voice.clone()).ok())
}

/// #AOS-4: the beat's `modelJobs` (`Some(None)` = the person has no row).
pub fn beat_model_jobs(answer: &BeatAnswer) -> Option<Option<api::model_jobs::StoredModelJobs>> {
    answer.extra.get("modelJobs").and_then(|jobs| serde_json::from_value(jobs.clone()).ok())
}

/// A device command as the device worker runs it.
pub fn pending_command(command: DeviceCommand) -> api::devices::PendingCommand {
    api::devices::PendingCommand { id: command.id, kind: command.kind, payload: command.payload }
}
