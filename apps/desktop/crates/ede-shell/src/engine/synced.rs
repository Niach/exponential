//! The login's apps (#VAPP-273, spec §16: identity `member`; #EXP-2782:
//! EVERY team of the signed-in account at once, none is current): each
//! team's published packages (the account's `apps` shape), their records
//! the team's (`app_records`, through the Engine's `SyncedRecordStore`: the
//! synced cache, the account's `app_record_outbox` as the queue, tRPC out,
//! the same providers the IDE uses, `sync::app_outbox`), and the viewer the
//! account's user with their role on THAT team (`team_members`). One synced
//! store serves the account's apps (one outbox, so one flusher: outbox.json),
//! keyed by the server's app id; a record counts only under its app's own
//! team. Files, vaults and the viewer are per team. The shell feeds the
//! store's rows on every shape delta and tells each app's pump when the
//! queue moves, so the live sources follow.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use eengine::providers::{EngineIdentity, Identity, Pushed, SyncTransport, SystemClock};
use eengine::outbox::OutboxEntry;
use eengine::{SyncedListener, SyncedRecordStore};
use eengine_runner::paint::Inbound;
use eengine_runner::runner::local_zone;
use eui_gpui::runtime::ZoneFn;
use eui_core::host::RecordRow;
use serde_json::{Map, Value};
use sync::app_outbox::{PublishedVersions, ReplayErrors, StoreLog, TrpcTransport};

use super::EngineApp;

/// A team's published app: the Engine app (its package) and the server's
/// app id, the key of its records.
#[derive(Debug, Clone)]
pub struct TeamApp {
    pub app: EngineApp,
    pub team_id: String,
    pub store_key: String,
    pub published: Option<i64>,
}

/// The team's apps from the account's `apps` rows: published, not deleted,
/// the published format 7 envelope (none: [`EngineApp::outdated`]); by name.
pub fn team_apps(rows: &[Map<String, Value>], team_id: &str) -> Vec<TeamApp> {
    let mut out: Vec<TeamApp> = rows
        .iter()
        // Before the row is read: the other teams' packages are not copied.
        .filter(|row| row.get("team_id").and_then(Value::as_str) == Some(team_id))
        .filter_map(|row| serde_json::from_value::<domain::rows::AppRow>(Value::Object(row.clone())).ok())
        .filter(|a| a.deleted_at.is_none() && a.published_version.unwrap_or(0) > 0)
        .map(|a| {
            let path = std::path::PathBuf::from(format!("team:{team_id}/{}", a.id));
            let mut app = a.express.and_then(|file| EngineApp::of(file, path.clone())).unwrap_or_else(|| EngineApp {
                id: a.id.clone(),
                name: a.name,
                description: a.description.unwrap_or_default(),
                version: String::new(),
                path,
                file: Value::Null,
                store_key: None,
                team: None,
                from_store: false,
            });
            app.store_key = Some(a.id.clone());
            TeamApp { app, team_id: team_id.to_string(), store_key: a.id, published: a.published_version }
        })
        .collect();
    out.sort_by(|a, b| a.app.name.to_lowercase().cmp(&b.app.name.to_lowercase()));
    out
}

/// #EXP-2782: the apps of every team (`(id, name)`, in their order).
pub fn login_apps(rows: &[Map<String, Value>], teams: &[(String, String)]) -> Vec<TeamApp> {
    teams
        .iter()
        .flat_map(|(id, name)| {
            team_apps(rows, id).into_iter().map(move |mut a| {
                a.app.team = Some(name.clone());
                a
            })
        })
        .collect()
}

/// ISO 8601 UTC with milliseconds from the shape's timestamp text (the IDE's `iso_millis`).
fn iso_millis(timestamp: &str) -> String {
    let trimmed = timestamp.trim();
    let t_form = trimmed.replacen(' ', "T", 1);
    [trimmed.to_string(), t_form.clone(), format!("{t_form}:00"), format!("{t_form}Z")]
        .iter()
        .find_map(|c| chrono::DateTime::parse_from_rfc3339(c).ok())
        .map(|t| t.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_else(|| trimmed.to_string())
}

/// The apps' records from the account's `app_records` rows, by the server's
/// app id; `app_teams` = each running app's team: a row of another team
/// never reaches the app.
pub fn record_rows(rows: &[Map<String, Value>], app_teams: &HashMap<String, String>) -> HashMap<String, Vec<RecordRow>> {
    let mut out: HashMap<String, Vec<RecordRow>> = HashMap::new();
    for r in rows.iter().filter_map(|row| serde_json::from_value::<domain::rows::AppRecordRow>(Value::Object(row.clone())).ok()) {
        if r.team_id.is_none() || r.team_id.as_ref() != app_teams.get(&r.app_id) {
            continue;
        }
        out.entry(r.app_id.clone()).or_default().push(RecordRow {
            id: r.id,
            kind: r.kind,
            data: r.data,
            created_by: r.created_by,
            author_id: r.author_id,
            created_at: iso_millis(r.created_at.as_deref().unwrap_or("")),
            updated_at: iso_millis(r.updated_at.as_deref().unwrap_or("")),
        });
    }
    out
}

/// The viewer: the account's user with their role on the team (`team_members`).
pub fn member_identity(rows: &[Map<String, Value>], user_id: &str, team_id: &str) -> EngineIdentity {
    let role = rows
        .iter()
        .find(|r| r.get("user_id").and_then(Value::as_str) == Some(user_id) && r.get("team_id").and_then(Value::as_str) == Some(team_id))
        .and_then(|r| r.get("role").and_then(Value::as_str))
        .map(str::to_string);
    EngineIdentity::Member { user_id: user_id.to_string(), role, access: None }
}

/// Every synced user's name (a former member still names their rows).
pub fn user_names(rows: &[Map<String, Value>]) -> HashMap<String, String> {
    rows.iter().filter_map(|r| Some((r.get("id")?.as_str()?.to_string(), r.get("name")?.as_str()?.to_string()))).collect()
}

/// What one team's apps know of its people and place: the viewer, whose
/// role follows `team_members`, everyone's name (`users`) and the name of
/// the team's zone (`teams`; none = the computer's), as the IDE reads them.
#[derive(Debug, Clone, PartialEq)]
pub struct Membership {
    pub viewer: EngineIdentity,
    pub names: Arc<HashMap<String, String>>,
    pub zone: Option<String>,
}

impl Membership {
    pub fn of(user_id: &str, team_id: &str, rows: &LoginRows) -> Self {
        let team = rows.teams.iter().find(|t| t.get("id").and_then(Value::as_str) == Some(team_id));
        Membership {
            viewer: member_identity(&rows.members, user_id, team_id),
            names: rows.names.clone(),
            zone: team.and_then(|t| t.get("time_zone")?.as_str()).map(str::to_string),
        }
    }
}

/// The login's rows the teams' apps follow: `team_members`, `teams` and `users`' names.
#[derive(Default)]
pub struct LoginRows {
    pub members: Vec<Map<String, Value>>,
    pub teams: Vec<Map<String, Value>>,
    pub names: Arc<HashMap<String, String>>,
}

/// One team's [`Membership`], live: its running apps read it at each use.
pub struct MemberIdentity(Arc<RwLock<Membership>>);

impl MemberIdentity {
    pub fn new(membership: Membership) -> Self {
        MemberIdentity(Arc::new(RwLock::new(membership)))
    }

    /// True = it moved.
    pub fn set(&self, membership: Membership) -> bool {
        let mut now = self.0.write().unwrap_or_else(|p| p.into_inner());
        std::mem::replace(&mut *now, membership.clone()) != membership
    }

    /// The team's zone, else the computer's, as it is at each call.
    pub fn zone(&self) -> ZoneFn {
        let (membership, local) = (self.0.clone(), local_zone());
        Arc::new(move |ms| {
            let team = domain::team_zone::resolve_zone(membership.read().unwrap_or_else(|p| p.into_inner()).zone.as_deref());
            team.map_or_else(|| local(ms), |zone| domain::team_zone::zone_offset(&zone, ms))
        })
    }
}

impl Identity for MemberIdentity {
    fn identity(&self) -> EngineIdentity {
        self.0.read().unwrap_or_else(|p| p.into_inner()).viewer.clone()
    }

    fn names(&self) -> Arc<HashMap<String, String>> {
        self.0.read().unwrap_or_else(|p| p.into_inner()).names.clone()
    }
}

/// The queue moved: every app's pump re-reads its sources.
struct Pumps(Arc<Mutex<Vec<flume::Sender<Inbound>>>>);

impl Pumps {
    /// Every app re-reads its sources; one that went leaves the list.
    fn refresh(pumps: &Mutex<Vec<flume::Sender<Inbound>>>) {
        pumps.lock().unwrap_or_else(|p| p.into_inner()).retain(|tx| tx.send(Inbound::StoreChanged).is_ok());
    }
}

impl SyncedListener for Pumps {
    fn changed(&self) {
        Pumps::refresh(&self.0);
    }

    fn refused(&self, entry: &OutboxEntry, verb: &str, pushed: &Pushed) {
        tracing::warn!(write = %entry.write_id, verb, message = ?pushed.message, "the server refused a queued write");
    }
}

/// The login's synced store and what feeds it.
pub struct LoginStores {
    pub store: Arc<SyncedRecordStore>,
    pub published: PublishedVersions,
    pub online: Arc<AtomicBool>,
    /// The running apps' pumps (filled as they boot).
    pub pumps: Arc<Mutex<Vec<flume::Sender<Inbound>>>>,
    /// Each running app's team, by the server's app id.
    app_teams: RwLock<HashMap<String, String>>,
}

impl LoginStores {
    /// Opens the account's store over the holder's synced rows, the shell's own outbox and tRPC.
    pub fn open(workspaces: &crate::accounts::Workspaces, account: &api::accounts::Account) -> Result<Self, String> {
        let published: PublishedVersions = Arc::default();
        let transport = Arc::new(TrpcTransport::new(workspaces.trpc(account), published.clone(), ReplayErrors::default()));
        // #EDE-238: the queue is the shell's own; the synced rows are the holder's store.
        Self::with(workspaces.outbox(&account.id).ok_or("no outbox for the account")?, published, transport)
    }

    pub fn with(outbox: Arc<sync::store::ShapeStore>, published: PublishedVersions, transport: Arc<dyn SyncTransport>) -> Result<Self, String> {
        let pumps: Arc<Mutex<Vec<flume::Sender<Inbound>>>> = Arc::default();
        let store = SyncedRecordStore::new(Arc::new(StoreLog::new(outbox)), transport, Arc::new(SystemClock), Some(Arc::new(Pumps(pumps.clone())))).map_err(|e| e.message)?;
        Ok(LoginStores { store: Arc::new(store), published, online: Arc::new(AtomicBool::new(true)), pumps, app_teams: RwLock::default() })
    }

    /// The login's apps: their teams and their published versions.
    pub fn set_apps(&self, apps: &[TeamApp]) {
        *self.app_teams.write().unwrap_or_else(|p| p.into_inner()) = apps.iter().map(|a| (a.store_key.clone(), a.team_id.clone())).collect();
        *self.published.write().unwrap_or_else(|p| p.into_inner()) = apps.iter().map(|a| (a.store_key.clone(), a.published)).collect();
    }

    pub fn app_teams(&self) -> HashMap<String, String> {
        self.app_teams.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// The account's `app_records` rows into the store.
    pub fn feed(&self, shape_store: &sync::store::ShapeStore) {
        if let Some(spec) = sync::shapes::shape_by_name("app_records") {
            let rows = shape_store.read_all(spec).unwrap_or_default();
            self.store.set_all_rows(record_rows(&rows, &self.app_teams()));
        }
    }

    /// Replay what queued (off the main thread; a second call only asks for another pass).
    pub fn flush(&self) {
        let store = self.store.clone();
        std::thread::spawn(move || store.flush());
    }
}

/// One team's share of the login: its stores and its viewer.
struct Team {
    stores: super::Stores,
    identity: Arc<MemberIdentity>,
}

/// #EXP-2782: the login on the Engine: the one synced store and each
/// team's own stores, opened as a team first has an app.
pub struct Login {
    pub synced: Arc<LoginStores>,
    user_id: String,
    data_dir: std::path::PathBuf,
    teams: BTreeMap<String, Team>,
}

impl Login {
    pub fn new(synced: LoginStores, user_id: &str, data_dir: std::path::PathBuf) -> Self {
        Login { synced: Arc::new(synced), user_id: user_id.to_string(), data_dir, teams: BTreeMap::new() }
    }

    /// The running apps follow `apps` (every team's): the gone ones go, the
    /// new ones boot next to the others, whose windows stay; each team's
    /// [`Membership`] follows `rows`. One team whose stores do not open leaves the
    /// others running. True = the set moved.
    pub fn follow(&mut self, engine: &super::SharedEngine, apps: &[TeamApp], rows: &LoginRows, cx: &mut gpui::App) -> bool {
        let mut moved = super::retain(engine, |a| apps.iter().any(|w| w.store_key == a.key()), cx);
        self.teams.retain(|id, _| apps.iter().any(|a| &a.team_id == id));
        let mut ids: Vec<&str> = apps.iter().map(|a| a.team_id.as_str()).collect();
        ids.dedup();
        let mut renamed = false;
        for id in ids {
            let identity = Membership::of(&self.user_id, id, rows);
            if let Some(team) = self.teams.get(id) {
                renamed |= team.identity.set(identity);
            } else {
                let viewer = Arc::new(MemberIdentity::new(identity));
                match super::Stores::open(self.data_dir.join(id)) {
                    Ok(stores) => {
                        self.teams.insert(id.to_string(), Team { stores: stores.connected(viewer.clone(), self.synced.clone()), identity: viewer });
                    }
                    Err(e) => {
                        tracing::warn!(team = %id, "apps: {e}");
                        continue;
                    }
                }
            }
            let own = apps.iter().filter(|a| a.team_id == id).map(|a| a.app.clone()).collect();
            moved |= super::add(engine, own, &self.teams[id].stores, cx);
        }
        if renamed {
            Pumps::refresh(&self.synced.pumps);
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    const SAMPLE: &str = include_str!("../../../../../ede/apps/notes.app.json");

    #[test]
    fn the_teams_published_apps_become_engine_apps() {
        let package: Value = serde_json::from_str(SAMPLE).unwrap();
        let rows = vec![
            row(json!({"id": "app-1", "team_id": "t-1", "slug": "notes", "name": "Notes (team)", "express": package.to_string(), "published_version": 3, "deleted_at": null})),
            row(json!({"id": "app-2", "team_id": "t-1", "slug": "draft", "name": "Draft", "express": package.to_string(), "published_version": 0, "deleted_at": null})),
            row(json!({"id": "app-3", "team_id": "t-2", "slug": "other", "name": "Other", "express": package.to_string(), "published_version": 1, "deleted_at": null})),
            row(json!({"id": "app-5", "team_id": "t-4", "slug": "six", "name": "Six", "package": {"formatVersion": 6, "id": "six"}, "published_version": 2, "deleted_at": null})),
            row(json!({"id": "app-4", "team_id": "t-1", "slug": "gone", "name": "Gone", "express": package.to_string(), "published_version": 1, "deleted_at": "2026-11-01 10:00:00"})),
        ];
        let apps = team_apps(&rows, "t-1");
        assert_eq!(apps.len(), 1);
        assert_eq!((apps[0].app.id.as_str(), apps[0].store_key.as_str(), apps[0].published), ("at-exponential-notes", "app-1", Some(3)));
        assert_eq!(apps[0].app.store_key.as_deref(), Some("app-1"));
        assert_eq!(apps[0].app.name, "Notes");
        assert!(apps[0].app.is("app-1") && apps[0].app.is("at-exponential-notes") && !apps[0].app.outdated());
        assert!(apps[0].app.is("at.exponential.notes"), "the installed Notes' pin is the team's");
        // Published in format 6 alone: listed, by the row's name, for its toast.
        let six = team_apps(&rows, "t-4").remove(0).app;
        assert_eq!((six.key(), six.name.as_str(), six.outdated(), six.served()), ("app-5", "Six", true, false));
        // #EXP-2782: the login's: every team's, each under its own team.
        let teams = [("t-2".to_string(), "Acme".to_string()), ("t-1".to_string(), "Side".to_string()), ("t-3".to_string(), "Empty".to_string())];
        let all: Vec<_> = login_apps(&rows, &teams).into_iter().map(|a| (a.store_key, a.team_id, a.app.team.unwrap())).collect();
        assert_eq!(all, [("app-3".to_string(), "t-2".to_string(), "Acme".to_string()), ("app-1".to_string(), "t-1".to_string(), "Side".to_string())]);
    }

    #[test]
    fn the_teams_records_group_by_app_with_iso_times() {
        let rows = vec![
            row(json!({"id": "r1", "app_id": "app-1", "team_id": "t-1", "kind": "note", "data": "{\"text\":\"hi\"}", "created_by": "u1", "author_id": "u1", "created_at": "2026-11-07 10:00:00", "updated_at": "2026-11-07T10:00:00Z"})),
            row(json!({"id": "r2", "app_id": "app-1", "team_id": "t-2", "kind": "note", "data": {}, "created_at": "2026-11-07T10:00:00Z", "updated_at": "2026-11-07T10:00:00Z"})),
        ];
        let grouped = record_rows(&rows, &HashMap::from([("app-1".to_string(), "t-1".to_string())]));
        assert_eq!(grouped.len(), 1);
        let r = &grouped["app-1"][0];
        assert_eq!((r.id.as_str(), r.data["text"].as_str()), ("r1", Some("hi")));
        assert_eq!(r.created_at, "2026-11-07T10:00:00.000Z");
    }

    /// Names and days as the Exponential app has them; a team without a
    /// zone (or with one nobody knows) has the computer's.
    #[test]
    fn a_teams_apps_know_its_people_and_its_zone() {
        let mut rows = LoginRows {
            members: vec![row(json!({"team_id": "t-1", "user_id": "u1", "role": "owner"}))],
            teams: vec![row(json!({"id": "t-1", "time_zone": "Pacific/Kiritimati"})), row(json!({"id": "t-2", "time_zone": null}))],
            names: Arc::new(user_names(&[row(json!({"id": "u2", "name": "Mia Weber"})), row(json!({"id": "u3", "name": null}))])),
        };
        let team = MemberIdentity::new(Membership::of("u1", "t-1", &rows));
        assert_eq!(team.names().get("u2").map(String::as_str), Some("Mia Weber"));
        assert_eq!(team.names().len(), 1);
        let zone = team.zone();
        assert_eq!(zone(1.8e12), 14 * 60);
        assert_eq!(MemberIdentity::new(Membership::of("u1", "t-2", &rows)).zone()(1.8e12), local_zone()(1.8e12));
        // The team moves: the running apps follow.
        assert!(!team.set(Membership::of("u1", "t-1", &rows)));
        rows.teams[0].insert("time_zone".into(), json!("Pacific/Pago_Pago"));
        assert!(team.set(Membership::of("u1", "t-1", &rows)));
        assert_eq!(zone(1.8e12), -11 * 60);
    }

    #[test]
    fn the_viewer_is_the_member_with_their_role() {
        let rows = vec![row(json!({"team_id": "t-1", "user_id": "u1", "role": "owner"})), row(json!({"team_id": "t-2", "user_id": "u1", "role": "member"}))];
        assert_eq!(member_identity(&rows, "u1", "t-1"), EngineIdentity::Member { user_id: "u1".into(), role: Some("owner".into()), access: None });
        assert_eq!(member_identity(&rows, "u9", "t-1"), EngineIdentity::Member { user_id: "u9".into(), role: None, access: None });
    }
}
