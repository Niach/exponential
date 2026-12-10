//! #EXP-2302 (device-models.json STORAGE, PEERS): the `ui` items the server
//! keeps out of the synced `devices.models` (owner-only `models_private`),
//! read through `devices.privateModels` and put back into the OWNER's own
//! devices' reports, plus the peer list (the owner's other devices) the
//! Models block and the genUI picker take. A teammate's device never gets
//! either. Fetched while a block shows, at most every 15 s.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use domain::device_models::{DeviceModels, ModelItem, Peer};
use domain::rows::DeviceRow;
use gpui::{App, Global};

use crate::queries;
use sync::Store;

const STALE: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(crate) struct PrivateModels {
    /// deviceId → its `ui` items.
    items: HashMap<String, Vec<ModelItem>>,
    fetched: Option<Instant>,
    inflight: bool,
}

impl Global for PrivateModels {}

/// Fetch again when the last answer is older than 15 s.
pub(crate) fn refresh(cx: &mut App) {
    let state = cx.default_global::<PrivateModels>();
    if state.inflight || state.fetched.is_some_and(|at| at.elapsed() < STALE) {
        return;
    }
    let Some(trpc) = queries::trpc_client(cx) else { return };
    cx.global_mut::<PrivateModels>().inflight = true;
    cx.spawn(async move |cx| {
        let answer = cx.background_executor().spawn(async move { api::devices::private_models(&trpc) }).await;
        let _ = cx.update(|cx| {
            let state = cx.global_mut::<PrivateModels>();
            state.inflight = false;
            state.fetched = Some(Instant::now());
            match answer {
                Ok(devices) => {
                    state.items = devices
                        .into_iter()
                        .map(|(device_id, items)| {
                            let items = items.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect();
                            (device_id, items)
                        })
                        .collect();
                }
                Err(err) => log::debug!("private models: {err}"),
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

fn me(cx: &App) -> Option<String> {
    queries::active_account(cx).map(|me| me.user_id.clone())
}

/// Whether the signed-in member owns `row`.
pub(crate) fn mine(row: &DeviceRow, cx: &App) -> bool {
    row.user_id.as_ref().is_some_and(|user| me(cx).as_ref() == Some(user))
}

/// `row`'s report, its private `ui` items put back when `owner`.
pub(crate) fn merged(row: &DeviceRow, owner: bool, cx: &App) -> Option<DeviceModels> {
    let mut models = DeviceModels::parse(row.models.as_ref())?;
    if owner {
        let private = cx
            .try_global::<PrivateModels>()
            .and_then(|state| row.device_id.as_ref().and_then(|id| state.items.get(id)))
            .cloned()
            .unwrap_or_default();
        models.items.retain(|item| item.kind != "ui");
        models.items.extend(private);
    }
    Some(models)
}

/// The signed-in member's OTHER devices (`except` = the device shown), by
/// label, with their private items.
pub(crate) fn peers(except: Option<&str>, cx: &App) -> Vec<Peer> {
    let Some(me) = me(cx) else { return Vec::new() };
    let now = chrono::Utc::now().timestamp_millis();
    let mut out: Vec<Peer> = Store::global(cx)
        .collections()
        .devices
        .read(cx)
        .iter()
        .filter(|row| row.user_id.as_deref() == Some(me.as_str()))
        .filter(|row| row.device_id.is_some() && row.device_id.as_deref() != except)
        .map(|row| Peer {
            device_id: row.device_id.clone().unwrap_or_default(),
            device: row.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| row.device_id.clone().unwrap_or_default()),
            online: crate::device_settings::row_is_online(row.last_seen_at.as_deref(), now),
            models: merged(row, true, cx),
        })
        .collect();
    out.sort_by(|a, b| a.device.to_lowercase().cmp(&b.device.to_lowercase()).then(a.device_id.cmp(&b.device_id)));
    out
}
