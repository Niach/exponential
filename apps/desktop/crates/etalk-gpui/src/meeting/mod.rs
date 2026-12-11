//! NEW-57: MEETING MODE in the IDE on the member's voice device
//! (`packages/etalk/fixtures/meeting.json`). The host side: it
//! follows the voice settings (`meetingStartedAt`, `desktopAudio`,
//! `desktopAudioApps`) handed over on every heartbeat, asks the speech
//! worker to listen per channel, folds the finalized segments through
//! `etalk::meeting::flush_step`, sends each batch to the member's
//! conversation with the voice agent (`sessions.send` with `meeting: true`),
//! keeps the raw segments in the IDE's SQLite for 30 days and owns the pause.
//!
//! The rest of the IDE reads [`MeetingState`] (a gpui Global; observe it
//! with `cx.observe_global::<MeetingState>`) and flips the pause with
//! [`set_paused`]; the pause hotkey is grabbed by [`sync_pause_hotkey`].
//! THE consent dialog is the host's ([`crate::Surface::MeetingConsent`]),
//! the sends and the stops go through it ([`crate::TalkHost::send`],
//! [`crate::VoiceWrite`]).
//!
//! A meeting runs here while THIS device is the voice device, an agent is
//! picked and `meetingStartedAt` is set (`clearOnNone`); anything else, a
//! sign-out included (its settings reset to the defaults), stops it. The
//! meeting's id is its `meetingStartedAt`, so a restarted worker picks the
//! same meeting up. #FEED-163 RESTART: a restarted IDE PROCESS never does:
//! the local log remembers the meeting it listened to, and when the voice
//! row still holds that one at the next start, the IDE stops it
//! (`voice.stopMeeting {reason: 'restart'}`) and opens THE consent dialog
//! instead ([`etalk::meeting::meeting_resume_asks`]); a meeting it never
//! listened to starts as usual. FLUSH: segments queue; `wake` (the phrase
//! opening a `you` segment), `ptt` (a push-to-talk key-down, which the
//! worker answers `MeetingFlushNow`), `tick` (every second) and `turnDone`
//! (the agent's reply row after the turn's own message, or the turn
//! timeout) step `flush_step`; a send carries every queued segment, split by
//! `meeting_messages` under the server's text limit. At most
//! `flush.maxQueued` segments wait in memory (the oldest go, logged; the
//! local log keeps them). A failed send puts its segments back at the head
//! of the queue and the next try waits (`flush.backoffMs` doubling to
//! `flush.backoffMaxMs`); a refusal (4xx) drops the batch, logged. A split
//! batch that failed after some parts landed requeues only the unsent parts;
//! every part keeps its `clientMessageId` across retries (the server dedupes
//! a part it already took). A send answered after a newer one went out still
//! puts a failed batch back (the running meeting, or the stop draining it).
//! A batch goes out only while the account that started the meeting is
//! signed in. A sign-out or an account switch deletes the local log (the
//! log remembers its account, so a start signed out still catches a switch).
//!
//! STOP (meeting.json FLUSH): a stop by the settings (`voice.stopMeeting`,
//! another voice device or agent) asks the worker to DRAIN (every channel's
//! open segment closed and transcribed, then `MeetingStopped`) and sends
//! everything still queued as ONE final `meeting: true` batch past the
//! in-flight slot; a failed final send leaves it in the local log only. A
//! sign-out or account change sends nothing more ([`stop_drains`]). A quit
//! stops the meeting and sends the final batch at once, waiting at most
//! [`QUIT_SEND_TIMEOUT`].

mod log;

use std::cmp::Ordering;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, Global};

use etalk::meeting::{flush_step, meeting_messages, DesktopAudio, DesktopAudioCapability, FlushEvent, FlushState, MeetingSegment, MEETING};
use etalk::voice::VoiceSettings;

use self::log::{purges_log, LogWriter, LoggedSegment};
use crate::host::{self, now_ms, Notice, Outgoing, SendError, SendJob, Sent, Surface, VoiceWrite};
use crate::push_to_talk::hotkey::{self, HotkeyEvent};

/// What the tray, the rail, Settings → Voice and the call host read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingState {
    /// A meeting runs on THIS device (the voice device, `meetingStartedAt` set).
    pub running: bool,
    /// The pause hotkey holds every channel (and screen memory) paused.
    pub paused: bool,
    /// The worker reported the meeting's channels listening and the pause
    /// does not hold them (the tray's and the rail's dot, voice.json
    /// `trayIcon` `meetingListening`).
    pub listening: bool,
    /// `etalk::meeting::who(...)` for the running meeting (the tray label).
    pub who: String,
}

impl Global for MeetingState {}

/// How often the queue is looked at (`tick`).
const TICK: Duration = Duration::from_secs(1);
/// How long a draining stop waits for the worker's `MeetingStopped`
/// before the final batch goes anyway (the worker may be gone).
const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the local log is pruned while the IDE runs.
const PRUNE_EVERY_MS: i64 = 3_600_000;
/// F20: how long a quit waits for the final batch to go out.
const QUIT_SEND_TIMEOUT: Duration = Duration::from_secs(2);

/// The meeting THIS device should hold now (None = none).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    /// `meetingStartedAt`: the meeting's id (the local log's `meeting_id`).
    id: String,
    agent_id: String,
    language: String,
    desktop_audio: DesktopAudio,
    app_ids: Vec<String>,
}

fn wanted_for(settings: &VoiceSettings, device_id: &str, now_ms: i64) -> Option<Wanted> {
    if settings.voice_device_id.as_deref() != Some(device_id) {
        return None;
    }
    let settings = settings.clone().clear_on_none();
    // AUTO-STOP: on this device's own clock (an offline device stops too).
    if !settings.meeting()
        || etalk::meeting::meeting_expired(settings.meeting_started_at.as_deref(), now_ms, settings.auto_stop_hours())
    {
        return None;
    }
    Some(Wanted {
        id: settings.meeting_started_at.clone()?,
        agent_id: settings.agent_id.clone()?,
        language: settings.language().to_string(),
        desktop_audio: settings.desktop_audio,
        app_ids: settings.desktop_audio_apps.iter().map(|app| app.id.clone()).collect(),
    })
}

/// The worker's selection for `desktop_audio` with the picked apps.
fn selection_of(desktop_audio: DesktopAudio, app_ids: &[String]) -> etalk::MeetingApps {
    match desktop_audio {
        DesktopAudio::Off => etalk::MeetingApps::Off,
        DesktopAudio::All => etalk::MeetingApps::All,
        DesktopAudio::Include => etalk::MeetingApps::Include(app_ids.to_vec()),
        DesktopAudio::Exclude => etalk::MeetingApps::Exclude(app_ids.to_vec()),
    }
}

fn capability_of(capability: etalk::apps::Capability) -> DesktopAudioCapability {
    match capability {
        etalk::apps::Capability::None => DesktopAudioCapability::None,
        etalk::apps::Capability::System => DesktopAudioCapability::System,
        etalk::apps::Capability::PerApp => DesktopAudioCapability::PerApp,
    }
}

/// Agent turns per meeting hour (`[meeting] turns/h`, RISK MEASURED).
fn turns_per_hour(turns: u32, elapsed_ms: i64) -> f64 {
    if elapsed_ms <= 0 {
        return 0.0;
    }
    f64::from(turns) * 3_600_000.0 / elapsed_ms as f64
}

/// One message of a split batch: its segments (queued at `ats`, where
/// known), its text and the `clientMessageId` it keeps across retries.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    segments: Vec<MeetingSegment>,
    ats: Vec<i64>,
    text: String,
    id: String,
}

/// `etalk::meeting::meeting_messages`' order (start, `you` first, then by
/// label): the split packs the segments in it.
fn segment_order(a: &MeetingSegment, b: &MeetingSegment) -> Ordering {
    a.start_ms.cmp(&b.start_ms).then_with(|| match (a.channel == "you", b.channel == "you") {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (true, true) => Ordering::Equal,
        (false, false) => a.label.cmp(&b.label),
    })
}

/// The one message `segments` read as (they fit one by construction).
fn part_of(pairs: Vec<(MeetingSegment, Option<i64>)>, id: String) -> Part {
    let (segments, ats): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
    let text = meeting_messages(&segments, MEETING.flush.max_message_chars).into_iter().next().unwrap_or_default();
    Part { segments, ats: ats.into_iter().flatten().collect(), text, id }
}

/// `meeting_messages`' split, keeping which segments make up each message
/// (the texts are exactly `meeting_messages(segments)`), each with a new id.
fn split_parts(segments: Vec<MeetingSegment>, ats: Vec<i64>) -> Vec<Part> {
    let mut ats = ats.into_iter();
    let mut pairs: Vec<(MeetingSegment, Option<i64>)> = segments.into_iter().map(|segment| (segment, ats.next())).collect();
    pairs.sort_by(|a, b| segment_order(&a.0, &b.0));
    let fits = |pairs: &[(MeetingSegment, Option<i64>)]| {
        let segments: Vec<MeetingSegment> = pairs.iter().map(|(segment, _)| segment.clone()).collect();
        meeting_messages(&segments, MEETING.flush.max_message_chars).len() <= 1
    };
    let mut parts = Vec::new();
    let mut current: Vec<(MeetingSegment, Option<i64>)> = Vec::new();
    for pair in pairs {
        current.push(pair);
        if current.len() > 1 && !fits(&current) {
            let last = current.pop().expect("just pushed");
            parts.push(part_of(std::mem::take(&mut current), uuid::Uuid::new_v4().to_string()));
            current.push(last);
        }
    }
    if !current.is_empty() {
        parts.push(part_of(current, uuid::Uuid::new_v4().to_string()));
    }
    parts
}

/// The queue and `flush_step`'s state: `segments[i]` arrived at
/// `state.queued[i]`.
#[derive(Debug, Default)]
struct Batcher {
    state: FlushState,
    segments: Vec<MeetingSegment>,
    /// The head of `segments` as parts already formed (segment count,
    /// `clientMessageId`): a retry sends them again as the same parts.
    formed: Vec<(usize, String)>,
    /// The formed parts the last [`Self::step`] / [`Self::take_all`] took,
    /// for [`Self::form`].
    taken: Vec<(usize, String)>,
    /// Failed sends in a row (the backoff's exponent).
    failures: u32,
    /// No send before this (epoch ms): the backoff after a failure.
    retry_at: i64,
}

/// The wait after the `failures`-th failed send in a row (meeting.json
/// FLUSH: `backoffMs` doubling up to `backoffMaxMs`).
fn backoff_ms(failures: u32) -> i64 {
    let flush = MEETING.flush;
    let doubled = flush.backoff_ms.saturating_mul(1_i64 << failures.saturating_sub(1).min(30));
    doubled.min(flush.backoff_max_ms)
}

/// A send's answer the batch can never pass (the host says the receiver
/// refused it; Exponential: a 4xx other than 401, 408, 429): dropped, never
/// requeued.
fn refused(err: &SendError) -> bool {
    err.refused
}

impl Batcher {
    /// One flush event at `at`; the segments to send now (with when each
    /// was queued), if any. While backing off it only queues (a trigger is
    /// remembered).
    fn step(&mut self, event: FlushEvent, at: i64, segment: Option<MeetingSegment>) -> Option<(Vec<MeetingSegment>, Vec<i64>)> {
        if let Some(segment) = segment {
            self.segments.push(segment);
        }
        if at < self.retry_at {
            match event {
                FlushEvent::Segment => self.state.queued.push(at),
                FlushEvent::TurnDone => self.state.in_flight_since = None,
                FlushEvent::Wake | FlushEvent::Ptt if !self.state.queued.is_empty() => self.state.urgent = true,
                _ => {}
            }
            return None;
        }
        let mut ats = self.state.queued.clone();
        if event == FlushEvent::Segment {
            ats.push(at);
        }
        let send = flush_step(&mut self.state, event, at)?.min(self.segments.len());
        ats.truncate(send);
        self.take_formed(send);
        Some((self.segments.drain(..send).collect(), ats))
    }

    /// The formed parts wholly inside the first `count` segments move to
    /// `taken`; one cut by the count is formed anew (and so is the rest).
    fn take_formed(&mut self, count: usize) {
        self.taken.clear();
        let mut covered = 0;
        while let Some(&(len, _)) = self.formed.first() {
            if covered + len > count {
                break;
            }
            covered += len;
            self.taken.push(self.formed.remove(0));
        }
        if covered < count {
            self.formed.clear();
        }
    }

    /// The segments (queued at `ats`) a step or a stop took, as the
    /// messages they go out as: a retried part again with its id, the rest
    /// split ([`split_parts`]).
    fn form(&mut self, segments: Vec<MeetingSegment>, ats: Vec<i64>) -> Vec<Part> {
        let mut segments = segments.into_iter();
        let mut ats = ats.into_iter();
        let mut parts = Vec::new();
        for (len, id) in std::mem::take(&mut self.taken) {
            let pairs: Vec<_> = segments.by_ref().take(len).map(|segment| (segment, ats.next())).collect();
            if !pairs.is_empty() {
                parts.push(part_of(pairs, id));
            }
        }
        parts.extend(split_parts(segments.collect(), ats.collect()));
        parts
    }

    /// A stop's final batch: everything queued, the in-flight slot ignored
    /// (its retried parts in `taken`, for [`Self::form`]).
    fn take_all(&mut self) -> Vec<MeetingSegment> {
        self.take_formed(self.segments.len());
        self.state = FlushState::default();
        std::mem::take(&mut self.segments)
    }

    /// `parts` go back to the head of the queue, keeping their ids; the
    /// flush state and the backoff stay as they are.
    fn restore(&mut self, parts: Vec<Part>) {
        for part in parts.into_iter().rev() {
            self.formed.insert(0, (part.segments.len(), part.id));
            self.state.queued.splice(0..0, part.ats);
            self.segments.splice(0..0, part.segments);
        }
    }

    /// The send of `parts` failed at `now`: they go back to the head of the
    /// queue, no turn is in flight, and the next try waits [`backoff_ms`].
    fn requeue(&mut self, parts: Vec<Part>, now: i64) {
        self.state.in_flight_since = None;
        self.restore(parts);
        self.failures = self.failures.saturating_add(1);
        self.retry_at = now + backoff_ms(self.failures);
    }

    /// The send was refused (4xx): the batch is dropped, the slot freed.
    fn refused(&mut self) {
        self.taken.clear();
        self.state.in_flight_since = None;
        self.failures = 0;
        self.retry_at = 0;
    }

    /// A send went through: the backoff resets.
    fn sent(&mut self) {
        self.failures = 0;
        self.retry_at = 0;
    }

    /// Keep at most `flush.maxQueued` segments in memory: the oldest go
    /// (the local log keeps them). Answers how many went.
    fn cap(&mut self) -> usize {
        let over = self.segments.len().saturating_sub(MEETING.flush.max_queued);
        if over > 0 {
            // The head's formed parts lose their segments: formed anew.
            self.formed.clear();
            self.segments.drain(..over);
            let queued_over = over.min(self.state.queued.len());
            self.state.queued.drain(..queued_over);
        }
        over
    }
}

/// The turn in flight: its own message (once the send answered).
#[derive(Clone, Debug)]
struct Turn {
    session_id: String,
    message_id: Option<String>,
}

/// A stop sends the final batch only for the account that ran the meeting
/// (a sign-out or another account sends nothing more). The same rule gates
/// every send of a running meeting.
fn stop_drains(started_by: Option<&str>, signed_in: Option<&str>) -> bool {
    started_by.is_some() && started_by == signed_in
}

/// A draining stop: the worker's last segments still join `batcher`.
struct Stopping {
    id: String,
    agent_id: String,
    batcher: Batcher,
}

/// A meeting part's send: the member's conversation with the voice agent
/// (voice.json `utteranceInput`), `meeting: true`, the part's
/// `clientMessageId`.
fn part_input(agent_id: &str, part: &Part, cx: &App) -> Option<Outgoing> {
    let outgoing = host::outgoing(agent_id, &part.text, cx)?;
    Some(Outgoing { meeting: true, client_message_id: Some(part.id.clone()), ..outgoing })
}

/// Every part of a final batch, in order; the first failure ends it.
fn send_final(jobs: Vec<SendJob>, count: usize) {
    for job in jobs {
        if let Err(err) = job() {
            ::log::warn!("[meeting] the final batch was not sent ({err}); {count} segment(s) stay in the local log");
            return;
        }
    }
    ::log::info!("[meeting] sent the final batch ({count} segment(s))");
}

/// A final batch ready to go: its parts' sends, its segment count.
type FinalBatch = (Vec<SendJob>, usize);

/// Every send of `outgoing`, prepared (None = signed out).
fn jobs(outgoing: Vec<Outgoing>, cx: &App) -> Option<Vec<SendJob>> {
    outgoing.into_iter().map(|outgoing| host::send(outgoing, cx)).collect()
}

/// `meeting::who` of the member's settings, with the voice device's capability.
pub fn who_of(settings: &VoiceSettings, cx: &App) -> String {
    let (capability, _) = match (settings.voice_device_id.as_deref(), host::host(cx)) {
        (Some(device_id), Some(host)) => host.desktop_audio(device_id, cx),
        _ => Default::default(),
    };
    etalk::meeting::who(settings.desktop_audio, &settings.desktop_audio_apps, capability)
}

/// Store a meeting start or stop through the host; the stored settings go to
/// the speaker (the host follows them).
pub fn write(write: VoiceWrite, cx: &mut App) {
    if let Some(host) = host::host(cx) {
        host.write(write, Box::new(|_| {}), cx);
    }
}

/// The portal shortcut id the pause hotkey binds.
const PAUSE_ID: &str = "pause-listening";

/// The live pause grab (dropping it lets the keys go).
#[derive(Default)]
struct PauseHotkey(Option<hotkey::Grab>);

impl Global for PauseHotkey {}

/// Grab `pause.shortcut` while `wanted` (the voice device, a meeting runs or
/// screen memory is on); each press toggles [`set_paused`]. Letting it go
/// resumes. Main thread (the native grab lives there).
pub fn sync_pause_hotkey(wanted: bool, cx: &mut App) {
    let held = cx.try_global::<PauseHotkey>().is_some_and(|pause| pause.0.is_some());
    if wanted == held {
        return;
    }
    if !wanted {
        cx.set_global(PauseHotkey(None));
        if state(cx).paused {
            set_paused(false, cx);
        }
        return;
    }
    let (tx, rx) = flume::unbounded::<HotkeyEvent>();
    let grab = hotkey::grab_as(&MEETING.pause.shortcut, PAUSE_ID, &MEETING.copy.pause, tx);
    cx.set_global(PauseHotkey(Some(grab)));
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv_async().await {
            match event {
                HotkeyEvent::Down => cx.update(pause_key),
                HotkeyEvent::Status(status) => {
                    if let Some(reason) = status.reason() {
                        ::log::info!("[meeting] the pause hotkey is not held system-wide: {reason:?}");
                    }
                }
                HotkeyEvent::Up => {}
            }
        }
    })
    .detach();
}

/// A press of the pause hotkey toggles Pause listening. #EXP-1938: not
/// while computer use holds the person's input: the chord is an agent's
/// synthetic keystroke then, never the person's.
fn pause_key(cx: &mut App) {
    if host::input_held(cx) {
        return;
    }
    let paused = state(cx).paused;
    set_paused(!paused, cx);
}

/// The running meeting.
struct Running {
    /// The account signed in when it started.
    account: Option<String>,
    wanted: Wanted,
    capability: etalk::apps::Capability,
    started_ms: i64,
    turns: u32,
    batcher: Batcher,
    turn: Option<Turn>,
    /// Bumped by every send: an older send's answer is ignored.
    generation: u64,
}

pub struct MeetingHost {
    device_id: String,
    client: Option<etalk::SpeechClient>,
    /// #EXP-2653: the local log, on its own thread.
    log: Option<LogWriter>,
    running: Option<Running>,
    stopping: Option<Stopping>,
    paused: bool,
    /// The worker's last `MeetingListening` for the running meeting.
    listening: bool,
    last_prune_ms: i64,
    tick_generation: u64,
    /// The account signed in when last looked at ([`purges_log`]).
    account: Option<String>,
    /// #FEED-163 RESTART: the meeting the previous IDE process listened to
    /// (read once at start): never listened to again without a new consent.
    listened_before: Option<String>,
    /// #EXP-2653: the log's thread answered `listened_before`; nothing
    /// starts listening before.
    log_ready: bool,
    /// The restart stop + consent went out (once per process).
    resume_asked: bool,
}

struct MeetingHostGlobal(Entity<MeetingHost>);

impl Global for MeetingHostGlobal {}

fn host(cx: &App) -> Option<Entity<MeetingHost>> {
    cx.try_global::<MeetingHostGlobal>().map(|global| global.0.clone())
}

/// Install the Global and start following the voice settings. ONCE, after
/// `speak_replies::install` (it shares that worker and its settings). The
/// host's messages (`turnDone`) and sign-ins arrive through
/// [`crate::messages_changed`] and [`crate::session_changed`].
pub(crate) fn init(cx: &mut App) {
    cx.set_global(MeetingState::default());
    let Some(speaker) = crate::speak_replies::entity(cx) else { return };
    let Some(host) = host::host(cx) else { return };
    let data_dir: PathBuf = host.data_dir();
    let device_id = host.device_id();
    // #EXP-2653: the log opens and reads on its own thread; the host
    // follows the settings once it answered.
    let (log, ready) = LogWriter::spawn(data_dir);
    let entity = cx.new(|cx: &mut Context<MeetingHost>| {
        cx.observe(&speaker, |this: &mut MeetingHost, _, cx| this.follow(cx)).detach();
        cx.spawn(async move |this, cx| {
            let listened = ready.recv_async().await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                this.listened_before = listened;
                this.log_ready = true;
                this.follow(cx);
            });
        })
        .detach();
        MeetingHost {
            device_id,
            client: crate::speak_replies::client(cx),
            log: Some(log),
            running: None,
            stopping: None,
            paused: false,
            listening: false,
            last_prune_ms: 0,
            tick_generation: 0,
            account: None,
            listened_before: None,
            log_ready: false,
            resume_asked: false,
        }
    });
    entity.update(cx, |this, cx| {
        this.follow_account(crate::speak_replies::session_account(cx));
        this.prune();
        this.follow(cx);
    });
    // F20: a quit stops the meeting and sends what is queued (the worker's
    // drain is not waited for), at most QUIT_SEND_TIMEOUT.
    cx.on_app_quit({
        let entity = entity.clone();
        move |cx| {
            let batches: Vec<FinalBatch> = entity.update(cx, |this, cx| {
                let older = this.final_batch(None, cx);
                this.stop(cx);
                older.into_iter().chain(this.final_batch(None, cx)).collect()
            });
            if !batches.is_empty() {
                let (done, wait) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    for (jobs, count) in batches {
                        send_final(jobs, count);
                    }
                    let _ = done.send(());
                });
                if wait.recv_timeout(QUIT_SEND_TIMEOUT).is_err() {
                    ::log::warn!("[meeting] quit: the final batch did not go out within {QUIT_SEND_TIMEOUT:?}; it stays in the local log");
                }
            }
            // #EXP-2653: the log's last segments land before the process ends.
            let flushed = entity.read(cx).log.as_ref().is_none_or(|log| log.flush(QUIT_SEND_TIMEOUT));
            if !flushed {
                ::log::warn!("[meeting] quit: the local log did not finish within {QUIT_SEND_TIMEOUT:?}");
            }
            async {}
        }
    })
    .detach();
    cx.set_global(MeetingHostGlobal(entity));
}

/// The current state (default before [`init`]).
pub fn state(cx: &App) -> MeetingState {
    cx.try_global::<MeetingState>().cloned().unwrap_or_default()
}

/// Pause or resume listening (the hotkey and the tray's Pause listening):
/// every meeting channel and screen memory (`epilot_screen::set_hotkey_paused`).
pub fn set_paused(paused: bool, cx: &mut App) {
    epilot_screen::set_hotkey_paused(paused);
    if let Some(entity) = host(cx) {
        entity.update(cx, |this, _| {
            this.paused = paused;
            if let (Some(running), Some(client)) = (this.running.as_ref(), this.client.as_ref()) {
                client.meeting_pause(running.wanted.id.clone(), paused);
            }
        });
    }
    let mut next = state(cx);
    next.paused = paused;
    if let Some(entity) = host(cx) {
        next.listening = next.running && entity.read(cx).listening && !paused;
    }
    cx.set_global(next);
}

/// Speech-worker events that belong to the meeting.
pub fn is_meeting_event(event: &etalk::Event) -> bool {
    matches!(
        event,
        etalk::Event::MeetingSegment { .. }
            | etalk::Event::MeetingWake { .. }
            | etalk::Event::MeetingFlushNow { .. }
            | etalk::Event::MeetingListening { .. }
            | etalk::Event::MeetingStopped { .. }
    )
}

/// A meeting event from the worker.
pub fn on_worker_event(event: etalk::Event, cx: &mut App) {
    if let Some(entity) = host(cx) {
        entity.update(cx, |this, cx| this.on_worker(event, cx));
    }
}

/// The worker came up (`Ready`): a running meeting is handed to it again
/// (a new worker knows none). Called inside the speaker's update.
pub fn worker_ready(cx: &mut App) {
    if let Some(entity) = host(cx) {
        entity.update(cx, |this, cx| this.hand_over(cx));
    }
}

/// The host's messages changed (`turnDone`).
pub(crate) fn on_messages(cx: &mut App) {
    if let Some(entity) = host(cx) {
        entity.update(cx, |this, cx| this.on_messages(cx));
    }
}

/// The signed-in account changed.
pub(crate) fn on_session(cx: &mut App) {
    if let Some(entity) = host(cx) {
        entity.update(cx, |this, cx| this.on_session(cx));
    }
}

/// A push-to-talk key-down during a meeting (`ptt`): flush now.
pub(crate) fn flush_now(cx: &mut App) {
    if let Some(entity) = host(cx) {
        entity.update(cx, |this, cx| this.step(FlushEvent::Ptt, None, cx));
    }
}

impl MeetingHost {
    /// The signed-in account changed: a sign-out or a switch deletes the
    /// local log (after the settings stop the meeting).
    fn on_session(&mut self, cx: &mut Context<Self>) {
        self.follow(cx);
        self.follow_account(crate::speak_replies::session_account(cx));
    }

    /// `now` is signed in (None = nobody): purge the log per [`purges_log`]
    /// and remember whose it is.
    fn follow_account(&mut self, now: Option<String>) {
        if let Some(log) = self.log.as_ref() {
            log.account(self.account.clone(), now.clone());
        }
        self.account = now;
    }

    /// The settings changed (or the speaker notified): start, re-hand or stop.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.client.is_none() {
            self.client = crate::speak_replies::client(cx);
        }
        let settings = crate::speak_replies::settings(cx);
        let mut wanted = wanted_for(&settings, &self.device_id, now_ms());
        // #EXP-2653: RESTART below needs the log's answer first.
        if !self.log_ready {
            wanted = None;
        }
        // RESTART: the sitting this IDE listened to before it was gone needs
        // a new consent: stop it and ask, never listen on.
        if wanted.as_ref().is_some_and(|wanted| {
            etalk::meeting::meeting_resume_asks(self.listened_before.as_deref(), Some(wanted.id.as_str()))
        }) {
            wanted = None;
            if !self.resume_asked {
                self.resume_asked = true;
                ::log::info!("[meeting] the IDE restarted during a meeting: stopped, asking for consent again");
                cx.defer(|cx| {
                    write(VoiceWrite::StopMeeting(Some(etalk::meeting::MeetingStopReason::Restart)), cx);
                    host::open(Surface::MeetingConsent, cx);
                });
            }
        }
        let current = self.running.as_ref().map(|running| running.wanted.clone());
        if wanted == current {
            return;
        }
        // AUTO-STOP: the running meeting is still the stored one, only too old.
        let auto_stopped = wanted.is_none()
            && current.as_ref().is_some_and(|current| settings.meeting_started_at.as_deref() == Some(current.id.as_str()))
            && settings.voice_device_id.as_deref() == Some(self.device_id.as_str());
        match (current, wanted) {
            (Some(old), Some(new)) if old.id == new.id => {
                // The same meeting with other apps, agent or language.
                if let Some(running) = self.running.as_mut() {
                    running.wanted = new;
                }
                self.hand_over(cx);
            }
            (current, wanted) => {
                if current.is_some() {
                    self.stop(cx);
                }
                if let Some(wanted) = wanted {
                    self.start(wanted, cx);
                }
            }
        }
        self.publish(&settings, cx);
        if auto_stopped {
            let hours = settings.auto_stop_hours();
            ::log::info!("[meeting] stopped after {hours} h (autoStop)");
            cx.defer(move |cx| {
                write(VoiceWrite::StopMeeting(Some(etalk::meeting::MeetingStopReason::AutoStop)), cx);
                host::notify(Notice::MeetingAutoStopped { hours }, cx);
            });
        }
    }

    fn start(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        let capability = etalk::apps::capability();
        self.listening = false;
        // RESTART: remembered before anything listens.
        if let Some(log) = self.log.as_ref() {
            log.listened(&wanted.id);
        }
        ::log::info!("[meeting] started on this device ({:?} desktop audio, {:?})", wanted.desktop_audio, capability);
        self.running = Some(Running {
            account: crate::speak_replies::session_account(cx),
            wanted,
            capability,
            started_ms: now_ms(),
            turns: 0,
            batcher: Batcher::default(),
            turn: None,
            generation: 0,
        });
        self.prune();
        self.hand_over(cx);
        self.tick_generation += 1;
        let generation = self.tick_generation;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK).await;
            let alive = this.update(cx, |this, cx| {
                if this.tick_generation != generation || this.running.is_none() {
                    return false;
                }
                this.step(FlushEvent::Tick, None, cx);
                // AUTO-STOP: the tick is the clock that ends a too-old meeting.
                let hours = crate::speak_replies::settings(cx).auto_stop_hours();
                if this.running.as_ref().is_some_and(|running| {
                    etalk::meeting::meeting_expired(Some(&running.wanted.id), now_ms(), hours)
                }) {
                    this.follow(cx);
                    return false;
                }
                if now_ms() - this.last_prune_ms >= PRUNE_EVERY_MS {
                    this.prune();
                }
                true
            });
            if !matches!(alive, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// Tell the worker which meeting to hold (again).
    fn hand_over(&mut self, cx: &mut Context<Self>) {
        let Some(running) = self.running.as_ref() else { return };
        let Some(client) = self.client.as_ref() else { return };
        let settings = crate::speak_replies::settings(cx);
        let agent = crate::voice_tray::agent_label(&settings, cx);
        // #EXP-1847: the voice agent's own phrase (the Assistant's) wins.
        let own = crate::host::wake_phrase_of(settings.agent_id.as_deref(), &settings.wake_phrase, cx);
        let settings = etalk::voice::VoiceSettings { wake_phrase: own, ..settings };
        let phrase = etalk::voice::wake_phrase(&settings, agent.as_deref()).unwrap_or_default();
        let wanted = &running.wanted;
        client.meeting(
            wanted.id.clone(),
            wanted.language.clone(),
            phrase,
            MEETING.copy.you.clone(),
            selection_of(wanted.desktop_audio, &wanted.app_ids),
            running.capability,
        );
        if self.paused {
            client.meeting_pause(wanted.id.clone(), true);
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(running) = self.running.take() else { return };
        self.listening = false;
        let drain = stop_drains(running.account.as_deref(), crate::speak_replies::session_account(cx).as_deref());
        if let Some(client) = self.client.as_ref() {
            client.meeting_stop(running.wanted.id.clone(), drain);
        }
        self.tick_generation += 1;
        let elapsed = now_ms() - running.started_ms;
        ::log::info!(
            "[meeting] turns/h {:.1} ({} turn(s) in {} min; {} segment(s) never sent)",
            turns_per_hour(running.turns, elapsed),
            running.turns,
            elapsed / 60_000,
            running.batcher.segments.len()
        );
        // An older stop still draining sends its batch now.
        self.finish_stop(None, cx);
        if drain {
            let id = running.wanted.id.clone();
            self.stopping = Some(Stopping { id: id.clone(), agent_id: running.wanted.agent_id.clone(), batcher: running.batcher });
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DRAIN_TIMEOUT).await;
                let _ = this.update(cx, |this, cx| this.finish_stop(Some(&id), cx));
            })
            .detach();
        }
        // The pause belongs to the meeting (screen memory resumes too).
        if self.paused {
            self.paused = false;
            epilot_screen::set_hotkey_paused(false);
        }
        cx.notify();
    }

    /// The draining stop `id` (None = whichever) is over: everything it
    /// queued goes out as ONE final batch, past the in-flight slot; a
    /// failure leaves it in the local log only.
    fn finish_stop(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        let Some((jobs, count)) = self.final_batch(id, cx) else { return };
        cx.background_executor().spawn(async move { send_final(jobs, count) }).detach();
    }

    /// The draining stop `id`'s (None = whichever) final batch, ready to go;
    /// the stop is over.
    fn final_batch(&mut self, id: Option<&str>, cx: &App) -> Option<FinalBatch> {
        if !self.stopping.as_ref().is_some_and(|stopping| id.is_none_or(|id| stopping.id == id)) {
            return None;
        }
        let mut stopping = self.stopping.take()?;
        let batch = stopping.batcher.take_all();
        if batch.is_empty() {
            return None;
        }
        let count = batch.len();
        let inputs: Vec<_> =
            stopping.batcher.form(batch, Vec::new()).iter().filter_map(|part| part_input(&stopping.agent_id, part, cx)).collect();
        if inputs.is_empty() {
            return None;
        }
        let Some(jobs) = jobs(inputs, cx) else {
            ::log::warn!("[meeting] the final batch was not sent (signed out); {count} segment(s) stay in the local log");
            return None;
        };
        Some((jobs, count))
    }

    /// The Global the tray and Settings read.
    fn publish(&self, settings: &VoiceSettings, cx: &mut Context<Self>) {
        let who = self
            .running
            .as_ref()
            .map(|running| etalk::meeting::who(settings.desktop_audio, &settings.desktop_audio_apps, capability_of(running.capability)))
            .unwrap_or_default();
        let running = self.running.is_some();
        let next = MeetingState { running, paused: self.paused && running, listening: running && self.listening && !self.paused, who };
        if cx.try_global::<MeetingState>() != Some(&next) {
            cx.set_global(next);
            cx.refresh_windows();
        }
    }

    fn prune(&mut self) {
        let now = now_ms();
        self.last_prune_ms = now;
        if let Some(log) = self.log.as_ref() {
            log.prune(now);
        }
    }

    fn on_worker(&mut self, event: etalk::Event, cx: &mut Context<Self>) {
        let ours = |id: &str, running: &Option<Running>| running.as_ref().is_some_and(|running| running.wanted.id == id);
        let stopping = |id: &str, stopping: &Option<Stopping>| stopping.as_ref().is_some_and(|stopping| stopping.id == id);
        match event {
            // A draining stop's last segments: logged and into the final batch.
            etalk::Event::MeetingSegment { id, channel, label, text, start_ms, end_ms, words } if stopping(&id, &self.stopping) => {
                self.log_segment(&id, &channel, &label, &text, start_ms, end_ms, &words);
                if let Some(stopping) = self.stopping.as_mut() {
                    stopping.batcher.segments.push(MeetingSegment { channel, label, text, start_ms });
                }
            }
            etalk::Event::MeetingStopped { id } => self.finish_stop(Some(&id), cx),
            etalk::Event::MeetingSegment { id, channel, label, text, start_ms, end_ms, words } if ours(&id, &self.running) => {
                self.log_segment(&id, &channel, &label, &text, start_ms, end_ms, &words);
                let segment = MeetingSegment { channel, label, text, start_ms };
                self.step(FlushEvent::Segment, Some(segment), cx);
            }
            etalk::Event::MeetingWake { id } if ours(&id, &self.running) => self.step(FlushEvent::Wake, None, cx),
            etalk::Event::MeetingFlushNow { id } if ours(&id, &self.running) => self.step(FlushEvent::Ptt, None, cx),
            etalk::Event::MeetingListening { id, listening, reason } if ours(&id, &self.running) => {
                self.listening = listening;
                self.publish(&crate::speak_replies::settings(cx), cx);
                if listening {
                    ::log::info!("[meeting] listening");
                } else if let Some(reason) = reason {
                    ::log::info!("[meeting] not listening ({reason:?}); the worker retries");
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn log_segment(&self, id: &str, channel: &str, label: &str, text: &str, start_ms: i64, end_ms: i64, words: &[etalk::MeetingWord]) {
        let Some(log) = self.log.as_ref() else { return };
        let row = LoggedSegment {
            meeting_id: id.to_string(),
            channel: channel.to_string(),
            label: label.to_string(),
            start_ms,
            end_ms,
            text: text.to_string(),
            words: serde_json::to_string(words).unwrap_or_else(|_| "[]".into()),
        };
        log.insert(row);
    }

    /// One flush event now; a due batch goes out.
    fn step(&mut self, event: FlushEvent, segment: Option<MeetingSegment>, cx: &mut Context<Self>) {
        let now = now_ms();
        let Some(running) = self.running.as_mut() else { return };
        let before = running.batcher.state.in_flight_since;
        let stepped = running.batcher.step(event, now, segment);
        let dropped = running.batcher.cap();
        if dropped > 0 {
            ::log::warn!("[meeting] {dropped} queued segment(s) dropped from memory (over {}); the local log keeps them", MEETING.flush.max_queued);
        }
        let Some((batch, ats)) = stepped else {
            // A turn that timed out (or finished) is no longer waited for.
            if before.is_some() && running.batcher.state.in_flight_since.is_none() {
                running.turn = None;
            }
            return;
        };
        if batch.is_empty() {
            return;
        }
        self.send(batch, ats, cx);
    }

    fn send(&mut self, batch: Vec<MeetingSegment>, ats: Vec<i64>, cx: &mut Context<Self>) {
        let now = now_ms();
        let signed_in = crate::speak_replies::session_account(cx);
        let Some(running) = self.running.as_mut() else { return };
        running.turn = None;
        running.generation += 1;
        let generation = running.generation;
        let parts = running.batcher.form(batch, ats);
        let count: usize = parts.iter().map(|part| part.segments.len()).sum();
        // Only the account that started the meeting sends (a switch mid-meeting
        // never posts its transcript into another account).
        if !stop_drains(running.account.as_deref(), signed_in.as_deref()) {
            ::log::warn!("[meeting] another account is signed in; {count} segment(s) stay in the local log only");
            running.batcher.refused();
            return;
        }
        let agent_id = running.wanted.agent_id.clone();
        let meeting_id = running.wanted.id.clone();
        let (parts, inputs): (Vec<Part>, Vec<_>) =
            parts.into_iter().filter_map(|part| part_input(&agent_id, &part, cx).map(|input| (part, input))).unzip();
        let Some(running) = self.running.as_mut() else { return };
        if inputs.is_empty() {
            running.batcher.refused();
            return;
        }
        let Some(jobs) = jobs(inputs, cx) else {
            ::log::warn!("[meeting] not signed in; {count} segment(s) wait");
            running.batcher.requeue(parts, now);
            return;
        };
        cx.spawn(async move |this, cx| {
            // One message per split part, in order; the turn waits for the
            // reply after the LAST one.
            let (sent, result) = cx
                .background_executor()
                .spawn(async move {
                    let mut sent = 0;
                    let mut last = None;
                    for job in jobs {
                        match job() {
                            Ok(output) => {
                                sent += 1;
                                last = Some(output);
                            }
                            Err(err) => return (sent, Err(err)),
                        }
                    }
                    (sent, last.ok_or_else(|| SendError { message: "nothing to send".into(), refused: false, unstorable: false }))
                })
                .await;
            let _ = this.update(cx, |this, _| this.answered(&meeting_id, generation, parts, sent, result));
        })
        .detach();
    }

    /// A send's answer: `sent` of `parts` landed. A failed batch's unsent
    /// parts go back to the queue (a 4xx drops them), also when a newer
    /// send went out meanwhile: into the running meeting, or the stop
    /// draining it; otherwise they stay in the local log only.
    fn answered(
        &mut self,
        meeting_id: &str,
        generation: u64,
        parts: Vec<Part>,
        sent: usize,
        result: Result<Sent, SendError>,
    ) {
        let now = now_ms();
        let unsent: Vec<Part> = parts.into_iter().skip(sent).collect();
        let count: usize = unsent.iter().map(|part| part.segments.len()).sum();
        let current = self.running.as_mut().filter(|running| running.generation == generation && running.wanted.id == meeting_id);
        if let Some(running) = current {
            match result {
                Ok(output) => {
                    running.turns += 1;
                    running.batcher.sent();
                    running.turn = Some(Turn { session_id: output.session_id, message_id: output.message_id });
                }
                Err(err) if refused(&err) => {
                    ::log::warn!("[meeting] the server refused the batch ({err}); {count} segment(s) dropped (the local log keeps them)");
                    running.batcher.refused();
                }
                Err(err) => {
                    // Parts that landed are never resent; the rest waits.
                    ::log::warn!("[meeting] the turn was not sent ({err}; {sent} part(s) landed); {count} segment(s) wait");
                    running.batcher.requeue(unsent, now);
                }
            }
            return;
        }
        let Err(err) = result else { return };
        if refused(&err) {
            ::log::warn!("[meeting] the server refused an earlier batch ({err}); {count} segment(s) dropped (the local log keeps them)");
        } else if let Some(running) = self.running.as_mut().filter(|running| running.wanted.id == meeting_id) {
            ::log::warn!("[meeting] an earlier turn was not sent ({err}); {count} segment(s) wait");
            running.batcher.restore(unsent);
        } else if let Some(stopping) = self.stopping.as_mut().filter(|stopping| stopping.id == meeting_id) {
            ::log::warn!("[meeting] an earlier turn was not sent ({err}); {count} segment(s) join the final batch");
            stopping.batcher.restore(unsent);
        } else if count > 0 {
            ::log::warn!("[meeting] an earlier turn was not sent ({err}); {count} segment(s) stay in the local log only");
        }
    }

    /// `turnDone`: the agent's reply row after the turn's own message
    /// landed in the conversation (push to talk's rule).
    fn on_messages(&mut self, cx: &mut Context<Self>) {
        let Some(turn) = self.running.as_ref().and_then(|running| running.turn.clone()) else { return };
        let Some(host) = host::host(cx) else { return };
        // One pass: the turn's own row's instant, and the agent's replies in
        // the conversation (any after it is `turnDone`).
        let mut sent_at = None;
        let mut replies: Vec<i64> = Vec::new();
        // #PERF-9: the conversation's rows only (was every message held).
        host.session_messages(&turn.session_id, cx, &mut |row| {
            let message = &row.message;
            if turn.message_id.as_deref() == Some(row.id) && sent_at.is_none() {
                sent_at = Some(message.created_at.and_then(etalk::voice::parse_instant));
            }
            let reply = message.session_id.unwrap_or("") == turn.session_id
                && message.author_kind == Some("agent")
                && message.author_session_id.is_none()
                && message.body.is_some_and(|body| !body.trim().is_empty());
            if let Some(at) = message.created_at.and_then(etalk::voice::parse_instant).filter(|_| reply) {
                replies.push(at);
            }
        });
        let Some(Some(sent_at)) = sent_at else { return };
        let replied = replies.into_iter().any(|at| at > sent_at);
        if replied {
            if let Some(running) = self.running.as_mut() {
                running.turn = None;
            }
            self.step(FlushEvent::TurnDone, None, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use etalk::meeting::AudioApp;

    /// #EXP-1938: the pause chord typed by an agent (computer use holds the
    /// person's input) toggles nothing; the person's own press does.
    #[gpui::test]
    async fn an_agents_keystroke_never_toggles_pause(cx: &mut gpui::TestAppContext) {
        let rig = crate::test_support::Rig::install(crate::test_support::settings(), cx);
        rig.hold_input(true);
        cx.update(pause_key);
        assert!(!cx.update(|cx| state(cx).paused));
        rig.hold_input(false);
        cx.update(pause_key);
        assert!(cx.update(|cx| state(cx).paused));
        cx.update(pause_key);
        assert!(!cx.update(|cx| state(cx).paused));
    }

    fn settings() -> VoiceSettings {
        VoiceSettings {
            voice_device_id: Some("mint".into()),
            agent_id: Some("a1".into()),
            meeting_started_at: Some("2026-10-28T09:00:00Z".into()),
            desktop_audio: DesktopAudio::Include,
            desktop_audio_apps: vec![AudioApp { id: "us.zoom.xos".into(), name: "Zoom".into() }],
            language: "de".into(),
            ..Default::default()
        }
    }

    /// An hour after `settings()`'s meeting started.
    const NOW: i64 = 1_793_181_600_000;

    #[test]
    fn a_meeting_runs_only_on_the_voice_device_while_started() {
        let wanted = wanted_for(&settings(), "mint", NOW).expect("this device holds it");
        assert_eq!(wanted.id, "2026-10-28T09:00:00Z");
        assert_eq!((wanted.agent_id.as_str(), wanted.language.as_str()), ("a1", "de"));
        assert_eq!(selection_of(wanted.desktop_audio, &wanted.app_ids), etalk::MeetingApps::Include(vec!["us.zoom.xos".into()]));
        assert_eq!(wanted_for(&settings(), "laptop", NOW), None, "another device");
        assert_eq!(wanted_for(&VoiceSettings { meeting_started_at: None, ..settings() }, "mint", NOW), None, "stopped");
        assert_eq!(wanted_for(&VoiceSettings { meeting_started_at: Some(String::new()), ..settings() }, "mint", NOW), None);
        assert_eq!(wanted_for(&VoiceSettings { agent_id: None, ..settings() }, "mint", NOW), None, "clearOnNone");
        assert_eq!(wanted_for(&VoiceSettings::default(), "mint", NOW), None, "signed out: the defaults");
        // AUTO-STOP: four hours after its start the meeting is wanted nowhere.
        let after = MEETING.auto_stop.after_ms;
        assert!(wanted_for(&settings(), "mint", NOW - 3_600_000 + after - 1).is_some());
        assert_eq!(wanted_for(&settings(), "mint", NOW - 3_600_000 + after), None, "auto-stopped");
        // #FEED-163: the member's own hours (1 h: NOW is the edge).
        let one_hour = VoiceSettings { meeting_auto_stop_hours: 1, ..settings() };
        assert!(wanted_for(&one_hour, "mint", NOW - 1).is_some());
        assert_eq!(wanted_for(&one_hour, "mint", NOW), None, "auto-stopped after 1 h");
        let eight = VoiceSettings { meeting_auto_stop_hours: 8, ..settings() };
        assert!(wanted_for(&eight, "mint", NOW - 3_600_000 + after).is_some(), "8 h outlives the default");
        assert_eq!(selection_of(DesktopAudio::Off, &[]), etalk::MeetingApps::Off);
        assert_eq!(selection_of(DesktopAudio::Exclude, &["x".into()]), etalk::MeetingApps::Exclude(vec!["x".into()]));
    }

    fn segment(channel: &str, start_ms: i64) -> MeetingSegment {
        MeetingSegment { channel: channel.into(), label: channel.into(), text: format!("at {start_ms}"), start_ms }
    }

    #[test]
    fn segments_batch_through_flush_step_and_a_failed_send_requeues() {
        let flush = MEETING.flush;
        let mut batcher = Batcher::default();
        assert_eq!(batcher.step(FlushEvent::Segment, 0, Some(segment("you", 0))), None);
        assert_eq!(batcher.step(FlushEvent::Segment, 10, Some(segment("zoom", 5))), None);
        // A wake sends everything queued, coalesced.
        let (sent, ats) = batcher.step(FlushEvent::Wake, 20, None).expect("wake flushes");
        assert_eq!(sent, [segment("you", 0), segment("zoom", 5)]);
        assert_eq!(ats, [0, 10]);
        // In flight: the queue grows, a trigger waits for turnDone.
        assert_eq!(batcher.step(FlushEvent::Segment, 30, Some(segment("you", 30))), None);
        assert_eq!(batcher.step(FlushEvent::Ptt, 40, None), None);
        let (sent, ats) = batcher.step(FlushEvent::TurnDone, 50, None).expect("the waiting trigger fires");
        assert_eq!(sent, [segment("you", 30)]);
        // That send failed: back at the head, and the next tick past maxAge retries.
        let parts = batcher.form(sent, ats);
        batcher.requeue(parts, 50);
        assert_eq!(batcher.state.in_flight_since, None);
        assert_eq!(batcher.step(FlushEvent::Segment, 60, Some(segment("you", 60))), None);
        let (sent, ats) = batcher.step(FlushEvent::Tick, 30 + flush.max_age_ms, None).expect("the oldest is due");
        assert_eq!(sent, [segment("you", 30), segment("you", 60)]);
        assert_eq!(ats, [30, 60]);
        assert!(batcher.segments.is_empty() && batcher.state.queued.is_empty());
    }

    /// meeting.json FLUSH: a failed send waits `backoffMs` doubling up to
    /// `backoffMaxMs` before the next try; a success resets it.
    #[test]
    fn a_failed_send_backs_off_exponentially() {
        let flush = MEETING.flush;
        assert_eq!((backoff_ms(1), backoff_ms(2), backoff_ms(3)), (flush.backoff_ms, 2 * flush.backoff_ms, 4 * flush.backoff_ms));
        assert_eq!(backoff_ms(7), flush.backoff_max_ms, "1 s doubling caps at 60 s");
        assert_eq!(backoff_ms(200), flush.backoff_max_ms);

        let mut batcher = Batcher::default();
        batcher.step(FlushEvent::Segment, 0, Some(segment("you", 0)));
        let (sent, ats) = batcher.step(FlushEvent::Wake, 0, None).expect("sent");
        let parts = batcher.form(sent, ats);
        batcher.requeue(parts, 1_000);
        // Inside the wait: a trigger and new segments only queue.
        assert_eq!(batcher.step(FlushEvent::Wake, 1_500, None), None);
        assert_eq!(batcher.step(FlushEvent::Segment, 1_600, Some(segment("you", 1_600))), None);
        let (sent, ats) = batcher.step(FlushEvent::Tick, 1_000 + flush.backoff_ms, None).expect("the remembered trigger fires once the wait is over");
        assert_eq!(sent.len(), 2);
        // A second failure in a row waits twice as long.
        let parts = batcher.form(sent, ats);
        batcher.requeue(parts, 10_000);
        assert_eq!(batcher.retry_at, 10_000 + 2 * flush.backoff_ms);
        assert_eq!(batcher.step(FlushEvent::Ptt, 10_000 + 2 * flush.backoff_ms - 1, None), None);
        assert!(batcher.step(FlushEvent::Tick, 10_000 + 2 * flush.backoff_ms, None).is_some());
        batcher.sent();
        assert_eq!((batcher.failures, batcher.retry_at), (0, 0));
    }

    /// meeting.json FLUSH: a refusal (the host's, Exponential: 4xx) drops
    /// the batch, never requeued; a transport error or 5xx retries (the
    /// classification itself: `ui/src/talk_host.rs`).
    #[test]
    fn a_refused_batch_is_dropped() {
        assert!(refused(&SendError { message: "x".into(), refused: true, unstorable: false }));
        assert!(!refused(&SendError { message: "x".into(), refused: false, unstorable: false }));

        let mut batcher = Batcher::default();
        batcher.step(FlushEvent::Segment, 0, Some(segment("you", 0)));
        assert!(batcher.step(FlushEvent::Wake, 0, None).is_some());
        batcher.refused();
        assert!(batcher.segments.is_empty() && batcher.state == FlushState::default());
        // The next segment flows at once (no backoff after a refusal).
        batcher.step(FlushEvent::Segment, 10, Some(segment("you", 10)));
        assert!(batcher.step(FlushEvent::Wake, 10, None).is_some());
    }

    /// meeting.json FLUSH: at most `maxQueued` segments wait in memory, the
    /// oldest go first.
    #[test]
    fn the_in_memory_queue_is_capped() {
        let max = MEETING.flush.max_queued;
        let mut batcher = Batcher::default();
        batcher.step(FlushEvent::Segment, 0, Some(segment("you", 0)));
        assert!(batcher.step(FlushEvent::Wake, 0, None).is_some(), "a turn in flight: the rest only queues");
        for at in 1..=(max as i64 + 5) {
            batcher.step(FlushEvent::Segment, at, Some(segment("you", at)));
        }
        assert_eq!(batcher.cap(), 5);
        assert_eq!(batcher.segments.len(), max);
        assert_eq!(batcher.state.queued.len(), max);
        assert_eq!(batcher.segments[0], segment("you", 6), "the oldest went");
        assert_eq!(batcher.state.queued[0], 6);
        assert_eq!(batcher.cap(), 0);
    }

    #[test]
    fn a_sign_out_or_switch_purges_the_local_log() {
        let a = Some("acct-1");
        let b = Some("acct-2");
        assert!(purges_log(a, a, None), "signed out");
        assert!(purges_log(a, a, b), "another account");
        assert!(!purges_log(a, a, a));
        assert!(!purges_log(None, None, a), "a first sign-in deletes nothing");
        assert!(!purges_log(None, None, None));
        // F22: a start signed out, then another account than the log's.
        assert!(purges_log(a, None, b), "the log's account differs");
        assert!(!purges_log(a, None, a), "the log's own account signs in again");
        assert!(!purges_log(a, None, None), "a start signed out deletes nothing");
    }

    fn host_running(id: &str) -> MeetingHost {
        MeetingHost {
            device_id: "mint".into(),
            client: None,
            log: None,
            running: Some(Running {
                account: Some("acct-1".into()),
                wanted: Wanted { id: id.into(), agent_id: "a1".into(), language: "de".into(), desktop_audio: DesktopAudio::Off, app_ids: Vec::new() },
                capability: etalk::apps::Capability::None,
                started_ms: 0,
                turns: 0,
                batcher: Batcher::default(),
                turn: None,
                generation: 1,
            }),
            stopping: None,
            paused: false,
            listening: false,
            last_prune_ms: 0,
            tick_generation: 0,
            account: None,
            listened_before: None,
            log_ready: true,
            resume_asked: false,
        }
    }

    /// #EXP-2653: the local log's writes (a segment, a sign-out's purge
    /// and VACUUM) never wait on the disk on the UI thread: here another
    /// connection holds the file's write lock for 1.5 s (a slow disk, a
    /// checkpoint), and every call still returns at once; the writes land
    /// once the lock goes.
    #[test]
    fn the_local_log_never_waits_on_the_disk() {
        let dir = std::env::temp_dir().join(format!("meeting-log-off-main-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (writer, ready) = LogWriter::spawn(dir.clone());
        assert_eq!(ready.recv_timeout(Duration::from_secs(10)).unwrap(), None);
        let mut host = host_running("2026-10-28T09:00:00.000Z");
        host.log = Some(writer);
        host.account = Some("acct-1".into());
        host.log.as_ref().unwrap().account(None, Some("acct-1".into()));
        host.log_segment("m1", "you", "You", "before", now_ms(), now_ms() + 1, &[]);
        assert!(host.log.as_ref().unwrap().flush(Duration::from_secs(10)));

        // Another connection holds the write lock for 1.5 s.
        let hold = |dir: &std::path::Path| {
            let (locked, holding) = std::sync::mpsc::channel();
            let file = dir.join(log::FILE);
            let holder = std::thread::spawn(move || {
                let conn = rusqlite::Connection::open(file).unwrap();
                conn.execute_batch("BEGIN EXCLUSIVE").unwrap();
                locked.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(1500));
                conn.execute_batch("COMMIT").unwrap();
            });
            holding.recv().unwrap();
            holder
        };
        let texts = |dir: &std::path::Path| log::SegmentLog::open(dir).unwrap().all().into_iter().map(|row| row.text).collect::<Vec<_>>();

        let holder = hold(&dir);
        let started = std::time::Instant::now();
        host.log_segment("m1", "you", "You", "during", now_ms() + 2, now_ms() + 3, &[]);
        host.prune();
        let waited = started.elapsed();
        assert!(waited < Duration::from_millis(100), "a segment waited {waited:?} on the UI thread");
        assert!(host.log.as_ref().unwrap().flush(Duration::from_secs(10)));
        holder.join().unwrap();
        assert_eq!(texts(&dir), ["before", "during"]);

        // A sign-out's purge (DELETE, checkpoint, VACUUM).
        let holder = hold(&dir);
        let started = std::time::Instant::now();
        host.follow_account(None);
        let waited = started.elapsed();
        assert!(waited < Duration::from_millis(100), "a sign-out waited {waited:?} on the UI thread");
        assert!(host.log.as_ref().unwrap().flush(Duration::from_secs(10)));
        holder.join().unwrap();
        assert!(texts(&dir).is_empty(), "signed out: purged");
        assert_eq!(log::SegmentLog::open(&dir).unwrap().account().unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Segments too long to share a message: one part each.
    fn long(start_ms: i64) -> MeetingSegment {
        MeetingSegment { channel: "you".into(), label: "You".into(), text: "x".repeat(MEETING.flush.max_message_chars / 2 + 10), start_ms }
    }

    /// A send answered `status` (Exponential's refusal rule: a 4xx other
    /// than 401, 408, 429).
    fn http(status: u16) -> Result<Sent, SendError> {
        Err(SendError { message: format!("HTTP {status}: x"), refused: (400..500).contains(&status) && !matches!(status, 401 | 408 | 429), unstorable: false })
    }

    #[test]
    fn the_split_keeps_which_segments_make_each_message() {
        let segments = vec![segment("zoom", 20), long(10), segment("you", 0), long(30)];
        let parts = split_parts(segments.clone(), vec![1, 2, 3, 4]);
        let texts: Vec<String> = parts.iter().map(|part| part.text.clone()).collect();
        assert_eq!(texts, meeting_messages(&segments, MEETING.flush.max_message_chars), "the domain's split, exactly");
        assert_eq!(parts.iter().map(|part| part.segments.len()).sum::<usize>(), 4);
        assert_eq!(parts[0].segments[0], segment("you", 0), "in the domain's order");
        assert_eq!(parts[0].ats[0], 3);
        let ids: std::collections::HashSet<_> = parts.iter().map(|part| part.id.clone()).collect();
        assert_eq!(ids.len(), parts.len(), "one id per part");
    }

    /// F18 + F21: part 1 of 3 landed, part 2 failed (5xx): parts 2 and 3
    /// wait, and the retry sends them with the same ids; a 4xx drops them.
    #[test]
    fn a_split_batch_that_failed_midway_requeues_only_the_unsent_parts() {
        let mut host = host_running("m1");
        let batcher = &mut host.running.as_mut().unwrap().batcher;
        for at in 0..2 {
            assert_eq!(batcher.step(FlushEvent::Segment, at, Some(long(at))), None);
        }
        let (sent, ats) = batcher.step(FlushEvent::Segment, 2, Some(long(2))).expect("maxSegments sends");
        let parts = batcher.form(sent, ats);
        assert_eq!(parts.len(), 3);
        let ids: Vec<String> = parts.iter().map(|part| part.id.clone()).collect();
        host.answered("m1", 1, parts.clone(), 1, http(503));
        let batcher = &mut host.running.as_mut().unwrap().batcher;
        assert_eq!(batcher.segments, [long(1), long(2)], "the unsent parts wait");
        assert_eq!((batcher.state.queued.clone(), batcher.failures), (vec![1, 2], 1));
        let later = batcher.retry_at;
        let (sent, ats) = batcher.step(FlushEvent::Wake, later, None).expect("the retry");
        let retried = batcher.form(sent, ats);
        assert_eq!(retried.iter().map(|part| part.id.clone()).collect::<Vec<_>>(), ids[1..], "the same clientMessageIds");
        assert_eq!(retried, parts[1..]);
        // That retry is refused: dropped.
        host.answered("m1", 1, retried, 0, http(413));
        assert!(host.running.as_ref().unwrap().batcher.segments.is_empty());
    }

    /// F19: a send answered after a newer one went out still puts its
    /// failed batch back; after the stop, into the stop's final batch.
    #[test]
    fn a_stale_failed_send_is_not_lost() {
        let mut host = host_running("m1");
        let part = split_parts(vec![segment("you", 0)], vec![0]);
        host.running.as_mut().unwrap().generation = 2;
        host.answered("m1", 1, part.clone(), 0, http(503));
        let batcher = &host.running.as_ref().unwrap().batcher;
        assert_eq!(batcher.segments, [segment("you", 0)]);
        assert_eq!((batcher.failures, batcher.retry_at), (0, 0), "the newer send's backoff is untouched");
        assert_eq!(batcher.formed, [(1, part[0].id.clone())]);
        // A stale success is ignored.
        host.answered("m1", 1, part.clone(), 1, Ok(Sent::default()));
        assert_eq!(host.running.as_ref().unwrap().turns, 0);

        let running = host.running.take().unwrap();
        host.stopping = Some(Stopping { id: "m1".into(), agent_id: "a1".into(), batcher: Batcher::default() });
        host.answered("m1", 2, part.clone(), 0, http(500));
        let stopping = host.stopping.as_mut().unwrap();
        let last = stopping.batcher.take_all();
        assert_eq!(last, [segment("you", 0)], "into the final batch");
        assert_eq!(stopping.batcher.form(last, Vec::new())[0].id, part[0].id);
        // Another meeting's answer never lands in this one.
        host.stopping = None;
        host.running = Some(Running { batcher: Batcher::default(), ..running });
        host.running.as_mut().unwrap().wanted.id = "m2".into();
        host.answered("m1", 2, part, 0, http(500));
        assert!(host.running.as_ref().unwrap().batcher.segments.is_empty());
    }

    /// meeting.json FLUSH: a stop sends everything still queued as ONE
    /// final batch, the in-flight slot ignored; a sign-out sends nothing.
    #[test]
    fn a_stop_sends_everything_queued_past_the_turn_in_flight() {
        let mut batcher = Batcher::default();
        batcher.step(FlushEvent::Segment, 0, Some(segment("you", 0)));
        let (sent, _) = batcher.step(FlushEvent::Wake, 10, None).expect("a turn goes out");
        assert_eq!(sent.len(), 1);
        // In flight: the next segments only queue.
        assert_eq!(batcher.step(FlushEvent::Segment, 20, Some(segment("zoom", 15))), None);
        assert_eq!(batcher.step(FlushEvent::Wake, 30, None), None);
        let mut stopping = Stopping { id: "m1".into(), agent_id: "a1".into(), batcher };
        // The worker's drained segment joins the final batch.
        stopping.batcher.segments.push(segment("you", 25));
        let last = stopping.batcher.take_all();
        assert_eq!(last, [segment("zoom", 15), segment("you", 25)], "one batch, everything");
        assert!(stopping.batcher.take_all().is_empty() && stopping.batcher.state == FlushState::default());
        let message = etalk::meeting::meeting_message(&last);
        assert!(message.contains("zoom: at 15") && message.contains("you: at 25"), "{message}");

        assert!(stop_drains(Some("acct-1"), Some("acct-1")), "a stop by the settings drains");
        assert!(!stop_drains(Some("acct-1"), None), "signed out: nothing more is sent");
        assert!(!stop_drains(Some("acct-1"), Some("acct-2")), "another account: nothing more is sent");
        assert!(!stop_drains(None, None));
    }

    #[test]
    fn turns_per_hour_reads_the_meeting_hour() {
        assert_eq!(turns_per_hour(6, 3_600_000), 6.0);
        assert_eq!(turns_per_hour(3, 1_800_000), 6.0);
        assert_eq!(turns_per_hour(3, 0), 0.0);
    }

    #[test]
    fn capability_maps_to_the_domain() {
        assert_eq!(capability_of(etalk::apps::Capability::PerApp), DesktopAudioCapability::PerApp);
        assert_eq!(capability_of(etalk::apps::Capability::System), DesktopAudioCapability::System);
        assert_eq!(capability_of(etalk::apps::Capability::None), DesktopAudioCapability::None);
    }
}
