use super::*;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn push(&self, line: String) {
        self.0.lock().unwrap().push(line);
    }
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

struct FakeSpeech(Log);

impl Speech for FakeSpeech {
    fn prepare(&self, voice: etalk::VoiceChoice) {
        self.0.push(format!("prepare {}", voice.language));
    }
    fn call(&self, id: &str, language: &str) {
        self.0.push(format!("call {id} {language}"));
    }
    fn call_turn(&self, id: &str, language: &str, phrase: &str) {
        self.0.push(format!("turn {id} {language} {phrase}"));
    }
    fn call_audio(&self, id: &str, pcm: &[i16]) {
        self.0.push(format!("audio {id} {}", pcm.len()));
    }
    fn call_lost(&self, id: &str, ms: u32) {
        self.0.push(format!("lost {id} {ms}"));
    }
    fn call_mute(&self, id: &str, muted: bool) {
        self.0.push(format!("mute {id} {muted}"));
    }
    fn speak(&self, id: &str, text: &str) {
        self.0.push(format!("speak {id} {text}"));
    }
    fn stop(&self) {
        self.0.push("stop".into());
    }
    fn hangup(&self, id: &str) {
        self.0.push(format!("hangup {id}"));
    }
    fn shutdown(&self) {
        self.0.push("shutdown".into());
    }
    fn free(&self) -> bool {
        self.0.push("free".into());
        true
    }
    fn retry(&self) {
        self.0.push("retry".into());
    }
}

struct FakeLink(Log);

impl Link for FakeLink {
    fn send_event(&self, event: serde_json::Value) {
        self.0.push(format!("event {event}"));
    }
    fn send_speech(&self, pcm: Vec<i16>, rate: u32) {
        self.0.push(format!("speech {} {rate}", pcm.len()));
    }
    fn flush(&self) {
        self.0.push("flush".into());
    }
    fn end(&self) {
        self.0.push("end".into());
    }
}

struct FakeNet {
    log: Log,
    /// The store reads (`messages`).
    reads: Log,
    rows: Arc<Mutex<Vec<domain::rows::MessageRow>>>,
    working: Arc<AtomicBool>,
}

impl Net for FakeNet {
    fn answer(&self, call_id: String, agent_id: String) {
        self.log.push(format!("answer {call_id} {agent_id}"));
    }
    fn answer_turn(&self, call_id: String, agent_id: String) {
        self.log.push(format!("answer-turn {call_id} {agent_id}"));
    }
    fn send(&self, call_id: String, _agent: HostedAgent, root: Option<String>, session: Option<String>, text: String, key: Option<String>) {
        let key = key.map(|key| format!(" ({key})")).unwrap_or_default();
        self.log.push(format!("send {call_id} {} {text}{key}", session.or(root).unwrap_or_default()));
    }
    fn ask_call_session(&self, call_id: String, agent_id: String) {
        self.log.push(format!("session {call_id} {agent_id}"));
    }
    fn call_ended(&self, session: String, _: Option<HostReport>) {
        self.log.push(format!("ended {session}"));
    }
    fn messages(&self, root: &str, since: Option<&str>) -> Vec<domain::rows::MessageRow> {
        self.reads.push(format!("messages {root} {}", since.unwrap_or("all")));
        let rows = self.rows.lock().unwrap().clone();
        rows.into_iter().filter(|row| since.is_none_or(|since| row.created_at.as_deref().is_some_and(|at| at >= since))).collect()
    }
    fn working(&self, _: &str) -> Option<bool> {
        Some(self.working.load(Ordering::SeqCst))
    }
}

fn agent() -> HostedAgent {
    HostedAgent { id: "agent-1".into(), team_id: "team-1".into() }
}

fn row(id: &str, author: &str, body: &str, at: &str) -> domain::rows::MessageRow {
    serde_json::from_value(serde_json::json!({
        "id": id, "session_id": "root-1", "root_id": "root-1", "author_kind": author, "body": body, "created_at": at,
    }))
    .unwrap()
}

struct Rig {
    host: Host,
    speech: Log,
    net: Log,
    link: Log,
    rows: Arc<Mutex<Vec<domain::rows::MessageRow>>>,
    reads: Log,
    working: Arc<AtomicBool>,
    now: Instant,
}

impl Rig {
    fn new() -> Self {
        let (speech, net, link) = (Log::default(), Log::default(), Log::default());
        let rows = Arc::new(Mutex::new(Vec::new()));
        let now = Instant::now();
        let reads = Log::default();
        let working = Arc::new(AtomicBool::new(false));
        let host = Host::new(Box::new(FakeSpeech(speech.clone())), Box::new(FakeNet { log: net.clone(), reads: reads.clone(), rows: Arc::clone(&rows), working: Arc::clone(&working) }), now);
        Rig { host, speech, net, link, rows, reads, working, now }
    }

    fn handle(&mut self, input: Input) {
        self.host.handle(input, self.now);
    }

    fn advance(&mut self, by: Duration) {
        self.now += by;
        self.host.tick(self.now);
    }

    /// Hosting, probed and ready (the GPU speaks), the worker exited.
    fn ready() -> Self {
        let mut rig = Rig::new();
        rig.handle(Input::Agents(vec![agent()]));
        rig.handle(Input::Worker(etalk::Event::Voices { voices: vec!["en".into(), "de".into()] }));
        assert_eq!(rig.speech.take(), ["prepare en", "call probe en"], "a voice: the recognizer loads too");
        rig.handle(Input::Worker(etalk::Event::CallListening { id: "probe".into() }));
        assert_eq!(rig.speech.take(), ["hangup probe", "shutdown"]);
        rig
    }

    fn answered(&mut self) {
        self.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
        self.handle(Input::Answered(Answered {
            call_id: "c1".into(),
            agent: agent(),
            link: Box::new(FakeLink(self.link.clone())),
            voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
            root: Some("root-1".into()),
            session: None,
        }));
        // The caller is on the line: the worker's call starts.
        self.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    }

    /// #EXP-1961: a call with its own session `call-s`.
    fn answered_in_session(&mut self) {
        self.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
        self.handle(Input::Answered(Answered {
            call_id: "c1".into(),
            agent: agent(),
            link: Box::new(FakeLink(self.link.clone())),
            voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
            root: Some("root-1".into()),
            session: Some("call-s".into()),
        }));
        // The caller is on the line: the worker's call starts.
        self.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    }
}

/// #EXP-1941: the worker warms up at the answer, but its CALL starts at
/// `Ready`: a warm worker's `ready` never leaves before the caller's
/// first frame opened, and the caller still gets it.
#[test]
fn the_workers_call_starts_when_the_caller_is_on_the_line() {
    let mut rig = Rig::ready();
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Answered(Answered {
        call_id: "c1".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: None,
        session: None,
    }));
    assert_eq!(rig.speech.take(), ["prepare de"], "the warm-up only");
    // A handshake longer than the ring: no `rang` is stepped into the void.
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    assert!(rig.link.take().is_empty(), "nothing leaves before the caller is on the line");
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    assert_eq!(rig.speech.take(), ["call call-1 de"], "once");
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    assert_eq!(rig.link.take(), [r#"event {"t":"ready"}"#]);
    // A sealed call's key source adopted the chat: the first utterance goes
    // into it (#EXP-1981: its call session is asked; none here).
    rig.handle(Input::Root { call_id: "c1".into(), root: "root-9".into() });
    assert_eq!(rig.reads.take(), ["messages root-9 all"], "its rows there now are history");
    rig.handle(Input::Session { call_id: "c1".into(), session: None });
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    assert_eq!(rig.link.take()[0], r#"event {"t":"rang"}"#, "the ring ends on the caller's clock");
    rig.handle(Input::Worker(etalk::Event::Finished { id: "call-1-greeting".into(), stopped: false }));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "hello".into() }));
    assert_eq!(rig.net.take(), ["answer c1 agent-1", "session c1 agent-1", "send c1 root-9 hello"]);
}

/// A sealed call (#EXP-1941): answered with no root and no session; its
/// key source adopts the chat before the host's hello.
fn answered_sealed(rig: &mut Rig) {
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Answered(Answered {
        call_id: "c1".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: None,
        session: None,
    }));
}

/// #EXP-1981: a sealed call gets its own call session (#EXP-1961) once
/// its key source adopted the root, as a clear call does at the answer:
/// `ready` waits for it and then for the agent's opening line, which is
/// said at the pickup; utterances go to the call session, sealed with
/// the chat's key, and the hang-up is told.
#[test]
fn a_sealed_call_gets_its_session_once_its_root_is_adopted() {
    let mut rig = Rig::ready();
    rig.rows.lock().unwrap().push(row("old", "agent", "Earlier reply.", "2020-01-01T00:00:00Z"));
    answered_sealed(&mut rig);
    assert_eq!(rig.net.take(), ["answer c1 agent-1"], "no session before the root is known");
    rig.handle(Input::Root { call_id: "c1".into(), root: "root-1".into() });
    assert_eq!(rig.net.take(), ["session c1 agent-1"], "asked as soon as the root is adopted");
    rig.handle(Input::Root { call_id: "c1".into(), root: "root-1".into() });
    assert!(rig.net.take().is_empty(), "asked once");
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.advance(Duration::from_millis(1000));
    assert!(rig.link.take().is_empty(), "ready waits for the session still asked");
    // The root's own rows meanwhile are not the call's.
    rig.rows.lock().unwrap().push(row("brief", "agent", "Waiting for the next message.", "2099-01-01T00:00:00Z"));
    rig.advance(REPLY_POLL);
    rig.reads.take();
    rig.handle(Input::Session { call_id: "c1".into(), session: Some("call-s".into()) });
    assert_eq!(rig.reads.take(), ["messages call-s all"], "its rows there now are history");
    rig.rows.lock().unwrap().push(call_row("o1", "Hallo Danny, der Build ist grün.", "2099-01-01T00:00:01Z"));
    rig.advance(REPLY_POLL);
    assert_eq!(rig.link.take(), [r#"event {"t":"ready"}"#], "the opening line is in: ready");
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    let spoken: Vec<String> = rig.speech.take().into_iter().filter(|line| line.starts_with("speak")).collect();
    assert_eq!(spoken, ["speak o1 Hallo Danny, der Build ist grün."], "the call's own opening, never the chat's row");
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"replyStarted","text":"Hallo Danny, der Build ist grün."}"#.to_string()), "{events:?}");
    rig.handle(Input::Worker(etalk::Event::Finished { id: "o1".into(), stopped: false }));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Danke".into() }));
    assert_eq!(rig.net.take(), ["send c1 call-s Danke"]);
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert_eq!(rig.net.take(), ["ended call-s"]);
}

/// #EXP-1981: the session is slow: the pickup could wait no longer
/// (`openingWaitMs`), so what the caller says meanwhile is held and sent
/// into the session once it answers (its replies are the ones read);
/// its late opening line is never played as the answer.
#[test]
fn words_said_while_the_session_is_asked_wait_for_it() {
    let mut rig = Rig::ready();
    answered_sealed(&mut rig);
    rig.handle(Input::Root { call_id: "c1".into(), root: "root-1".into() });
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.advance(Duration::from_millis(VOICE_CALL.call_session.opening_wait_ms));
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"ready"}"#.to_string()), "picked up silently: {events:?}");
    rig.net.take();
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Wie spät ist es?".into() }));
    assert!(rig.net.take().is_empty(), "held while the session is asked");
    rig.handle(Input::Session { call_id: "c1".into(), session: Some("call-s".into()) });
    assert_eq!(rig.net.take(), ["send c1 call-s Wie spät ist es?"]);
    rig.speech.take();
    rig.rows.lock().unwrap().push(call_row("r1", "Drei Uhr.", "2099-01-01T00:00:00Z"));
    rig.advance(REPLY_POLL);
    assert_eq!(rig.speech.take(), ["speak r1 Drei Uhr."], "the session's answer is spoken");
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert_eq!(rig.net.take(), ["ended call-s"]);
    // A call that ends while still asked sends what it held into the chat.
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Answered(Answered {
        call_id: "c2".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: None,
        session: None,
    }));
    rig.handle(Input::Root { call_id: "c2".into(), root: "root-1".into() });
    rig.handle(Input::Link { call_id: "c2".into(), event: steer::call_host::CallHostEvent::Ready });
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-2".into() }));
    rig.advance(Duration::from_millis(VOICE_CALL.call_session.opening_wait_ms));
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-2".into(), text: "Hallo?".into() }));
    rig.net.take();
    rig.handle(Input::Link { call_id: "c2".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert_eq!(rig.net.take(), ["send c2 root-1 Hallo?"], "never lost");
}

/// #EXP-1981: the session answered none (no room): a held `ready` goes
/// at once and the chat takes the call; a root adopted before the answer
/// was in still asks; a session that comes after the hang-up hears it.
#[test]
fn a_sealed_call_without_a_session_takes_the_chat() {
    let mut rig = Rig::ready();
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Root { call_id: "c1".into(), root: "root-1".into() });
    rig.handle(Input::Answered(Answered {
        call_id: "c1".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: None,
        session: None,
    }));
    assert_eq!(rig.net.take(), ["answer c1 agent-1", "session c1 agent-1"], "the early root is taken at the answer");
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    assert!(rig.link.take().is_empty(), "held while the session is asked");
    rig.handle(Input::Session { call_id: "c1".into(), session: None });
    assert_eq!(rig.link.take(), [r#"event {"t":"ready"}"#]);
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "hallo".into() }));
    assert_eq!(rig.net.take(), ["send c1 root-1 hallo"]);
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert!(rig.net.take().is_empty(), "no session to tell");
    // The next sealed call hangs up while its session is asked.
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Answered(Answered {
        call_id: "c2".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: None,
        session: None,
    }));
    rig.handle(Input::Root { call_id: "c2".into(), root: "root-1".into() });
    rig.handle(Input::Link { call_id: "c2".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert_eq!(rig.net.take(), ["answer c2 agent-1", "session c2 agent-1"]);
    rig.handle(Input::Session { call_id: "c2".into(), session: Some("s2".into()) });
    assert_eq!(rig.net.take(), ["ended s2"], "a session that answers after the hang-up hears it");
}

/// #EXP-1941: one ring in work at a time, and one call id once: a ring
/// whose id got its ticket in the last five minutes is dropped.
#[test]
fn a_ring_is_answered_one_at_a_time_and_a_call_id_once() {
    let mut rig = Rig::ready();
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    assert_eq!(rig.net.take(), ["answer c1 agent-1"], "the rings behind it are dropped");
    // The server refused it: the next ring is taken.
    rig.handle(Input::Unanswered { call_id: "c1".into() });
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    assert_eq!(rig.net.take(), ["answer c2 agent-1"]);
    rig.handle(Input::Unanswered { call_id: "c2".into() });
    // A call that was answered and ended: its id is not answered again.
    rig.answered();
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert!(rig.host.call.is_none());
    rig.net.take();
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    assert!(rig.net.take().is_empty(), "the relay rang a vouched id again");
    rig.advance(Duration::from_millis(etalk::call::CALL_ANSWERED_ONCE_MS));
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    assert_eq!(rig.net.take(), ["answer c1 agent-1"], "longer than an id lives");
}

struct FakeRing {
    log: Log,
    ticket: Result<bool, String>,
    runs_on: &'static str,
    /// #EXP-1982: the chat (Some(clear tree)); this host has a key holder.
    chat: Option<bool>,
    seals: bool,
}

impl Ring for FakeRing {
    fn device_id(&self) -> &str {
        "here"
    }
    fn ticket(&self, call_id: &str, agent_id: &str) -> Result<api::voice::CallTicket, String> {
        self.log.push(format!("ticket {call_id} {agent_id}"));
        self.ticket.clone().map(|seal| api::voice::CallTicket { url: "wss://relay".into(), seal })
    }
    fn agent(&self, agent_id: &str) -> Result<api::agents::Agent, String> {
        self.log.push("agent".into());
        Ok(serde_json::from_value(serde_json::json!({ "id": agent_id, "teamId": "team-1", "deviceId": self.runs_on })).unwrap())
    }
    fn voice(&self, _agent: &api::agents::Agent) -> etalk::VoiceChoice {
        self.log.push("voice".into());
        etalk::VoiceChoice::default()
    }
    fn chat(&self, _agent_id: &str) -> Result<Option<Chat>, String> {
        self.log.push("root".into());
        Ok(self.chat.map(|clear| Chat { root: "root-1".into(), clear }))
    }
    fn seals(&self) -> bool {
        self.seals
    }
    fn call_session(&self, _agent_id: &str, _call_id: &str) -> Option<String> {
        self.log.push("session".into());
        Some("call-s".into())
    }
    fn connect(&self, _call_id: &str, _agent_id: &str, ticket: api::voice::CallTicket) -> Box<dyn Link> {
        self.log.push(format!("connect seal={}", ticket.seal));
        Box::new(FakeLink(Log::default()))
    }
}

/// #EXP-1941: a ring gets its ticket BEFORE the agent, its voice or its
/// conversation are read; a ring the server refuses reads nothing more.
#[test]
fn a_ring_asks_for_its_ticket_first() {
    let ring = |ticket: Result<bool, String>, runs_on| FakeRing { log: Log::default(), ticket, runs_on, chat: Some(false), seals: true };
    let clear = ring(Ok(false), "here");
    let Ok(Answer::Call(answered)) = answer(&clear, "c1", "agent-1") else { panic!("a call") };
    assert_eq!(clear.log.take(), ["ticket c1 agent-1", "agent", "voice", "root", "session", "connect seal=false"]);
    assert_eq!(answered.root.as_deref(), Some("root-1"));
    // Told `seal`: the conversation is the key source's (it may create it).
    let sealed = ring(Ok(true), "here");
    let Ok(Answer::Call(answered)) = answer(&sealed, "c1", "agent-1") else { panic!("a call") };
    assert!(answered.root.is_none());
    assert_eq!(sealed.log.take(), ["ticket c1 agent-1", "agent", "voice", "connect seal=true"]);
    let refused = ring(Err("no ticket".into()), "here");
    assert!(answer(&refused, "c1", "agent-1").is_err());
    assert_eq!(refused.log.take(), ["ticket c1 agent-1"], "a forged ring costs one request");
    let elsewhere = ring(Ok(false), "elsewhere");
    assert!(answer(&elsewhere, "c1", "agent-1").is_err());
    assert_eq!(elsewhere.log.take(), ["ticket c1 agent-1", "agent"], "no socket for an agent that runs elsewhere");
}

/// #EXP-1982, #EXP-2120: a clear call on a host with no key holder could
/// store none of its words outside a clear tree (a keyed chat, a keyless
/// one, no chat yet): it is refused at the ring with `unavailable` (no
/// call session is started, nothing listens). A host with a holder
/// answers, and a sealed call keeps its own path (`no_key`).
#[test]
fn a_clear_call_without_a_key_holder_is_refused_outside_a_clear_tree() {
    let ring = |ticket: bool, chat, seals| FakeRing { log: Log::default(), ticket: Ok(ticket), runs_on: "here", chat, seals };
    for chat in [Some(false), None] {
        let holderless = ring(false, chat, false);
        let Ok(Answer::Refuse(refused)) = answer(&holderless, "c1", "agent-1") else { panic!("refused at the ring") };
        assert_eq!((refused.call_id.as_str(), refused.code), ("c1", "unavailable"));
        assert_eq!(holderless.log.take(), ["ticket c1 agent-1", "agent", "voice", "root", "connect seal=false"], "no call session for a refused call");
    }
    assert!(matches!(answer(&ring(false, Some(true), false), "c1", "agent-1"), Ok(Answer::Call(_))), "a clear tree takes plaintext");
    for chat in [Some(false), None] {
        assert!(matches!(answer(&ring(false, chat, true), "c1", "agent-1"), Ok(Answer::Call(_))), "a key holder seals");
        assert!(matches!(answer(&ring(true, chat, false), "c1", "agent-1"), Ok(Answer::Call(_))), "a sealed call keeps its own path");
    }
}

/// #EXP-1982: a refused ring never listens: once the caller is on the
/// line it gets `failed {unavailable}` (its toast "{device} couldn't get
/// its voice ready") and the hang-up; the next ring is answered. One the
/// caller never joins is hung up after the relay's ring.
#[test]
fn a_refused_ring_fails_unavailable_once_the_caller_is_on_the_line() {
    let mut rig = Rig::ready();
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    assert_eq!(rig.net.take(), ["answer c1 agent-1"]);
    rig.handle(Input::Refused(Refused { call_id: "c1".into(), link: Box::new(FakeLink(rig.link.clone())), code: "unavailable" }));
    assert!(rig.speech.take().is_empty(), "no voice warms up for it");
    assert!(rig.link.take().is_empty(), "nothing before the caller is on the line");
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    assert_eq!(rig.link.take(), [r#"event {"t":"failed","code":"unavailable"}"#, "end"]);
    assert!(rig.host.call.is_none());
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    assert!(rig.net.take().is_empty(), "its id got a ticket: a ring of it again is dropped");
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    assert_eq!(rig.net.take(), ["answer c2 agent-1"], "the next ring is answered");
    rig.handle(Input::Refused(Refused { call_id: "c2".into(), link: Box::new(FakeLink(rig.link.clone())), code: "unavailable" }));
    rig.advance(Duration::from_millis(VOICE_CALL.constants.ring_timeout_ms));
    assert_eq!(rig.link.take(), ["end"], "a caller that never joins: hung up after the ring");
}

/// #EXP-1982 (backstop), #EXP-2120: an utterance that could not be sealed
/// or was refused for good ends the call `dropped` instead of listening
/// on and swallowing every word.
#[test]
fn an_utterance_that_can_never_be_stored_ends_the_call() {
    let refusal = |status| api::ApiError::Http { status, message: "This chat is end-to-end encrypted: its messages must be encrypted too".into() };
    assert!(refused_for_good(&refusal(400)));
    assert!(!refused_for_good(&refusal(401)) && !refused_for_good(&refusal(429)), "retried, not refused");
    assert!(!refused_for_good(&api::ApiError::Transport { message: "offline".into(), offline: true }));
    let mut rig = Rig::ready();
    rig.answered();
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "hello".into() }));
    rig.link.take();
    rig.handle(Input::Unstored { call_id: "c1".into() });
    let events = rig.link.take();
    assert_eq!(events.first().map(String::as_str), Some(r#"event {"t":"failed","code":"dropped"}"#), "{events:?}");
    assert!(events.contains(&"end".to_string()));
    assert!(rig.host.call.is_none());
}

#[test]
fn the_speech_row_is_the_desktops() {
    assert_eq!(speech_row(false, &Download::Idle, Some(&["en".into()])), None, "no agent runs here: no row");
    assert_eq!(speech_row(true, &Download::Idle, None), None, "not probed yet");
    assert_eq!(speech_row(true, &Download::Running, None), Some(SpeechState::Downloading));
    assert_eq!(speech_row(true, &Download::Idle, Some(&[])), Some(SpeechState::NoGpu));
    assert_eq!(speech_row(true, &Download::Idle, Some(&["en".into()])), Some(SpeechState::Ready));
    assert_eq!(speech_row(true, &Download::Failed, None), Some(SpeechState::Failed));
    assert_eq!(speech_row(true, &Download::Unavailable, Some(&["en".into()])), Some(SpeechState::Failed));
}

#[test]
fn only_agents_that_run_here_are_hosted() {
    let agents: Vec<api::agents::Agent> = serde_json::from_value(serde_json::json!([
        { "id": "a", "teamId": "t", "deviceId": "here" },
        { "id": "b", "teamId": "t", "deviceId": "elsewhere" },
        { "id": "c", "teamId": "t" },
    ]))
    .unwrap();
    assert_eq!(hosted_of(&agents, "here"), vec![HostedAgent { id: "a".into(), team_id: "t".into() }]);
}

fn listed(value: serde_json::Value) -> Vec<api::agents::Agent> {
    serde_json::from_value(value).unwrap()
}

/// #EXP-2080 (after the Assistant move, #EXP-1984): the member's ONE
/// Assistant lives in their personal team, which is never synced and
/// which no team's `agents.list` names: it is asked for on its own, and
/// one bound to this device is hosted like any other agent.
#[test]
fn the_members_own_assistant_is_hosted_past_the_synced_teams() {
    let teams = vec!["t".to_string()];
    let list = |_: &str| Ok(listed(serde_json::json!([{ "id": "a", "teamId": "t", "deviceId": "here" }])));
    let assistant = || Ok(listed(serde_json::json!([{ "id": "z", "teamId": "personal", "deviceId": "here", "role": "assistant" }])).pop());
    assert_eq!(
        hosted_from(&teams, "here", list, assistant),
        Some(vec![
            HostedAgent { id: "a".into(), team_id: "t".into() },
            HostedAgent { id: "z".into(), team_id: "personal".into() },
        ])
    );
    // No synced team's agent runs here: the Assistant alone brings the voice up.
    let none = |_: &str| Ok(Vec::new());
    assert_eq!(hosted_from(&teams, "here", none, assistant), Some(vec![HostedAgent { id: "z".into(), team_id: "personal".into() }]));
}

/// Switch off (self-hosted): the Assistant is a row of a synced team's
/// list as well: one entry. One that runs elsewhere, or none: not hosted.
#[test]
fn the_assistant_is_one_entry_and_only_when_it_runs_here() {
    let teams = vec!["t".to_string(), "u".to_string()];
    let list = |team: &str| Ok(if team == "t" { listed(serde_json::json!([{ "id": "z", "teamId": "t", "deviceId": "here", "role": "assistant" }])) } else { Vec::new() });
    let same = || Ok(listed(serde_json::json!([{ "id": "z", "teamId": "t", "deviceId": "here", "role": "assistant" }])).pop());
    assert_eq!(hosted_from(&teams, "here", list, same), Some(vec![HostedAgent { id: "z".into(), team_id: "t".into() }]));
    let elsewhere = || Ok(listed(serde_json::json!([{ "id": "y", "teamId": "personal", "deviceId": "desktop" }])).pop());
    assert_eq!(hosted_from(&teams, "here", list, elsewhere), Some(vec![HostedAgent { id: "z".into(), team_id: "t".into() }]));
    assert_eq!(hosted_from(&teams, "here", list, || Ok(None)), Some(vec![HostedAgent { id: "z".into(), team_id: "t".into() }]));
}

/// #EXP-2080: no Assistant yet = nothing created, nothing hosted. The
/// daemon only READS (`voice.get`, then `agents.get` when one is named):
/// a member's first Assistant is created by a client of theirs, on a
/// desktop (NEW-99), never by a daemon's poll.
#[test]
fn no_assistant_yet_creates_nothing_and_hosts_nothing() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap_or(0);
            let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string();
            let body = if line.contains("/agents.list") {
                r#"{"result":{"data":{"agents":[]}}}"#
            } else if line.contains("/voice.get") {
                r#"{"result":{"data":{"voiceDeviceId":null,"agentId":null}}}"#
            } else {
                r#"{"result":{"data":{"agent":{"id":"made","teamId":"personal","deviceId":"here","role":"assistant"}}}}"#
            };
            log.lock().unwrap().push(line);
            let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    let trpc = api::TrpcClient::new(&base, Arc::new(api::StaticToken("tok".into())));
    assert_eq!(hosted_agents(&trpc, &["t".to_string()], "here"), Some(Vec::new()));
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(seen[0].starts_with("GET /api/trpc/agents.list?"), "{seen:?}");
    assert!(seen[1].starts_with("GET /api/trpc/voice.get"), "{seen:?}");
    assert!(seen.iter().all(|line| !line.starts_with("POST") && !line.contains("ensureAssistant")), "{seen:?}");
    // Pure: none named = the agent is never read.
    assert_eq!(own_assistant(|| Ok(None), |_| panic!("no agent is read")).unwrap(), None);
}

/// A read that did not reach the server leaves the last answer standing
/// (None), the Assistant's as a team's; a server that refuses the ask
/// (an older one) hosts the teams' agents as before.
#[test]
fn a_failed_assistant_read_never_drops_the_hosted_agents() {
    let teams = vec!["t".to_string()];
    let list = |_: &str| Ok(listed(serde_json::json!([{ "id": "a", "teamId": "t", "deviceId": "here" }])));
    let offline = || Err(api::ApiError::Transport { message: "down".into(), offline: true });
    assert_eq!(hosted_from(&teams, "here", list, offline), None);
    let signed_out = || Err(api::ApiError::Unauthorized);
    assert_eq!(hosted_from(&teams, "here", list, signed_out), None);
    let unreadable = || Err(api::ApiError::Decode("an older answer".into()));
    assert_eq!(hosted_from(&teams, "here", list, unreadable), Some(vec![HostedAgent { id: "a".into(), team_id: "t".into() }]));
    let refused = || Err(api::ApiError::Http { status: 404, message: "No procedure".into() });
    assert_eq!(hosted_from(&teams, "here", list, refused), Some(vec![HostedAgent { id: "a".into(), team_id: "t".into() }]));
}

/// The N95 case: no agent here = no worker, no row; an agent here and
/// no usable GPU = `missing` at once, the worker gone, rings unanswered.
#[test]
fn a_server_without_a_gpu_reports_it_and_never_answers() {
    let mut rig = Rig::new();
    assert_eq!(rig.host.speech_state(), None);
    assert!(rig.speech.take().is_empty(), "nothing runs before an agent runs here");
    rig.handle(Input::Agents(vec![agent()]));
    assert_eq!(rig.speech.take(), ["prepare en"], "the probe");
    // #EXP-2308: the worker says why first; the doctor row carries it.
    let why = "Intel UHD Graphics found: the voice runs on NVIDIA GPUs only on Linux";
    rig.handle(Input::Worker(etalk::Event::NoGpu { reason: why.into() }));
    rig.handle(Input::Worker(etalk::Event::Voices { voices: Vec::new() }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::NoGpu));
    assert_eq!(rig.host.speech_report(), Some((SpeechState::NoGpu, Some(why.to_string()))));
    assert_eq!(rig.speech.take(), ["shutdown"], "the probe answered: the worker exits");
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    assert!(rig.net.take().is_empty(), "a server that can't speak never answers (the caller fell back)");
}

#[test]
fn a_downloading_voice_answers_and_the_agent_moving_away_stops_it() {
    let mut rig = Rig::new();
    rig.handle(Input::Agents(vec![agent()]));
    rig.handle(Input::Worker(etalk::Event::Downloading { received: 1, total: 10 }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Downloading));
    rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
    assert_eq!(rig.net.take(), ["answer c1 agent-1"], "it rings until the voice is ready");
    rig.speech.take();
    rig.handle(Input::Agents(Vec::new()));
    assert_eq!(rig.host.speech_state(), None);
    assert_eq!(rig.speech.take(), ["shutdown"]);
}

#[test]
fn a_failed_download_is_probed_again_later() {
    let mut rig = Rig::new();
    rig.handle(Input::Agents(vec![agent()]));
    rig.handle(Input::Worker(etalk::Event::DownloadFailed { error: "offline".into() }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Failed));
    rig.handle(Input::Worker(etalk::Event::Voices { voices: Vec::new() }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Failed), "not no GPU");
    assert_eq!(rig.speech.take(), ["prepare en", "shutdown"]);
    rig.advance(Duration::from_secs(29));
    assert!(rig.speech.take().is_empty());
    rig.advance(Duration::from_secs(1));
    assert_eq!(rig.speech.take(), ["prepare en"], "the probe runs again");
    rig.handle(Input::Worker(etalk::Event::Voices { voices: vec!["en".into()] }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Ready));
    assert_eq!(rig.speech.take(), ["call probe en"]);
}

/// #EXP-2248: the Models report reads the failure; Retry probes at once
/// (a running worker skips its backoffs instead).
#[test]
fn a_models_retry_probes_now() {
    let mut rig = Rig::new();
    assert_eq!(rig.host.models_live(), etalk::device_models::Live::default());
    rig.handle(Input::Agents(vec![agent()]));
    rig.handle(Input::Worker(etalk::Event::DownloadFailed { error: "offline".into() }));
    assert_eq!(rig.host.models_live().failure.as_deref(), Some("offline"), "the worker's sentence");
    assert!(rig.host.models_live().voice);
    rig.handle(Input::Retry);
    assert_eq!(rig.speech.take(), ["prepare en", "retry"], "the worker is up: it skips its backoff");
    rig.handle(Input::Worker(etalk::Event::Voices { voices: Vec::new() }));
    assert_eq!(rig.speech.take(), ["shutdown"]);
    rig.advance(Duration::from_secs(1));
    assert!(rig.speech.take().is_empty(), "backing off 30 s");
    rig.handle(Input::Retry);
    rig.advance(Duration::ZERO);
    assert_eq!(rig.speech.take(), ["prepare en"], "probed again now");
    rig.handle(Input::Agents(Vec::new()));
    rig.speech.take();
    rig.handle(Input::Retry);
    rig.advance(FREE_AFTER / 2);
    assert!(rig.speech.take().is_empty(), "nothing is hosted here: no probe");
}

#[test]
fn three_crashes_in_a_row_fail_the_voice() {
    etalk::log_capture::start();
    let mut rig = Rig::ready();
    for _ in 0..MAX_CRASHES {
        rig.handle(Input::Worker(etalk::Event::Exited { code: None, signal: Some(11) }));
    }
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Failed));
    // #ERR-29: the give-up is an error, the level GlitchTip sends.
    assert!(etalk::log_capture::error_logged("[voice] the speech worker kept crashing; voice given up until a restart"), "{:?}", etalk::log_capture::records());
}

/// A ring: the agent's voice is prepared, the call listens, rang +
/// ready answer it (#EXP-1961: no fixed greeting: it listens); an
/// utterance goes to its conversation; the agent's reply is spoken and
/// streams back; the caller hangs up.
#[test]
fn a_call_runs_on_the_server_like_on_a_desktop() {
    let mut rig = Rig::ready();
    rig.rows.lock().unwrap().push(row("old", "agent", "Earlier reply.", "2020-01-01T00:00:00Z"));
    rig.answered();
    assert_eq!(rig.net.take(), ["answer c1 agent-1"]);
    assert_eq!(rig.speech.take(), ["prepare de", "call call-1 de"]);
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    assert_eq!(rig.link.take(), [r#"event {"t":"ready"}"#]);
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Audio(vec![0; 320]) });
    rig.handle(Input::Worker(etalk::Event::Level { id: "call-1".into(), level: 0.5, bands: Default::default() }));
    assert_eq!(rig.speech.take(), ["audio call-1 320"]);
    // #EXP-1941: a loss on the way goes to the worker, which knows the utterance.
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Lost { ms: 60 } });
    assert_eq!(rig.speech.take(), ["lost call-1 60"]);
    // The ring's longest earliest answer: rang, then the greeting.
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    assert_eq!(rig.link.take(), [r#"event {"t":"rang"}"#, r#"event {"t":"replyFinished"}"#], "the caller was heard: no noSound");
    assert!(rig.speech.take().is_empty(), "no fixed greeting");
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Wie spät ist es?".into() }));
    assert_eq!(rig.link.take(), [r#"event {"t":"said","text":"Wie spät ist es?"}"#]);
    assert_eq!(rig.net.take(), ["send c1 root-1 Wie spät ist es?"]);
    // The agent replies in the conversation: spoken, never the old row.
    rig.rows.lock().unwrap().push(row("r1", "agent", "Es ist drei Uhr. Sonst noch etwas?", "2099-01-01T00:00:00Z"));
    rig.advance(REPLY_POLL);
    assert_eq!(rig.speech.take(), ["speak r1 Es ist drei Uhr. Sonst noch etwas?"]);
    assert_eq!(rig.link.take(), [r#"event {"t":"replyStarted","text":"Es ist drei Uhr."}"#]);
    // The caller hangs up mid-reply: the worker stops and hangs up.
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert_eq!(rig.speech.take(), ["hangup call-1", "stop"]);
    assert!(rig.host.call.is_none());
    // Idle: the worker exits after `serverIdleMs`, not before.
    rig.advance(Duration::from_millis(VOICE_CALL.constants.server_idle_ms) - Duration::from_secs(1));
    assert!(rig.speech.take().is_empty());
    rig.advance(Duration::from_secs(1));
    assert_eq!(rig.speech.take(), ["shutdown"]);
}

/// EXP-1859: a ring with `mode: turn` on a server: the worker hears ONE
/// turn, rang + ready go at once (no ring), the utterance goes into the
/// chat (no call session), the first reply is spoken and its end hangs
/// up without a reason.
#[test]
fn a_turn_call_runs_one_turn_on_the_server() {
    let mut rig = Rig::ready();
    rig.rows.lock().unwrap().push(row("old", "agent", "Earlier reply.", "2020-01-01T00:00:00Z"));
    rig.handle(Input::TurnRing { call_id: "c1".into(), agent_id: "agent-1".into(), phrase: "Hey Ops".into() });
    assert_eq!(rig.net.take(), ["answer-turn c1 agent-1"], "no call session is asked for");
    rig.handle(Input::Answered(Answered {
        call_id: "c1".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: Some("root-1".into()),
        // Whatever the network side brought, a turn call takes the chat.
        session: Some("call-s".into()),
    }));
    assert_eq!(rig.speech.take(), ["prepare de"]);
    assert!(rig.link.take().is_empty(), "nothing leaves before the caller is on the line");
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    assert_eq!(rig.speech.take(), ["turn call-1 de Hey Ops"]);
    assert_eq!(rig.link.take(), [r#"event {"t":"rang"}"#, r#"event {"t":"ready"}"#], "no ring");
    // A cold server: every frame from the first goes to the worker, which
    // keeps it; the wait ends nothing.
    for _ in 0..40 {
        rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Audio(vec![0; 320]) });
        rig.advance(Duration::from_millis(200));
    }
    assert_eq!(rig.speech.take(), vec!["audio call-1 320"; 40]);
    assert!(rig.link.take().is_empty());
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    // No mic check, no greeting, however long the turn takes to start.
    rig.advance(Duration::from_millis(VOICE_CALL.constants.max_ring_ms));
    assert!(rig.link.take().is_empty() && rig.speech.take().is_empty());
    rig.handle(Input::Worker(etalk::Event::Partial { id: "call-1".into(), text: "wie spät".into() }));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Wie spät ist es?".into() }));
    assert_eq!(rig.link.take(), [r#"event {"t":"partial","text":"wie spät"}"#, r#"event {"t":"said","text":"Wie spät ist es?"}"#]);
    assert_eq!(rig.net.take(), ["send c1 root-1 Wie spät ist es? (turn-c1)"], "into the chat, never a call session, under the turn's key");
    // The first reply after the send: spoken, then the host hangs up.
    rig.rows.lock().unwrap().push(row("r1", "agent", "Es ist drei Uhr. Sonst noch etwas?", "2099-01-01T00:00:00Z"));
    rig.advance(REPLY_POLL);
    assert_eq!(rig.speech.take(), ["speak r1 Es ist drei Uhr. Sonst noch etwas?"]);
    assert_eq!(rig.link.take(), [r#"event {"t":"replyStarted","text":"Es ist drei Uhr."}"#]);
    rig.handle(Input::Worker(etalk::Event::Finished { id: "r1".into(), stopped: false }));
    assert_eq!(rig.link.take(), [r#"event {"t":"replyFinished"}"#, "end"], "reason-less");
    assert_eq!(rig.speech.take(), ["hangup call-1"]);
    assert!(rig.host.call.is_none());
    assert!(rig.net.take().is_empty(), "no call session to tell");
}

/// EXP-1859: only the phrase (Empty) hangs up with nothing sent; no
/// reply within `turnReplyWaitMs` hangs up; the next ring is an ordinary
/// call again.
#[test]
fn a_turn_call_ends_empty_or_unanswered() {
    let turn = |rig: &mut Rig, call_id: &str| {
        rig.handle(Input::TurnRing { call_id: call_id.into(), agent_id: "agent-1".into(), phrase: "Hey Ops".into() });
        rig.handle(Input::Answered(Answered {
            call_id: call_id.into(),
            agent: agent(),
            link: Box::new(FakeLink(rig.link.clone())),
            voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
            root: Some("root-1".into()),
            session: None,
        }));
        rig.handle(Input::Link { call_id: call_id.into(), event: steer::call_host::CallHostEvent::Ready });
        let id = rig.host.call.as_ref().unwrap().host.id().to_string();
        rig.handle(Input::Worker(etalk::Event::CallListening { id }));
        (rig.link.take(), rig.speech.take(), rig.net.take());
    };
    let mut rig = Rig::ready();
    turn(&mut rig, "c1");
    rig.handle(Input::Worker(etalk::Event::Empty { id: "call-1".into() }));
    assert_eq!(rig.link.take(), ["end"]);
    assert_eq!(rig.speech.take(), ["hangup call-1"]);
    assert!(rig.net.take().is_empty(), "nothing sent");
    assert!(rig.host.call.is_none());
    turn(&mut rig, "c2");
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-2".into(), text: "Status?".into() }));
    (rig.link.take(), rig.net.take());
    rig.advance(Duration::from_millis(VOICE_CALL.constants.turn_reply_wait_ms - 1));
    assert!(rig.host.call.is_some(), "it waits for the reply");
    rig.advance(Duration::from_millis(1));
    assert_eq!(rig.link.take(), ["end"], "no reply in time");
    assert!(rig.host.call.is_none());
    // The turn's phrase never leaks into the next ring.
    rig.speech.take();
    rig.handle(Input::Ring { call_id: "c3".into(), agent_id: "agent-1".into() });
    rig.handle(Input::Answered(Answered {
        call_id: "c3".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: Some("root-1".into()),
        session: None,
    }));
    rig.handle(Input::Link { call_id: "c3".into(), event: steer::call_host::CallHostEvent::Ready });
    assert!(rig.speech.take().contains(&"call call-3 de".to_string()), "an ordinary call");
}

fn call_row(id: &str, body: &str, at: &str) -> domain::rows::MessageRow {
    let mut row = row(id, "agent", body, at);
    row.session_id = "call-s".into();
    row
}

/// #EXP-1961 (#FEED-275): a call with its own session: no fixed
/// greeting; `ready` waits for the agent's own opening line, which is
/// said at the pickup; utterances go to the call session; the hang-up
/// tells the server.
#[test]
fn a_call_session_opens_with_the_agents_own_line() {
    let mut rig = Rig::ready();
    rig.answered_in_session();
    rig.speech.take();
    rig.advance(Duration::from_millis(1000));
    assert!(rig.link.take().is_empty(), "the voice is not in yet: ringing");
    // The opening line is written during the ring; the voice comes in.
    rig.rows.lock().unwrap().push(call_row("o1", "Hallo Danny, der Build ist grün.", "2099-01-01T00:00:00Z"));
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    assert_eq!(rig.link.take(), [r#"event {"t":"ready"}"#]);
    assert!(rig.speech.take().iter().all(|line| !line.starts_with("speak")), "nothing before the pickup");
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    assert_eq!(rig.speech.take(), ["speak o1 Hallo Danny, der Build ist grün."]);
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"replyStarted","text":"Hallo Danny, der Build ist grün."}"#.to_string()), "{events:?}");
    assert!(!events.contains(&r#"event {"t":"replyFinished"}"#.to_string()), "{events:?}");
    rig.handle(Input::Worker(etalk::Event::SpeechAudio { id: "o1".into(), pcm: etalk::encode_pcm(&[1, 2, 3]), rate: 24_000 }));
    assert_eq!(rig.link.take(), ["speech 3 24000"]);
    rig.handle(Input::Worker(etalk::Event::Finished { id: "o1".into(), stopped: false }));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Danke".into() }));
    assert_eq!(rig.net.take(), ["answer c1 agent-1", "send c1 call-s Danke"]);
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ended { reason: None } });
    assert_eq!(rig.net.take(), ["ended call-s"]);
}

/// #EXP-1961: no opening line `openingWaitMs` after the voice: a silent
/// pickup on Listening, and the late line is never spoken.
#[test]
fn a_call_session_without_an_opening_picks_up_silently() {
    let mut rig = Rig::ready();
    rig.answered_in_session();
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.advance(Duration::from_millis(VOICE_CALL.call_session.opening_wait_ms));
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"ready"}"#.to_string()), "{events:?}");
    assert!(events.contains(&r#"event {"t":"replyFinished"}"#.to_string()), "{events:?}");
    rig.speech.take();
    rig.rows.lock().unwrap().push(call_row("o1", "Hallo!", "2099-01-01T00:00:00Z"));
    rig.advance(REPLY_POLL);
    assert!(rig.speech.take().is_empty(), "a late opening is not spoken");
    rig.rows.lock().unwrap().push(call_row("r2", "Noch etwas?", "2099-01-01T00:00:01Z"));
    rig.advance(REPLY_POLL);
    assert_eq!(rig.speech.take(), ["speak r2 Noch etwas?"]);
}

/// #EXP-1992 (#EXP-1936): a reply that lands while a call without its
/// own session still rings is not the call's: never said into the ring,
/// nor after the pickup (it was said here before).
#[test]
fn a_reply_during_the_ring_is_not_the_calls() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.speech.take();
    rig.link.take();
    rig.rows.lock().unwrap().push(row("r1", "agent", "The answer to what you typed. More.", "2099-01-01T00:00:00Z"));
    rig.advance(REPLY_POLL);
    assert!(rig.speech.take().iter().all(|line| !line.starts_with("speak")), "never said into the ring");
    assert!(rig.link.take().is_empty(), "no replyStarted while it rings");
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    assert!(rig.speech.take().iter().all(|line| !line.starts_with("speak")), "nor after the pickup");
}

/// #EXP-1992: voice-call.json `hostCases` through the DAEMON's own
/// wiring, event by event: what reaches the worker, the caller's link
/// and the server is what the row says. Every row a server can run: a
/// streamed call (its clip is fetched before the answer, and nobody
/// presses End there).
#[test]
fn the_daemon_replays_the_host_cases() {
    use steer::call_host::CallHostEvent;
    let fixture: serde_json::Value = serde_json::from_str(etalk::call::VOICE_CALL_JSON).unwrap();
    let kind = |event: &serde_json::Value| event["t"].as_str().unwrap().to_string();
    let mut replayed = 0;
    for case in fixture["hostCases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let start: HostStart = serde_json::from_value(case["start"].clone()).unwrap();
        let events = case["events"].as_array().unwrap();
        let foreign = events.iter().any(|event| matches!(kind(event).as_str(), "voice" | "prepared" | "end" | "timer"));
        if !start.remote || start.voice != etalk::call::CallVoice::None || foreign {
            continue;
        }
        replayed += 1;
        // A sealed call: its key source adopts the chat, then its session is asked.
        let sealed = events.iter().any(|event| kind(event) == "sessionAsked");
        let mut rig = Rig::ready();
        let base = rig.now;
        rig.handle(Input::Ring { call_id: "c1".into(), agent_id: "agent-1".into() });
        rig.handle(Input::Answered(Answered {
            call_id: "c1".into(),
            agent: agent(),
            link: Box::new(FakeLink(rig.link.clone())),
            voice: etalk::VoiceChoice { language: start.language.clone(), ..Default::default() },
            root: (!sealed).then(|| "root-1".to_string()),
            session: start.session.clone(),
        }));
        // The row's own draw for the ring (the daemon draws a random one).
        rig.host.call.as_mut().unwrap().host = CallHost::new(HostStart { call_id: Some("c1".into()), ..start });
        (rig.speech.take(), rig.link.take(), rig.net.take());
        let id = || "call-1".to_string();
        let mut rows = 0;
        for (index, (event, effects)) in events.iter().zip(case["effects"].as_array().unwrap()).enumerate() {
            rig.now = base + Duration::from_millis(event["at"].as_u64().unwrap());
            let text = || event["text"].as_str().unwrap_or_default().to_string();
            let row_id = || event["id"].as_str().unwrap_or_default().to_string();
            let link = |event| Input::Link { call_id: "c1".into(), event };
            match kind(event).as_str() {
                "begin" => rig.handle(link(CallHostEvent::Ready)),
                "tick" => rig.host.tick(rig.now),
                "listening" => rig.handle(Input::Worker(etalk::Event::CallListening { id: id() })),
                "level" => rig.handle(Input::Worker(etalk::Event::Level { id: id(), level: event["level"].as_f64().unwrap() as f32, bands: Default::default() })),
                "partial" => rig.handle(Input::Worker(etalk::Event::Partial { id: id(), text: text() })),
                "speechStarted" => rig.handle(Input::Worker(etalk::Event::SpeechStarted { id: id() })),
                "said" => rig.handle(Input::Worker(etalk::Event::Said { id: id(), text: text() })),
                "listenFailed" => {
                    let reason = serde_json::from_value(event["reason"].clone()).unwrap();
                    rig.handle(Input::Worker(etalk::Event::ListenFailed { id: id(), reason, detail: String::new() }));
                }
                "sessionAsked" => rig.handle(Input::Root { call_id: "c1".into(), root: "root-1".into() }),
                "session" => rig.handle(Input::Session { call_id: "c1".into(), session: event["session"].as_str().map(str::to_string) }),
                // The agent's reply lands in the conversation the call reads; the watch finds it.
                "reply" => {
                    rows += 1;
                    let conversation = rig.host.call.as_ref().and_then(|call| call.host.session().map(str::to_string));
                    let mut reply = row(&row_id(), "agent", &text(), &format!("2099-01-01T00:00:{rows:02}Z"));
                    reply.session_id = conversation.unwrap_or_else(|| "root-1".into());
                    rig.rows.lock().unwrap().push(reply);
                    rig.host.watch_replies(rig.now);
                }
                "spoken" => rig.handle(Input::Worker(etalk::Event::Finished { id: row_id(), stopped: false })),
                "notSpoken" => rig.handle(Input::Worker(etalk::Event::Failed { id: row_id(), error: "not spoken".into() })),
                "mute" => rig.handle(link(CallHostEvent::Mute(event["muted"].as_bool().unwrap()))),
                "hungUp" => rig.handle(link(CallHostEvent::Ended { reason: event["reason"].as_str().map(str::to_string) })),
                "fail" => {
                    assert_eq!(event["code"], "dropped", "{name}: a server fails a call itself when its worker dies");
                    rig.handle(Input::Worker(etalk::Event::Exited { code: None, signal: Some(11) }));
                }
                "unstorable" => rig.handle(Input::Unstored { call_id: "c1".into() }),
                // The session's synced `busy`: the watch reads it.
                "working" => {
                    rig.working.store(event["working"].as_bool().unwrap(), Ordering::SeqCst);
                    rig.host.watch_replies(rig.now);
                }
                other => panic!("{name}: no daemon input for {other}"),
            }
            let (mut speech, mut link, mut net) = (Vec::new(), Vec::new(), Vec::new());
            for effect in serde_json::from_value::<Vec<HostEffect>>(effects.clone()).unwrap() {
                match effect {
                    HostEffect::Event { event } => link.push(format!("event {event}")),
                    HostEffect::Flush => link.push("flush".to_string()),
                    HostEffect::End => link.push("end".to_string()),
                    HostEffect::Listen { id, language, .. } => speech.push(format!("call {id} {language}")),
                    HostEffect::Mute { id, muted } => speech.push(format!("mute {id} {muted}")),
                    HostEffect::Speak { id, text } => speech.push(format!("speak {id} {text}")),
                    HostEffect::Stop => speech.push("stop".to_string()),
                    HostEffect::Hangup { id } => speech.push(format!("hangup {id}")),
                    HostEffect::Send { text, session } => net.push(format!("send c1 {} {text}", session.as_deref().unwrap_or("root-1"))),
                    HostEffect::CallEnded { session } => net.push(format!("ended {session}")),
                    // A server has no screen.
                    HostEffect::Toast { .. } => {}
                }
            }
            let at = format!("{name}: event {index} ({})", kind(event));
            assert_eq!(rig.speech.take(), speech, "the worker, {at}");
            assert_eq!(rig.link.take(), link, "the link, {at}");
            // Asking for the call session is the daemon's own (no effect of the call).
            let sent: Vec<String> = rig.net.take().into_iter().filter(|line| !line.starts_with("session ")).collect();
            assert_eq!(sent, net, "the server, {at}");
        }
        let phase = rig.host.call.as_ref().map_or(etalk::call::CallPhase::Hidden, |call| call.host.state().phase);
        assert_eq!(format!("{phase:?}").to_lowercase(), case["phase"].as_str().unwrap(), "{name}");
    }
    assert!(replayed >= 20, "{replayed} rows a server can run");
}

#[test]
fn a_silent_caller_gets_no_sound_and_words_during_the_ring_are_dropped() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "hello?".into() }));
    assert!(rig.net.take().iter().all(|line| !line.starts_with("send")), "said during the ring: dropped");
    rig.link.take();
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"noSound"}"#.to_string()), "{events:?}");
}

#[test]
fn a_worker_crash_fails_the_call_and_a_busy_server_ignores_a_second_ring() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.net.take();
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    assert!(rig.net.take().is_empty(), "busy: the relay tells the caller");
    etalk::log_capture::start();
    rig.handle(Input::Worker(etalk::Event::Exited { code: None, signal: Some(11) }));
    let events = rig.link.take();
    assert_eq!(events.first().map(String::as_str), Some(r#"event {"t":"failed","code":"dropped"}"#), "{events:?}");
    // #ERR-29: a call the worker's death dropped is an error.
    assert!(etalk::log_capture::error_logged("[voice] the speech worker exited during a call"), "{:?}", etalk::log_capture::records());
    assert!(events.contains(&"end".to_string()));
    assert!(rig.host.call.is_none());
}

#[test]
fn a_voice_never_ready_fails_unavailable_after_the_longest_ring() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.link.take();
    rig.advance(Duration::from_millis(VOICE_CALL.constants.max_ring_ms));
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"failed","code":"unavailable"}"#.to_string()), "{events:?}");
}

/// EXP-1930 (voice-hosts-3): a voice that fails to load inside the ring
/// fails the call `unavailable` (never a mute call), and the row says
/// failed, so the next ring falls back instead of ringing a mute server.
#[test]
fn a_voice_that_fails_to_load_in_the_ring_fails_the_call() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.link.take();
    rig.handle(Input::Worker(etalk::Event::DownloadFailed { error: "out of memory".into() }));
    rig.handle(Input::Worker(etalk::Event::Voices { voices: Vec::new() }));
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"failed","code":"unavailable"}"#.to_string()), "{events:?}");
    assert!(rig.host.call.is_none());
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Failed), "nothing stays loaded on a server");
    rig.net.take();
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    assert!(rig.net.take().is_empty(), "the next caller falls back");
}

/// EXP-1930 (voice-hosts-3): an opening line that cannot be spoken
/// fails the call `unavailable` (#EXP-1961: the agent's own line).
#[test]
fn an_opening_that_fails_fails_the_call() {
    let mut rig = Rig::ready();
    rig.answered_in_session();
    rig.rows.lock().unwrap().push(call_row("o1", "Hallo!", "2099-01-01T00:00:00Z"));
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    assert!(rig.speech.take().contains(&"speak o1 Hallo!".to_string()));
    rig.link.take();
    rig.handle(Input::Worker(etalk::Event::Failed { id: "o1".into(), error: "the voice is unavailable for now".into() }));
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"failed","code":"unavailable"}"#.to_string()), "{events:?}");
    assert!(rig.host.call.is_none());
}

/// EXP-1930 (voice-engine-speak-2, voice-hosts-4): a slow warm-up at the
/// probe is not "no usable GPU": the row says preparing, rings are still
/// answered, and the probe runs again until the voice answers.
#[test]
fn a_slow_warm_up_is_probed_again_not_no_gpu() {
    let mut rig = Rig::new();
    rig.handle(Input::Agents(vec![agent()]));
    rig.handle(Input::Worker(etalk::Event::VoiceRetry { in_ms: 60_000 }));
    rig.handle(Input::Worker(etalk::Event::Voices { voices: Vec::new() }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Downloading), "not up yet, never NoGpu");
    assert_eq!(rig.speech.take(), ["prepare en", "shutdown"]);
    rig.advance(Duration::from_secs(30));
    assert_eq!(rig.speech.take(), ["prepare en"], "probed again");
    rig.handle(Input::Worker(etalk::Event::Voices { voices: vec!["en".into()] }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Ready));
    assert_eq!(rig.speech.take(), ["call probe en"]);
}

/// EXP-1930 (voice-hosts-3 variant): a slow warm-up inside a ring fails
/// that call `unavailable` and leaves no "no usable GPU" behind.
#[test]
fn a_slow_warm_up_in_the_ring_fails_the_call_and_tries_again() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.link.take();
    rig.handle(Input::Worker(etalk::Event::VoiceRetry { in_ms: 60_000 }));
    rig.handle(Input::Worker(etalk::Event::Voices { voices: Vec::new() }));
    let events = rig.link.take();
    assert!(events.contains(&r#"event {"t":"failed","code":"unavailable"}"#.to_string()), "{events:?}");
    assert_ne!(rig.host.speech_state(), Some(SpeechState::NoGpu));
    assert!(rig.host.retry_at.is_some(), "probed again later");
}

/// EXP-1930 (voice-hosts-5): a probe that starts long after the daemon
/// (or the last call) is never killed by the idle exit.
#[test]
fn a_late_probe_survives_the_idle_exit() {
    let mut rig = Rig::new();
    rig.advance(Duration::from_secs(11 * 60));
    rig.handle(Input::Agents(vec![agent()]));
    rig.advance(TICK);
    assert_eq!(rig.speech.take(), ["prepare en"], "the probe runs");
    rig.handle(Input::Worker(etalk::Event::Voices { voices: vec!["en".into()] }));
    rig.advance(TICK);
    assert_eq!(rig.speech.take(), ["call probe en"], "the recognizer loads, the worker stays");
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "probe".into() }));
    assert_eq!(rig.speech.take(), ["hangup probe", "shutdown"]);
}

/// EXP-1930 (voice-hosts-6): the recognizer's download after a known
/// voice ends with `ModelReady`: the row is Ready again and the idle
/// exit works.
#[test]
fn model_ready_ends_the_recognizers_download() {
    let mut rig = Rig::new();
    rig.handle(Input::Agents(vec![agent()]));
    rig.handle(Input::Worker(etalk::Event::Voices { voices: vec!["en".into()] }));
    rig.handle(Input::Worker(etalk::Event::Downloading { received: 1, total: 10 }));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Downloading));
    rig.handle(Input::Worker(etalk::Event::ModelReady));
    assert_eq!(rig.host.speech_state(), Some(SpeechState::Ready));
    rig.speech.take();
    rig.advance(Duration::from_millis(VOICE_CALL.constants.server_idle_ms));
    assert_eq!(rig.speech.take(), ["shutdown"], "idle: the worker exits");
}

/// The server and the key holder of one utterance.
#[derive(Default)]
struct Wire {
    /// What each `sessions.sendTarget` names (the last one stays).
    targets: std::cell::RefCell<Vec<Option<String>>>,
    /// Sealing fails with it; None = it works.
    error: Option<SealError>,
    refuse: bool,
    /// The first sends that answer 502.
    down: usize,
    paused: std::cell::RefCell<Vec<Duration>>,
    /// Sends by agentId are refused (the chat exists meanwhile).
    refuse_first: bool,
    sends: std::cell::RefCell<Vec<api::sessions::SendInput>>,
    adopted: std::cell::RefCell<Vec<String>>,
    /// The chat's key as the server has it: "own" = the one sent inline.
    stored: Option<&'static str>,
}

impl Wire {
    fn naming(targets: &[Option<&str>]) -> Self {
        Wire { targets: std::cell::RefCell::new(targets.iter().map(|target| target.map(str::to_string)).collect()), ..Wire::default() }
    }
    /// "target text" of every send; a sealed body reads `sealed`.
    fn sent(&self) -> Vec<String> {
        self.sends
            .borrow()
            .iter()
            .map(|input| {
                let to = input.session_id.clone().unwrap_or_else(|| format!("agent:{}", input.agent_id.clone().unwrap_or_default()));
                let text = input.text.clone().unwrap_or_default();
                let sealed = text.starts_with(enet_core::sealed::SEALED_BODY_PREFIX);
                let body = if sealed { if input.seal.is_some() { "inline" } else { "sealed" }.to_string() } else { text };
                format!("{to} {body}")
            })
            .collect()
    }
}

impl UtteranceWire for Wire {
    fn target(&self, _: &str) -> Result<Option<String>, String> {
        let mut targets = self.targets.borrow_mut();
        Ok(if targets.len() > 1 { targets.remove(0) } else { targets.first().cloned().flatten() })
    }
    fn seal(&self, _: &str, text: &str) -> Result<String, SealError> {
        match &self.error {
            Some(err) => Err(err.clone()),
            None => Ok(enet_core::sealed::seal_body(&enet_core::sealed::generate_tree_key().public, 1, text).unwrap()),
        }
    }
    fn new_root(&self) -> Result<NewRootSeal, SealError> {
        match &self.error {
            Some(err) => Err(err.clone()),
            None => sealing::seal_new_root("install-1", &enet_core::sealed::generate_tree_key().public, &[]),
        }
    }
    fn pause(&self, wait: Duration) {
        self.paused.borrow_mut().push(wait);
    }
    fn adopt(&self, root: &str, _: &NewRootSeal) {
        self.adopted.borrow_mut().push(root.into());
    }
    fn stored_key(&self, _: &str) -> Option<(u32, String)> {
        let own = self.sends.borrow().last().and_then(|input| input.seal.as_ref().map(|seal| seal.public_key.clone()));
        Some((1, if self.stored? == "own" { own? } else { "another".into() }))
    }
    fn send(&self, input: &api::sessions::SendInput) -> Result<api::sessions::SendOutput, api::ApiError> {
        self.sends.borrow_mut().push(input.clone());
        if self.sends.borrow().len() <= self.down {
            return Err(api::ApiError::Http { status: 502, message: "Bad gateway".into() });
        }
        if self.refuse || (self.refuse_first && input.session_id.is_none()) {
            return Err(api::ApiError::Http { status: 400, message: "This chat is end-to-end encrypted: its messages must be encrypted too".into() });
        }
        Ok(api::sessions::SendOutput { session_id: input.session_id.clone().unwrap_or_else(|| "root-new".into()), ..Default::default() })
    }
}

/// EXP-1859: a turn's keyed send answered with the row its caller stored
/// never adopts this host's key over the chat's; its own (or one the
/// server does not tell) it keeps, and an ordinary call asks nothing.
#[test]
fn a_deduped_utterance_never_adopts_its_own_key() {
    for (key, stored, adopts) in [(Some("turn-c1"), Some("other"), false), (Some("turn-c1"), Some("own"), true), (Some("turn-c1"), None, true), (None, Some("other"), true)] {
        let wire = Wire { stored, ..Wire::naming(&[None]) };
        assert_eq!(deliver_utterance(&wire, "c1", &agent(), None, None, "Status?", key), Delivered::Sent("root-new".into()));
        assert_eq!(wire.adopted.borrow().len(), usize::from(adopts), "{key:?} {stored:?}");
        assert!(wire.sends.borrow()[0].client_message_id.as_deref().is_some_and(|id| key.is_none_or(|key| id == key)));
    }
}

/// #EDE-69: a send that fails (a web deploy's 502) is tried again as the
/// same message with the same seal; one that keeps failing is given up.
#[test]
fn a_failed_send_is_tried_again_as_one_message() {
    let wire = Wire { down: 2, ..Wire::naming(&[None]) };
    assert_eq!(deliver_utterance(&wire, "c1", &agent(), None, None, "Status?", None), Delivered::Sent("root-new".into()));
    let sends = wire.sends.borrow();
    assert_eq!(sends.len(), 3);
    assert!(sends.iter().all(|send| send.client_message_id.is_some() && send.client_message_id == sends[0].client_message_id && send.text == sends[0].text));
    assert_eq!(*wire.paused.borrow(), [SEND_BACKOFF, SEND_BACKOFF * 2]);
    assert_eq!(wire.adopted.borrow().len(), 1);

    let gone = Wire { down: 99, ..Wire::naming(&[None]) };
    assert_eq!(deliver_utterance(&gone, "c1", &agent(), None, None, "Status?", None), Delivered::Failed);
    assert_eq!(gone.sends.borrow().len(), 1 + SEND_RETRIES as usize);
}

/// #EDE-69: the agent's turn ends with a card, or nothing: the caller hears
/// it and the call listens again; its next words are no queue.
#[test]
fn a_turn_that_ends_unspoken_listens_again() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.advance(Duration::from_millis(VOICE_CALL.constants.min_ring_ms + VOICE_CALL.constants.ring_jitter_ms));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Show it".into() }));
    rig.working.store(true, Ordering::SeqCst);
    rig.advance(REPLY_POLL);
    rig.working.store(false, Ordering::SeqCst);
    rig.advance(REPLY_POLL);
    rig.link.take();
    rig.advance(Duration::from_millis(etalk::call::host::TURN_OVER_MS));
    assert_eq!(rig.link.take(), [r#"event {"t":"replyStarted","text":""}"#, r#"event {"t":"replyFinished"}"#]);
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Next".into() }));
    assert_eq!(rig.link.take(), [r#"event {"t":"said","text":"Next"}"#]);
}

/// #EDE-69: the last agent moved away: its downloads go an hour later, once;
/// an agent that comes back in time keeps them.
#[test]
fn the_downloads_go_after_the_last_agent_left() {
    let mut rig = Rig::ready();
    rig.handle(Input::Agents(Vec::new()));
    rig.advance(FREE_AFTER / 2);
    rig.handle(Input::Agents(Vec::new()));
    rig.handle(Input::Agents(vec![agent()]));
    rig.advance(FREE_AFTER);
    assert!(!rig.speech.take().contains(&"free".to_string()));
    rig.handle(Input::Agents(Vec::new()));
    rig.speech.take();
    rig.advance(FREE_AFTER - Duration::from_secs(1));
    assert!(rig.speech.take().is_empty());
    rig.advance(Duration::from_secs(1));
    rig.advance(FREE_AFTER);
    assert_eq!(rig.speech.take(), ["free"]);
}

/// #EXP-2120: voice-call.json `utteranceCases`: an utterance leaves
/// sealed, or plaintext into a clear tree, or not at all.
#[test]
fn a_seal_error_never_falls_back_to_clear() {
    const WORDS: &str = "the secret words";
    let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../../../../packages/etalk/fixtures/voice-call.json")).unwrap();
    let cases = fixture["utteranceCases"].as_array().unwrap();
    for case in cases {
        let (name, chat) = (&case["name"], case["chat"].as_str().unwrap());
        let error = match case["seal"].as_str().unwrap() {
            "ok" => None,
            // `seal_body_for_tree` answers a clear tree before any holder.
            _ if chat == "clear" => Some(SealError::ClearTree),
            "noService" => Some(SealError::NoService),
            "notReady" => Some(SealError::NotReady),
            "notReader" => Some(SealError::NotReader),
            "noKey" => Some(SealError::NoKey("no answer".into())),
            "invalid" => Some(SealError::Invalid("the key is refused".into())),
            other => panic!("{name}: no seal error {other}"),
        };
        let (root, sessions): (_, &[Option<&str>]) = if chat == "none" { (None, &[None]) } else { (Some("root-1"), &[None, Some("call-s")]) };
        for &session in sessions {
            let wire = Wire { error: error.clone(), ..Wire::naming(&[None]) };
            let out = deliver_utterance(&wire, "c1", &agent(), root, session, WORDS, None);
            let to = session.or(root).unwrap_or("agent:agent-1");
            let sent: Vec<String> = match case["sent"].as_str() {
                Some("plain") => vec![format!("{to} {WORDS}")],
                Some(wire) => vec![format!("{to} {wire}")],
                None => Vec::new(),
            };
            assert_eq!(wire.sent(), sent, "{name}");
            assert_eq!(out == Delivered::Unstored, case["call"] == "ends", "{name}: {out:?}");
            if chat != "clear" {
                let left = serde_json::to_string(&*wire.sends.borrow()).unwrap();
                assert!(!left.contains(WORDS), "{name}: in clear: {left}");
            }
            let adopted: &[&str] = if case["sent"] == "inline" { &["root-new"] } else { &[] };
            assert_eq!(*wire.adopted.borrow(), adopted, "{name}");
        }
    }
    // A conversation the server names at the first send is no new chat.
    let wire = Wire { error: Some(SealError::NotReader), ..Wire::naming(&[Some("root-1")]) };
    assert_eq!(deliver_utterance(&wire, "c1", &agent(), None, None, WORDS, None), Delivered::Unstored);
    assert!(wire.sent().is_empty());
}

/// #EXP-2120: the daemon's own writer, in a process without a key
/// holder: no body and no new root's key, never the words.
#[test]
fn the_daemons_writer_without_a_key_holder_seals_nothing() {
    assert_eq!(sealing::seal_body_for_tree("root-without-holder-2120", "the secret words"), Err(SealError::NoService));
    sealing::note_clear_tree("clear-root-2120");
    assert_eq!(sealing::seal_body_for_tree("clear-root-2120", "hi"), Err(SealError::ClearTree));
}

/// #EXP-2142: a reply that arrives before its key is said once it opens,
/// never as the placeholder and never missed.
#[test]
fn a_locked_reply_is_said_once_its_key_is_here() {
    let mut rig = Rig::ready();
    rig.handle(Input::TurnRing { call_id: "c1".into(), agent_id: "agent-1".into(), phrase: "Hey Ops".into() });
    rig.handle(Input::Answered(Answered {
        call_id: "c1".into(),
        agent: agent(),
        link: Box::new(FakeLink(rig.link.clone())),
        voice: etalk::VoiceChoice { language: "de".into(), ..Default::default() },
        root: Some("root-1".into()),
        session: None,
    }));
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Ready });
    rig.handle(Input::Worker(etalk::Event::CallListening { id: "call-1".into() }));
    rig.handle(Input::Worker(etalk::Event::Said { id: "call-1".into(), text: "Wie spät ist es?".into() }));
    rig.speech.take();
    rig.rows.lock().unwrap().push(row("r1", "agent", coding::sealing::LOCKED_TEXT, "2099-01-01T00:00:00Z"));
    rig.advance(REPLY_POLL);
    assert!(rig.speech.take().is_empty(), "the placeholder is never said");
    rig.rows.lock().unwrap()[0].body = Some("Es ist drei Uhr.".into());
    rig.advance(REPLY_POLL);
    assert_eq!(rig.speech.take(), ["speak r1 Es ist drei Uhr."]);
}

/// EXP-1930 (voice-hosts-8): the reply watch reads only the rows since
/// the call was answered, never the whole conversation every poll.
#[test]
fn the_reply_watch_reads_only_the_calls_rows() {
    let mut rig = Rig::ready();
    rig.rows.lock().unwrap().push(row("old", "agent", "Earlier reply.", "2020-01-01T00:00:00Z"));
    rig.answered();
    assert_eq!(rig.reads.take(), ["messages root-1 all"], "the history, once");
    rig.advance(REPLY_POLL);
    assert_eq!(rig.reads.take(), ["messages root-1 2020-01-01T00:00:00Z"]);
}

/// EXP-1930 (voice-hosts-2, voice-hosts-10): a call whose socket went
/// silent (`call_host`'s liveness deadline: `Dropped`) fails `dropped`
/// and the server answers the next ring, never busy until a restart.
#[test]
fn a_silent_link_ends_the_call_and_frees_the_server() {
    let mut rig = Rig::ready();
    rig.answered();
    rig.net.take();
    rig.link.take();
    rig.handle(Input::Link { call_id: "c1".into(), event: steer::call_host::CallHostEvent::Dropped("the call went silent".into()) });
    let events = rig.link.take();
    assert_eq!(events.first().map(String::as_str), Some(r#"event {"t":"failed","code":"dropped"}"#), "{events:?}");
    assert!(rig.host.call.is_none());
    rig.handle(Input::Ring { call_id: "c2".into(), agent_id: "agent-1".into() });
    assert_eq!(rig.net.take(), ["answer c2 agent-1"]);
}

/// #EXP-2013: a first utterance the server refused may have raced the
/// chat's first message: the target is read again, names the conversation
/// now, and the words go sealed into it: stored, the call lives. A target
/// still missing, or a second refusal, ends the call.
#[test]
fn a_first_utterance_refused_goes_sealed_into_the_chat_that_exists_now() {
    let deliver = |wire: &Wire, root, session| deliver_utterance(wire, "c1", &agent(), root, session, "hello", Some("turn-c1"));
    let raced = Wire { refuse_first: true, ..Wire::naming(&[None, Some("root-1")]) };
    assert_eq!(deliver(&raced, None, None), Delivered::Sent("root-1".into()));
    assert_eq!(raced.sent(), ["agent:agent-1 inline", "root-1 sealed"]);
    assert!(raced.adopted.borrow().is_empty(), "a refused root's key is nobody's");

    let gone = Wire { refuse_first: true, ..Wire::naming(&[None]) };
    assert_eq!(deliver(&gone, None, None), Delivered::Unstored, "nothing to seal for: the call ends");
    assert_eq!(gone.sent(), ["agent:agent-1 inline"]);

    let refused = Wire { refuse: true, ..Wire::naming(&[None, Some("root-1")]) };
    assert_eq!(deliver(&refused, None, None), Delivered::Unstored);
    assert_eq!(refused.sent(), ["agent:agent-1 inline", "root-1 sealed"], "once more, not for ever");

    let known = Wire { refuse: true, ..Wire::naming(&[None]) };
    assert_eq!(deliver(&known, Some("root-1"), None), Delivered::Failed, "a sealed send refused is another reason");
    let clear = Wire { refuse: true, error: Some(SealError::ClearTree), ..Wire::naming(&[None]) };
    assert_eq!(deliver(&clear, Some("root-1"), None), Delivered::Unstored);

    // The host adopts the conversation: the next utterance is sealed into it.
    let mut rig = Rig::ready();
    answered_sealed(&mut rig);
    rig.handle(Input::Sent { call_id: "c1".into(), session_id: "root-1".into() });
    assert_eq!(rig.host.call.as_ref().and_then(|call| call.root.as_deref()), Some("root-1"));
}

/// #EXP-2076 (chat-express.json `plainProseCases`): the call says an agent
/// row's prose only; a block-only reply says nothing; a person's text and
/// a block-less agent row stay as they are.
#[test]
fn spoken_prose_reads_an_agent_rows_prose() {
    let sample = "Checked the three lanes.\n<a2ui>\nroot = Text(text=\"Build 1482 is green\")\n</a2ui>\nAll green.";
    let agent = row("m1", "agent", sample, "2026-11-18T09:10:00.000Z");
    assert_eq!(spoken_prose(&agent).as_deref(), Some("Checked the three lanes.\n\nAll green."));
    let only = row("m2", "agent", "<a2ui>\nroot = Text(text=\"x\")\n</a2ui>", "2026-11-18T09:10:00.000Z");
    assert_eq!(spoken_prose(&only).as_deref(), Some(""));
    assert_eq!(spoken_prose(&row("m3", "agent", "Plain words.", "2026-11-18T09:10:00.000Z")), None);
    assert_eq!(spoken_prose(&row("m4", "user", sample, "2026-11-18T09:10:00.000Z")), None);
}
