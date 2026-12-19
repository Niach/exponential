//! #EDE-227: the holder's end of the session bus ([`api::bus`]): the shell's
//! links with the launch token of the press, its holder commands, and a
//! component's request that a standalone app hand the login over.
//!
//! The bus is bound by whoever holds the app's single-instance lock (`app`
//! decides that before gpui starts); this installs its server once the
//! foreground is up. Requests are answered on the bus's threads; what they
//! ask is done here, on the foreground.
//!
//! #EDE-258 (eDE mode): the start menu's feeds are answered on the bus
//! thread from [`crate::ede_feeds::feed_board`]; a page opens by its window
//! key, an issue search and an Assistant line wait for the foreground's
//! answer (under [`api::bus::CALL_TIMEOUT`]).
//!
//! #EDE-239: an Assistant line lands in the Assistant's ONE window (its
//! page `agent:<id>`, focused or opened, with the press's token); the
//! taskbar's session area stops a chat (`stop`) and answers its waiting
//! card in place (`answer`), as the IDE's Stop and card buttons do.
//!
//! #EDE-267: the shell's voice tray: `voice` is answered on the bus thread
//! from [`crate::ede_voice::voice_board`] (its own board), `voice-act` on the
//! foreground ([`crate::ede_voice::act`]).
//!
//! #EDE-359: the pages the shell draws itself: `doc` is answered on the bus
//! thread from [`crate::ede_docs::doc_board`] (another key first asks the
//! foreground to show it), `doc-event` on the foreground
//! ([`crate::ede_docs::event`]).
//!
//! #EDE-375 (i): in eDE the component answers the shell only over the pair
//! the compositor brokers between them ([`serve_pair`]); the socket file
//! answers a hello, a link and a handover there.

use std::time::Duration;

use api::bus::{Peer, Reply, Request, Role};
use api::holder::Command;
use gpui::App;

/// How long a bus thread waits for the foreground's answer (a client gives
/// up at [`api::bus::CALL_TIMEOUT`]).
const FOREGROUND_TIMEOUT: Duration = Duration::from_millis(1200);

/// What the bus asks of the foreground.
enum Event {
    Open { link: Option<String>, activation_token: Option<String> },
    Holder(api::holder::Command),
    Handover,
    /// #EDE-258: the page of a window key.
    Page { key: String, activation_token: Option<String> },
    /// #EDE-258: the issues for a query, answered on `reply`.
    Search { query: String, reply: flume::Sender<Vec<serde_json::Value>> },
    /// #EDE-258: a line to the viewer's Assistant; `Err` = why not.
    Ask { text: String, activation_token: Option<String>, reply: flume::Sender<Result<(), String>> },
    /// #EDE-239: stop a chat's working sessions; `Err` = why not.
    Stop { root: String, reply: flume::Sender<Result<(), String>> },
    /// #EDE-239: answer a waiting card in place.
    Answer { input: api::sessions::AnswerInput, reply: flume::Sender<Result<(), String>> },
    /// #EDE-267: one of the voice tray's acts.
    VoiceAct { action: String, item: Option<String>, reply: flume::Sender<Result<(), String>> },
    /// #EDE-359: show the page `key` (its document goes on the board).
    Doc { key: String },
    /// #EDE-359: an event of the shown page.
    DocEvent { key: String, event: api::bus::DocEvent, reply: flume::Sender<Result<(), String>> },
}

/// Binds the bus in the app's data directory and serves it for the life of
/// the process. A bind that fails leaves the link socket alone in charge.
pub fn install(role: Role, cx: &mut App) {
    let (tx, rx) = flume::unbounded::<Event>();
    let path = api::bus::socket_path(&api::default_data_dir());
    let handler: api::bus::Handler = std::sync::Arc::new(move |peer: &Peer, request| {
        // #EDE-375 (i): eDE's component answers the shell only over the pair
        // the compositor brokered ([`serve_pair`]); on the socket file, any
        // process of the person's uid, it answers a hello, a link and a
        // handover (refused below) and nothing else.
        if role == Role::Component && SHELL_OVER_PAIR.load(std::sync::atomic::Ordering::SeqCst) && !peer.paired && !socket_file_may_ask(&request) {
            log::info!("[bus] refused pid {} on the socket file: the shell asks over the compositor's pair", peer.pid);
            return Reply::Refused { message: "eDE's shell asks over the pair the compositor brokers".into() };
        }
        let event = match request {
            Request::Hello => return Reply::Hello { version: api::bus::VERSION, pid: std::process::id(), role },
            Request::Open { link, activation_token } => Event::Open { link, activation_token },
            // #EDE-293: the tray's Reconnect runs off the foreground (its
            // own thread): a stuck foreground must not keep it waiting.
            Request::Holder { command: Command::Reconnect } => {
                log::info!("[bus] reconnect asked by pid {}", peer.pid);
                crate::connection_watchdog::reconnect_now();
                return Reply::Done;
            }
            Request::Holder { command } => Event::Holder(command),
            Request::Handover if role == Role::Component => return Reply::Refused { message: "the session's component holds the login".into() },
            Request::Handover => Event::Handover,
            // #EDE-237: what the holder's windows are, held on this bus
            // thread until they change.
            Request::Windows { after } => {
                let (generation, windows) = crate::ede_windows::window_board().wait(after, api::bus::WINDOWS_WAIT);
                return Reply::Windows { generation, app_id: crate::ede_windows::app_id(), windows };
            }
            // #EDE-258: the start menu's feeds, held like the windows.
            Request::Feeds { after } => {
                let (generation, feeds) = crate::ede_feeds::feed_board().wait(after, api::bus::FEEDS_WAIT);
                return Reply::Feeds { generation, feeds };
            }
            // #EDE-267: the voice tray, held on its own board.
            Request::Voice { after } => {
                let (generation, voice) = crate::ede_voice::voice_board().wait(after, api::bus::VOICE_WAIT);
                return Reply::Voice { generation, voice };
            }
            Request::Page { .. } | Request::Search { .. } | Request::Ask { .. } | Request::Stop { .. } | Request::Answer { .. } | Request::VoiceAct { .. } | Request::Doc { .. } | Request::DocEvent { .. }
                if !crate::ede_component::is_component() =>
            {
                return Reply::Refused { message: "only eDE's component opens pages".into() };
            }
            Request::Page { key, .. } if key != ASSISTANT_KEY && crate::ede_windows::screen_of_key(&key).is_none() => {
                return Reply::Refused { message: format!("no page {key}") };
            }
            Request::Page { key, activation_token } => Event::Page { key, activation_token },
            Request::Search { query } => {
                if query.trim().is_empty() {
                    return Reply::Search { issues: Vec::new() };
                }
                let (reply, answer) = flume::bounded(1);
                if tx.send(Event::Search { query, reply }).is_err() {
                    return Reply::Refused { message: "the app is quitting".into() };
                }
                return match answer.recv_timeout(FOREGROUND_TIMEOUT) {
                    Ok(issues) => Reply::Search { issues },
                    Err(_) => Reply::Refused { message: "the search took too long".into() },
                };
            }
            Request::Ask { text, activation_token } => {
                let (reply, answer) = flume::bounded(1);
                return answered(tx.send(Event::Ask { text, activation_token, reply }).is_ok(), &answer);
            }
            Request::Stop { root } => {
                let (reply, answer) = flume::bounded(1);
                return answered(tx.send(Event::Stop { root, reply }).is_ok(), &answer);
            }
            Request::Answer { message_id, decision, answer: text } => {
                let input = api::sessions::AnswerInput { answers: text.as_ref().map(|text| serde_json::json!([text])), message_id, decision, answer: text, ..Default::default() };
                let (reply, answer) = flume::bounded(1);
                return answered(tx.send(Event::Answer { input, reply }).is_ok(), &answer);
            }
            Request::VoiceAct { action, .. } if !api::bus::VOICE_ACTIONS.contains(&action.as_str()) => {
                return Reply::Refused { message: format!("no voice action {action}") };
            }
            Request::VoiceAct { action, item } => {
                let (reply, answer) = flume::bounded(1);
                return answered(tx.send(Event::VoiceAct { action, item, reply }).is_ok(), &answer);
            }
            // #EDE-359: the shown page's document, held like the feeds; a
            // page not shown yet is opened on the foreground first.
            Request::Doc { key, after } => {
                let board = crate::ede_docs::doc_board();
                let after = if board.wants(&key) {
                    if tx.send(Event::Doc { key: key.clone() }).is_err() {
                        return Reply::Refused { message: "the app is quitting".into() };
                    }
                    None
                } else {
                    after
                };
                let (generation, doc) = board.wait(&key, after, api::bus::DOC_WAIT);
                return Reply::Doc { generation, key, doc };
            }
            Request::DocEvent { key, event } => {
                let (reply, answer) = flume::bounded(1);
                return answered(tx.send(Event::DocEvent { key, event, reply }).is_ok(), &answer);
            }
        };
        log::info!("[bus] a request of pid {}", peer.pid);
        match tx.send(event) {
            Ok(()) => Reply::Done,
            Err(_) => Reply::Refused { message: "the app is quitting".into() },
        }
    });
    let _ = HANDLER.set(handler.clone());
    let served = api::bus::serve_handler(&path, handler);
    match served {
        Ok(()) => log::info!("[bus] serving {} as the {role:?}", path.display()),
        Err(err) => {
            log::warn!("[bus] {}: {err}", path.display());
            return;
        }
    }
    // #EDE-258: eDE mode publishes the start menu's feeds.
    crate::ede_feeds::install(cx);
    // #EDE-267: and the voice tray the shell's status icon shows.
    crate::ede_voice::install(cx);
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv_async().await {
            cx.update(|cx| handle(event, cx));
        }
    })
    .detach();
}

/// #EDE-375 (i): the component was started by the compositor (it holds
/// the channel the pair comes over): the shell is answered over the pair
/// only. A component its unit started keeps the bus by uid.
static SHELL_OVER_PAIR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// #EDE-375 (i): see [`SHELL_OVER_PAIR`]; before [`install`].
pub fn answer_shell_over_pair_only() {
    SHELL_OVER_PAIR.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// #EDE-375 (i): what the bus answers (set once [`install`] ran).
static HANDLER: std::sync::OnceLock<api::bus::Handler> = std::sync::OnceLock::new();

/// #EDE-375 (i): what eDE's component answers on the socket file, where
/// any process of the person's uid may ask: who holds the login, a link
/// (as the link socket takes), a standalone app's handover (refused).
fn socket_file_may_ask(request: &Request) -> bool {
    matches!(request, Request::Hello | Request::Open { .. } | Request::Handover)
}

/// #EDE-375 (i): serve the pair `generation` (the app's end, from the
/// compositor's `holder.peer`) as the bus; `false` = no bus here (this
/// process does not hold the login) or an older pair.
pub fn serve_pair(stream: std::os::unix::net::UnixStream, generation: u64) -> bool {
    let Some(handler) = HANDLER.get() else { return false };
    match api::bus::serve_pair(stream, generation, handler.clone()) {
        Ok(()) => {
            log::info!("[bus] serving the shell over pair {generation}");
            true
        }
        Err(e) => {
            log::warn!("[bus] pair {generation}: {e}");
            false
        }
    }
}

/// The bus's reply to a foreground `answer` (`sent` = the event reached it).
fn answered(sent: bool, answer: &flume::Receiver<Result<(), String>>) -> Reply {
    if !sent {
        return Reply::Refused { message: "the app is quitting".into() };
    }
    match answer.recv_timeout(FOREGROUND_TIMEOUT) {
        Ok(Ok(())) => Reply::Done,
        Ok(Err(message)) => Reply::Refused { message },
        Err(_) => Reply::Refused { message: "the app did not answer".into() },
    }
}

fn handle(event: Event, cx: &mut App) {
    match event {
        Event::Open { link, activation_token } => open(link, activation_token, cx),
        Event::Holder(command) => crate::session_holder::run_command(command, cx),
        Event::Handover => {
            log::info!("[bus] eDE's component takes the login over: quitting");
            crate::quit_reason::quit("eDE's component took the login over", cx);
        }
        Event::Page { key, activation_token } => {
            if let Some(token) = activation_token.filter(|token| !token.is_empty()) {
                gpui_linux::hand_activation_token(token);
            }
            cx.activate(true);
            if key == ASSISTANT_KEY {
                with_member_assistant(cx, |assistant, cx| {
                    crate::ede_windows::open_key(&format!("agent:{assistant}"), cx);
                });
            } else {
                crate::ede_windows::open_key(&key, cx);
            }
        }
        Event::Search { query, reply } => {
            let _ = reply.send(crate::ede_feeds::search(&query, cx));
        }
        Event::Ask { text, activation_token, reply } => {
            let _ = reply.send(ask(&text, activation_token, cx));
        }
        Event::Stop { root, reply } => {
            let _ = reply.send(stop(&root, cx));
        }
        Event::Answer { input, reply } => {
            let _ = reply.send(answer(input, cx));
        }
        Event::VoiceAct { action, item, reply } => {
            let _ = reply.send(crate::ede_voice::act(&action, item.as_deref(), cx));
        }
        Event::Doc { key } => crate::ede_docs::show(&key, cx),
        Event::DocEvent { key, event, reply } => {
            let _ = reply.send(crate::ede_docs::event(&key, event, cx));
        }
    }
}

/// #EDE-239: the IDE's Stop on the chat `root`: every working session of
/// its tree (`steer_viewer::stop_sessions`, its toasts on failure).
pub(crate) fn stop(root: &str, cx: &mut App) -> Result<(), String> {
    let working: Vec<String> = crate::session_data::tree_of_root(root, cx).iter().filter(|session| crate::session_data::session_is_working(session)).map(|session| session.id.clone()).collect();
    if working.is_empty() {
        return Err("nothing is working in that chat".into());
    }
    crate::steer_viewer::stop_sessions(working, cx);
    Ok(())
}

/// #EDE-239: a waiting card answered in place (`session_chat::answer_card`:
/// once per card, sealed like the card's own buttons).
pub(crate) fn answer(input: api::sessions::AnswerInput, cx: &mut App) -> Result<(), String> {
    if input.decision.is_none() && input.answer.as_deref().is_none_or(|text| text.trim().is_empty()) {
        return Err("no answer".into());
    }
    if let Some(decision) = input.decision.as_deref().filter(|decision| !matches!(*decision, "approved" | "rejected")) {
        return Err(format!("no decision {decision}"));
    }
    crate::session_chat::answer_card(input, cx);
    Ok(())
}

/// #EDE-258: `text` to the viewer's Assistant, as its chat's composer sends
/// it (`sessions.send({agentId})`, sealed like any send). #EDE-239: the
/// Assistant's one window comes up on it (focused, else opened; it takes the
/// keyboard with the press's token).
fn ask(text: &str, activation_token: Option<String>, cx: &mut App) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("nothing to send".into());
    }
    if let Some(token) = activation_token.filter(|token| !token.is_empty()) {
        gpui_linux::hand_activation_token(token);
    }
    cx.activate(true);
    let text = text.to_string();
    with_member_assistant(cx, move |assistant, cx| {
        crate::chat_actions::send_to_agent(&assistant, &text, cx);
        crate::ede_windows::open_key(&format!("agent:{assistant}"), cx);
    });
    Ok(())
}

/// #EDE-306: the shell's page key for the member's Assistant, resolved here
/// (never the shell's copy of an id, which a Local desktop's store fed).
pub(crate) const ASSISTANT_KEY: &str = "assistant";

/// How long the Assistant waits for the login's store after a Local desktop.
const ASSISTANT_WAIT: Duration = Duration::from_secs(20);
const ASSISTANT_POLL: Duration = Duration::from_millis(250);

/// #EDE-306 (Danny: no active account): the Assistant is the MEMBER's,
/// whatever eDE shows. On a Local desktop the app's store is that desktop's,
/// whose agent is not their Assistant, so the app goes back to the login
/// first; `then` runs with the member's Assistant id once its row syncs.
fn with_member_assistant(cx: &mut App, then: impl FnOnce(String, &mut App) + 'static) {
    if crate::local_desktops::open_id(cx).is_some() {
        if crate::session::beside_local(crate::session::AuthContext::global(cx).auth.signed_in_accounts()).is_none() {
            // No login on this machine: the Local desktop's own agent is all there is.
            if let Some(agent) = crate::session_data::my_assistant_anywhere(None, cx) {
                then(agent.id, cx);
            }
            return;
        }
        log::info!("[bus] the Assistant: back to the login from a Local desktop");
        crate::local_desktops::leave(cx);
    } else if let Some(assistant) = member_assistant_id(cx) {
        then(assistant, cx);
        return;
    }
    cx.spawn(async move |cx| {
        let mut waited = Duration::ZERO;
        while waited < ASSISTANT_WAIT {
            cx.background_executor().timer(ASSISTANT_POLL).await;
            waited += ASSISTANT_POLL;
            if let Some(assistant) = cx.update(member_assistant_id) {
                cx.update(|cx| then(assistant, cx));
                return;
            }
        }
        log::warn!("[bus] the Assistant: no Assistant of the login after {ASSISTANT_WAIT:?}");
    })
    .detach();
}

/// The member's Assistant while the store is the login's (none on a Local
/// desktop: its agent is that desktop's).
pub(crate) fn member_assistant_id(cx: &mut App) -> Option<String> {
    if crate::local_desktops::open_id(cx).is_some() {
        return None;
    }
    crate::session_data::my_assistant_anywhere(None, cx).filter(|assistant| assistant.team_id.is_some()).map(|assistant| assistant.id)
}

/// A link (or none: a window) lands in a window that comes to the front
/// with the press's token.
fn open(link: Option<String>, activation_token: Option<String>, cx: &mut App) {
    if let Some(token) = activation_token.filter(|token| !token.is_empty()) {
        gpui_linux::hand_activation_token(token);
    }
    cx.activate(true);
    // #EDE-237: in eDE mode the link lands on its page's own window.
    if crate::ede_component::is_component() {
        crate::ede_windows::open_from_bus(link, cx);
        return;
    }
    match crate::os_notifications::shell_window(cx) {
        Some(window) => {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
        None => {
            crate::window_hooks::request_shell_window(cx);
        }
    }
    if let Some(link) = link {
        crate::handle_open_urls(vec![link], cx);
    }
}
