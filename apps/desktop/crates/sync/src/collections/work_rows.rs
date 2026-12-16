//! #EXP-2782: the login's work rows, whatever the app shows. The store's
//! collections hold ONE account's rows, the shown one's; while that is a
//! Local desktop the login's pipeline keeps syncing into its SQLite, and
//! this keeps in memory the few rows its background work plans from (the
//! session pickup, the ended-session sweep, eNet's allowlist):
//!
//! - `teams`, `users`, `agents`: whole (a handful of rows);
//! - `sessions`: every row, without its digest (4/5 of a row; no background
//!   work reads it);
//! - `messages`: only those of the sessions THIS device hosts and that have
//!   not ended, the set the CLI daemon's pass reads too
//!   (`backend_exponential::rows::pickup_session_ids`). A session that
//!   joins the set brings its messages with it;
//! - `events`: only the names the caller asks for (the move records).
//!
//! A second full set of collections held the whole `messages` table again
//! (118k rows on a busy account).

use super::*;

/// The rows background work reads, of one account ([`Store::work_rows`]).
#[derive(Clone)]
pub struct WorkRows {
    pub teams: Entity<Collection<Team>>,
    pub users: Entity<Collection<User>>,
    pub agents: Entity<Collection<AgentDefRow>>,
    pub sessions: Entity<Collection<SessionRow>>,
    pub messages: Entity<Collection<MessageRow>>,
    pub events: Entity<Collection<EventRow>>,
}

impl WorkRows {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            teams: cx.new(|_| Collection::new()),
            users: cx.new(|_| Collection::new()),
            agents: cx.new(|_| Collection::new()),
            sessions: cx.new(|_| Collection::new()),
            messages: cx.new(|_| Collection::new()),
            events: cx.new(|_| Collection::new()),
        }
    }

    /// The shown account's: the store's own collections.
    fn shown(collections: &Collections) -> Self {
        Self {
            teams: collections.teams.clone(),
            users: collections.users.clone(),
            agents: collections.agents.clone(),
            sessions: collections.sessions.clone(),
            messages: collections.messages.clone(),
            events: collections.events.clone(),
        }
    }

    fn clear(&self, cx: &mut App) {
        fn one<T: ShapeRow>(entity: &Entity<Collection<T>>, cx: &mut App) {
            entity.update(cx, |collection, _| {
                collection.clear();
                // A cleared table's memory goes too (a login's sessions).
                collection.rows.shrink_to_fit();
                collection.groups.shrink_to_fit();
            });
        }
        one(&self.teams, cx);
        one(&self.users, cx);
        one(&self.agents, cx);
        one(&self.sessions, cx);
        one(&self.messages, cx);
        one(&self.events, cx);
    }
}

/// Whose work rows are kept beside the shown account ([`SharedState`]).
pub struct Beside {
    account_id: String,
    device_id: String,
    events: &'static [&'static str],
    /// The sessions whose messages are kept (none leaves while this lives:
    /// an engine still settles what it was handed after its row ended).
    hosted: HashSet<String>,
    /// The first read is installed.
    loaded: bool,
    /// Tells a replaced [`Beside`]'s reads from this one's.
    generation: u64,
    /// Resolves (disconnects) once the first read is installed; a delta
    /// waits for it.
    pending: flume::Receiver<()>,
}

/// What [`read_all`] brings, read and decoded off the main thread.
struct Loaded {
    teams: Hydrated<Team>,
    users: Hydrated<User>,
    agents: Hydrated<AgentDefRow>,
    sessions: Hydrated<SessionRow>,
    messages: Hydrated<MessageRow>,
    events: Hydrated<EventRow>,
    hosted: HashSet<String>,
    phases: [ShapeSyncPhase; 6],
}

/// The shapes [`WorkRows`] holds, [`Loaded::phases`]' order.
const SHAPES: [&str; 6] = ["teams", "users", "agents", "sessions", "messages", "events"];

/// A session row as background work reads it: without its digest.
fn slim(mut map: Map<String, Value>) -> Map<String, Value> {
    map.remove("digest");
    map
}

/// Does this device host `row` (its messages are worth keeping)?
fn hosts(row: &SessionRow, device_id: &str) -> bool {
    row.on_device(device_id) && !row.is_ended()
}

fn read_sessions(sqlite: &ShapeStore) -> Result<Vec<(RowKey, SessionRow)>, StoreError> {
    let spec = SessionRow::spec();
    let (mut out, mut after) = (Vec::new(), None);
    loop {
        let maps = sqlite.read_page(spec, after.as_ref(), PAGE_ROWS)?;
        after = if maps.len() < PAGE_ROWS { None } else { maps.last().and_then(|row| ShapeStore::page_key(spec, row)) };
        out.extend(decode_rows::<SessionRow>(maps.into_iter().map(slim).collect()));
        if after.is_none() {
            return Ok(out);
        }
    }
}

fn read_messages<'a>(sqlite: &ShapeStore, sessions: impl IntoIterator<Item = &'a String>) -> Result<Vec<(RowKey, MessageRow)>, StoreError> {
    let ids: Vec<&str> = sessions.into_iter().map(String::as_str).collect();
    let mut out = Vec::new();
    // A few sessions at a time: the raw maps of all of them are never held
    // beside the decoded rows.
    for ids in ids.chunks(16) {
        out.extend(decode_rows::<MessageRow>(sqlite.read_where_in(MessageRow::spec(), "session_id", ids)?));
    }
    Ok(out)
}

fn read_all(sqlite: &ShapeStore, device_id: &str, events: &[&str]) -> Result<Loaded, StoreError> {
    let _span = tracing::debug_span!("sync.hydrate", shape = "work_rows").entered();
    let phases = SHAPES.map(|shape| phase_from_store(sqlite, shape));
    let sessions = read_sessions(sqlite)?;
    let hosted: HashSet<String> = sessions.iter().filter(|(_, row)| hosts(row, device_id)).map(|(_, row)| row.id.clone()).collect();
    Ok(Loaded {
        teams: Hydrated::build(read_decoded(sqlite)?),
        users: Hydrated::build(read_decoded(sqlite)?),
        agents: Hydrated::build(read_decoded(sqlite)?),
        messages: Hydrated::build(read_messages(sqlite, &hosted)?),
        events: Hydrated::build(decode_rows(sqlite.read_where_in(EventRow::spec(), "name", events)?)),
        sessions: Hydrated::build(sessions),
        hosted,
        phases,
    })
}

/// One batch of the shapes that are kept in part, read back off the main
/// thread.
enum Part {
    Sessions { rows: Batch<SessionRow>, joined: Vec<String>, messages: Vec<(RowKey, MessageRow)> },
    Messages(Batch<MessageRow>),
    Events(Batch<EventRow>),
}

impl Store {
    /// #EXP-2782: keep `config`'s account (the login) working while the
    /// store shows another (a Local desktop): its pipeline runs on (started
    /// when it does not) and its work rows are read beside the shown ones,
    /// off the main thread. `device_id` = this device; `events` = the event
    /// names to keep. The same account again changes nothing; connecting
    /// the account itself ([`Self::connect`]) ends it.
    pub fn keep_beside(&self, config: AccountSyncConfig, device_id: &str, events: &'static [&'static str], cx: &mut App) -> Result<(), StoreError> {
        let account_id = config.account_id.clone();
        if self.state.read(cx).beside.as_ref().is_some_and(|beside| beside.account_id == account_id) {
            return Ok(());
        }
        self.drop_beside(cx);
        main_wait::waited("sync.open", || self.manager.start_account(config))?;
        let (done, pending) = flume::bounded::<()>(1);
        let generation = self.beside_generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.state.update(cx, |state, _| {
            state.beside = Some(Beside { account_id, device_id: device_id.to_string(), events, hosted: HashSet::new(), loaded: false, generation, pending });
        });
        let store = self.clone();
        cx.spawn(async move |cx| {
            store.load_beside(generation, false, cx).await;
            drop(done);
        })
        .detach();
        Ok(())
    }

    /// Nobody's rows are kept beside the shown ones any more (the login
    /// holds the store again, or signed out). Its pipeline is the caller's.
    pub fn drop_beside(&self, cx: &mut App) {
        if self.state.update(cx, |state, _| state.beside.take()).is_some() {
            self.beside.clear(cx);
        }
    }

    /// The account [`Self::keep_beside`] keeps.
    pub fn beside_account(&self, cx: &App) -> Option<String> {
        self.state.read(cx).beside.as_ref().map(|beside| beside.account_id.clone())
    }

    /// `account_id`'s work rows: the store's own collections while it shows
    /// the account, else the ones kept beside them once they are read.
    /// `None` = not in memory.
    pub fn work_rows(&self, account_id: &str, cx: &App) -> Option<WorkRows> {
        let state = self.state.read(cx);
        if state.session.account_id() == Some(account_id) {
            return Some(WorkRows::shown(&self.collections));
        }
        state.beside.as_ref().is_some_and(|beside| beside.loaded && beside.account_id == account_id).then(|| self.beside.clone())
    }

    /// The rows [`Self::keep_beside`] fills, to observe (empty while nobody
    /// is kept).
    pub fn beside_rows(&self) -> &WorkRows {
        &self.beside
    }

    /// #EXP-1909: are `account_id`'s session rows the server's, right now?
    /// Read, caught up to the server's head in this app run (never the
    /// cache's rows alone), with the pipeline neither offline nor catching
    /// up after a restart.
    pub fn sessions_in_sync(&self, account_id: &str, cx: &App) -> bool {
        if self.session(cx).account_id() == Some(account_id) {
            let status = self.sync_status(cx);
            return self.collections.is_hydrated("sessions")
                && self.collections.sessions.read(cx).is_caught_up()
                && matches!(status.health, SyncHealth::Ok)
                && !status.catching_up;
        }
        let healthy = self.state.read(cx).sync_health.get(account_id).is_none_or(|health| health.health(SystemTime::now()) == SyncHealth::Ok);
        healthy && self.work_rows(account_id, cx).is_some_and(|rows| rows.sessions.read(cx).is_caught_up())
    }

    /// Reads the kept rows whole and installs them (the first read, or
    /// after a refetch replaced one of the tables).
    async fn load_beside(&self, generation: u64, up_to_date: bool, cx: &mut AsyncApp) {
        let Some((account_id, device_id, events)) = self.beside_of(generation, cx, |beside| (beside.account_id.clone(), beside.device_id.clone(), beside.events)) else { return };
        let Some(sqlite) = self.manager.store(&account_id) else { return };
        let read = cx.background_executor().spawn(async move { read_all(&sqlite, &device_id, events) }).await;
        let loaded = match read {
            Ok(loaded) => loaded,
            Err(err) => {
                log::warn!("[sync] reading the login's work rows failed: {err}");
                return;
            }
        };
        let rows = self.beside.clone();
        let state = self.state.clone();
        let replaced = cx.update(|cx| {
            let wanted = state.update(cx, |state, _| match &mut state.beside {
                Some(beside) if beside.generation == generation => {
                    beside.hosted.extend(loaded.hosted);
                    beside.loaded = true;
                    true
                }
                _ => false,
            });
            if !wanted {
                return None;
            }
            fn put<T: ShapeRow>(entity: &Entity<Collection<T>>, rows: Hydrated<T>, phase: ShapeSyncPhase, up_to_date: bool, cx: &mut App) -> Hydrated<T> {
                entity.update(cx, |collection, cx| {
                    let replaced = collection.install(rows);
                    collection.set_phase(phase);
                    collection.caught_up |= up_to_date;
                    cx.notify();
                    replaced
                })
            }
            let [teams, users, agents, sessions, messages, events] = loaded.phases;
            // `up_to_date` is the sessions' (the one table whose word the
            // sweep waits for).
            Some((
                put(&rows.teams, loaded.teams, teams, false, cx),
                put(&rows.users, loaded.users, users, false, cx),
                put(&rows.agents, loaded.agents, agents, false, cx),
                put(&rows.messages, loaded.messages, messages, false, cx),
                put(&rows.events, loaded.events, events, false, cx),
                put(&rows.sessions, loaded.sessions, sessions, up_to_date, cx),
            ))
        });
        cx.background_executor().spawn(async move { drop(replaced) }).detach();
    }

    fn beside_of<R>(&self, generation: u64, cx: &mut AsyncApp, read: impl FnOnce(&Beside) -> R) -> Option<R> {
        self.state.read_with(cx, |state, _| state.beside.as_ref().filter(|beside| beside.generation == generation).map(read))
    }

    /// The generation of the rows kept for `account_id`, if they are its.
    pub(super) fn beside_generation_of(&self, account_id: &str, cx: &mut AsyncApp) -> Option<u64> {
        self.state.read_with(cx, |state, _| state.beside.as_ref().filter(|beside| beside.account_id == account_id).map(|beside| beside.generation))
    }

    /// A pipeline restart: the rows are old until the server answers again.
    pub(super) fn beside_restarted(&self, cx: &mut AsyncApp) {
        self.beside.sessions.update(cx, |sessions, _| sessions.caught_up = false);
    }

    /// One delta of the account kept beside the shown one.
    pub(super) async fn apply_beside(&self, generation: u64, shape: &str, keys: Vec<RowKey>, full_replace: bool, up_to_date: bool, sqlite: &Arc<ShapeStore>, cx: &mut AsyncApp) {
        if !SHAPES.contains(&shape) {
            return;
        }
        let Some((pending, device_id, names)) = self.beside_of(generation, cx, |beside| (beside.pending.clone(), beside.device_id.clone(), beside.events)) else { return };
        let _ = pending.recv_async().await;
        if full_replace || self.beside_of(generation, cx, |beside| beside.loaded) == Some(false) {
            return self.load_beside(generation, up_to_date && shape == "sessions", cx).await;
        }
        let rows = &self.beside;
        match shape {
            "teams" => return self.commit_beside(generation, &rows.teams, keys, up_to_date, sqlite, cx).await,
            "users" => return self.commit_beside(generation, &rows.users, keys, up_to_date, sqlite, cx).await,
            "agents" => return self.commit_beside(generation, &rows.agents, keys, up_to_date, sqlite, cx).await,
            _ => {}
        }
        let Some(hosted) = self.beside_of(generation, cx, |beside| if keys.is_empty() { HashSet::new() } else { beside.hosted.clone() }) else { return };
        let (phase, part) = {
            let (shape, sqlite) = (shape.to_string(), Arc::clone(sqlite));
            let read = cx.background_executor().spawn(async move {
                let phase = phase_from_store(&sqlite, &shape);
                let part = match shape.as_str() {
                    "sessions" => {
                        let rows = read_batch_with::<SessionRow>(&keys, &sqlite, slim);
                        let joined: Vec<String> =
                            rows.iter().filter_map(|(_, row)| row.as_ref()).filter(|row| hosts(row, &device_id) && !hosted.contains(&row.id)).map(|row| row.id.clone()).collect();
                        let messages = read_messages(&sqlite, &joined).unwrap_or_else(|err| {
                            log::warn!("[sync messages] reading a joined session's failed: {err}");
                            Vec::new()
                        });
                        Part::Sessions { rows, joined, messages }
                    }
                    "messages" => {
                        let mut rows = read_batch_with::<MessageRow>(&keys, &sqlite, |map| map);
                        rows.retain(|(_, row)| row.as_ref().is_none_or(|row| hosted.contains(&row.session_id)));
                        Part::Messages(rows)
                    }
                    _ => {
                        let mut rows = read_batch_with::<EventRow>(&keys, &sqlite, |map| map);
                        rows.retain(|(_, row)| row.as_ref().is_none_or(|row| row.name.as_deref().is_some_and(|name| names.contains(&name))));
                        Part::Events(rows)
                    }
                };
                (phase, part)
            });
            read.await
        };
        if self.beside_of(generation, cx, |_| ()).is_none() {
            return;
        }
        match part {
            Part::Sessions { rows, joined, messages } => {
                // A joined session's messages land before its row: no pass
                // plans the one without the other.
                if !joined.is_empty() {
                    self.state.update(cx, |state, _| {
                        if let Some(beside) = &mut state.beside {
                            beside.hosted.extend(joined);
                        }
                    });
                }
                if !messages.is_empty() {
                    let phase = self.beside.messages.read_with(cx, |messages, _| messages.phase());
                    commit_batch(&self.beside.messages, messages.into_iter().map(|(key, row)| (key, Some(row))).collect(), phase, false, cx);
                }
                commit_batch(&self.beside.sessions, rows, phase, up_to_date, cx);
            }
            Part::Messages(rows) => {
                let rows = self.beside.messages.read_with(cx, |held, _| known(rows, held));
                commit_batch(&self.beside.messages, rows, phase, up_to_date, cx);
            }
            Part::Events(rows) => {
                let rows = self.beside.events.read_with(cx, |held, _| known(rows, held));
                commit_batch(&self.beside.events, rows, phase, up_to_date, cx);
            }
        }
    }

    async fn commit_beside<T: ShapeRow + Send + 'static>(&self, generation: u64, entity: &Entity<Collection<T>>, keys: Vec<RowKey>, up_to_date: bool, sqlite: &Arc<ShapeStore>, cx: &mut AsyncApp) {
        let sqlite = Arc::clone(sqlite);
        let read = cx.background_executor().spawn(async move { read_batch::<T>(&keys, &sqlite) });
        let Some((rows, phase)) = read.await else { return };
        if self.beside_of(generation, cx, |_| ()).is_some() {
            commit_batch(entity, rows, phase, up_to_date, cx);
        }
    }
}

/// The batch without the deletes of rows never kept (they would wake the
/// observers for nothing).
fn known<T>(mut rows: Batch<T>, held: &Collection<T>) -> Batch<T> {
    rows.retain(|(key, row)| row.is_some() || held.get_key(key).is_some());
    rows
}
