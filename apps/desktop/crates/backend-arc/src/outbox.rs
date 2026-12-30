//! What the hub sends, one ordered queue per phone: messages must not
//! overtake each other, and a phone that doesn't answer holds up nobody
//! else (a send to it takes many seconds to fail).
//!
//! Speech waits in the same queue (#ARC-128), so it also keeps its place among
//! the messages. A queue goes out in runs of up to [`RUN`]: acknowledged one by
//! one, 50 packets of speech a second don't fit on a slow path.
//!
//! Once a phone is gone nothing more is tried: the messages that were still on
//! their way are reported as [`Input::Undelivered`], so the hub can give an
//! answer again when the phone is back (amendments 27). Speech never is.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_proto::relay::Channel;
use enet_core::ChatMessage;
use tokio::sync::{mpsc, watch};

use crate::hub::{Input, Output};
use crate::net::Net;

/// Messages of one run: 0.64 s of speech. A run can't be taken back, so this
/// is also what a new question may have to wait behind.
pub const RUN: usize = 32;
/// And its bytes, unless a single message is bigger: a run of screens would
/// hold up the speech behind it.
const RUN_BYTES: usize = 64 * 1024;
/// Speech older than this isn't sent any more: it goes out at most 3 s ahead
/// (`arc_audio::TTS_LEAD`), so the ARC has long been silent.
const LATE: Duration = Duration::from_secs(5);

type Sending<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What became of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    /// All of it arrived.
    All,
    /// The link broke on the way: what didn't arrive may go once more.
    Cut,
    /// The phone can't be reached.
    Nowhere,
}

/// Delivers one phone's messages.
pub trait Deliver: Send + Sync + 'static {
    /// `run` in this order; `arrived` counts them, also if this is dropped.
    fn deliver(&self, to: String, run: Vec<ChatMessage>, arrived: Arc<AtomicUsize>) -> Sending<Went>;
}

impl Deliver for Arc<Net> {
    fn deliver(&self, to: String, run: Vec<ChatMessage>, arrived: Arc<AtomicUsize>) -> Sending<Went> {
        let net = self.clone();
        Box::pin(async move { net.send(&to, &run, &arrived).await })
    }
}

enum Ask {
    Send(Item),
    /// The speech still waiting is of no use any more.
    Quiet,
}

struct Item {
    /// Stays the same when it goes again: the phone knows it by its id.
    message: ChatMessage,
    speech: bool,
    at: Instant,
    /// It was in a run whose link broke.
    again: bool,
}

impl Item {
    fn is_late(&self) -> bool {
        self.speech && self.at.elapsed() >= LATE
    }
}

struct Queue {
    tx: mpsc::UnboundedSender<Ask>,
    /// Dropped with the queue: what is left in it is not sent any more.
    _here: watch::Sender<()>,
}

pub struct Outbox {
    rt: tokio::runtime::Handle,
    net: Arc<dyn Deliver>,
    hub: flume::Sender<Input>,
    phones: HashMap<String, Queue>,
}

impl Outbox {
    pub fn new(rt: tokio::runtime::Handle, net: Arc<dyn Deliver>, hub: flume::Sender<Input>) -> Self {
        Outbox {
            rt,
            net,
            hub,
            phones: HashMap::new(),
        }
    }

    pub fn send(&mut self, out: Output) {
        let Output::Send { to, channel, bytes } = out;
        if !self.phones.contains_key(&to) {
            let (tx, rx) = mpsc::unbounded_channel();
            let (here, gone) = watch::channel(());
            self.rt
                .spawn(run(to.clone(), rx, gone, self.net.clone(), self.hub.clone()));
            self.phones.insert(to.clone(), Queue { tx, _here: here });
        }
        let _ = self.phones[&to].tx.send(Ask::Send(Item {
            message: ChatMessage::new(bytes),
            speech: channel == Channel::Call,
            at: Instant::now(),
            again: false,
        }));
    }

    /// The answer `phone` relays was ended: what is still queued of its speech
    /// is dropped, and the next messages don't wait behind it.
    pub fn quiet(&mut self, phone: &str) {
        if let Some(queue) = self.phones.get(phone) {
            let _ = queue.tx.send(Ask::Quiet);
        }
    }

    /// `phone`'s connection closed.
    pub fn gone(&mut self, phone: &str) {
        self.phones.remove(phone);
    }
}

fn take(queue: &mut VecDeque<Item>, ask: Ask) {
    match ask {
        Ask::Send(item) => queue.push_back(item),
        Ask::Quiet => queue.retain(|item| !item.speech),
    }
}

/// How many of `queue` go out together.
fn run_of(queue: &VecDeque<Item>) -> usize {
    let mut bytes = 0;
    let fits = queue.iter().take(RUN).take_while(|item| {
        bytes += item.message.body.len();
        bytes <= RUN_BYTES
    });
    fits.count().max(1)
}

async fn run(
    phone: String,
    mut rx: mpsc::UnboundedReceiver<Ask>,
    mut gone: watch::Receiver<()>,
    net: Arc<dyn Deliver>,
    hub: flume::Sender<Input>,
) {
    let lost = |item: Item| {
        if !item.speech {
            let to = phone.clone();
            let _ = hub.send(Input::Undelivered { to, bytes: item.message.body });
        }
    };
    let mut queue = VecDeque::new();
    loop {
        if queue.is_empty() {
            let Some(ask) = rx.recv().await else { return };
            take(&mut queue, ask);
        }
        while let Ok(ask) = rx.try_recv() {
            take(&mut queue, ask);
        }
        queue.retain(|item| !item.is_late());
        if queue.is_empty() {
            continue;
        }
        let n = run_of(&queue);
        let messages = queue.iter().take(n).map(|item| item.message.clone()).collect();
        let arrived = Arc::new(AtomicUsize::new(0));
        let went = tokio::select! {
            biased;
            _ = gone.changed() => None,
            went = net.deliver(phone.clone(), messages, arrived.clone()) => Some(went),
        };
        let arrived = if went == Some(Went::All) { n } else { arrived.load(Ordering::SeqCst).min(n) };
        queue.drain(..arrived);
        let left = n - arrived;
        match went {
            Some(Went::All) => {}
            Some(Went::Cut) => {
                let rest: Vec<Item> = queue.drain(..left).collect();
                for mut item in rest.into_iter().rev() {
                    if item.again {
                        lost(item);
                    } else {
                        item.again = true;
                        queue.push_front(item);
                    }
                }
            }
            Some(Went::Nowhere) => queue.drain(..left).for_each(&lost),
            None => break,
        }
    }
    // The phone is gone.
    while let Some(ask) = rx.recv().await {
        take(&mut queue, ask);
    }
    queue.drain(..).for_each(lost);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Phones that get everything, but for what the test set.
    #[derive(Default)]
    struct Phones {
        got: Mutex<Vec<(String, u8)>>,
        runs: Mutex<Vec<usize>>,
        /// The ids of each run, arrived or not.
        ids: Mutex<Vec<Vec<[u8; 16]>>>,
        /// After this many messages it never answers again.
        dead: Mutex<HashMap<String, usize>>,
        /// The link breaks after this many of the next run, once each.
        cuts: Mutex<Vec<usize>>,
        nowhere: Mutex<bool>,
    }

    impl Deliver for Arc<Phones> {
        fn deliver(&self, to: String, run: Vec<ChatMessage>, arrived: Arc<AtomicUsize>) -> Sending<Went> {
            let me = self.clone();
            Box::pin(async move {
                if *me.nowhere.lock().unwrap() {
                    return Went::Nowhere;
                }
                me.runs.lock().unwrap().push(run.len());
                me.ids.lock().unwrap().push(run.iter().map(|message| message.id).collect());
                let cut = me.cuts.lock().unwrap().pop();
                for (i, message) in run.iter().enumerate() {
                    if cut == Some(i) {
                        return Went::Cut;
                    }
                    let left = me.dead.lock().unwrap().get_mut(&to).map(|left| std::mem::replace(left, left.saturating_sub(1)));
                    if left == Some(0) {
                        std::future::pending::<()>().await;
                    }
                    me.got.lock().unwrap().push((to.clone(), message.body[0]));
                    arrived.fetch_add(1, Ordering::SeqCst);
                }
                Went::All
            })
        }
    }

    struct Rig {
        rt: tokio::runtime::Runtime,
        phones: Arc<Phones>,
        hub: flume::Receiver<Input>,
        out: Outbox,
    }

    fn rig() -> Rig {
        // One thread: the queue only runs while the test waits.
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let phones = Arc::new(Phones::default());
        let (tx, hub) = flume::unbounded();
        let out = Outbox::new(rt.handle().clone(), Arc::new(phones.clone()), tx);
        Rig { rt, phones, hub, out }
    }

    impl Rig {
        fn chat(&mut self, to: &str, n: u8) {
            self.say(to, n, Channel::Chat);
        }
        fn speech(&mut self, to: &str, n: u8) {
            self.say(to, n, Channel::Call);
        }
        fn say(&mut self, to: &str, n: u8, channel: Channel) {
            self.out.send(Output::Send { to: to.into(), channel, bytes: vec![n] });
        }
        fn settle(&self) {
            self.rt.block_on(async { tokio::time::sleep(Duration::from_millis(20)).await });
        }
        fn got(&self, phone: &str) -> Vec<u8> {
            self.phones.got.lock().unwrap().iter().filter(|(to, _)| to == phone).map(|(_, n)| *n).collect()
        }
        fn undelivered(&self) -> Vec<u8> {
            self.hub
                .try_iter()
                .map(|input| match input {
                    Input::Undelivered { bytes, .. } => bytes[0],
                    _ => panic!("only undelivered"),
                })
                .collect()
        }
    }

    #[test]
    fn a_dead_phone_holds_up_nobody_and_its_messages_come_back() {
        let mut r = rig();
        r.phones.dead.lock().unwrap().insert("a".into(), 1);
        r.chat("a", 0);
        r.chat("a", 1);
        r.speech("a", 2);
        r.chat("a", 3);
        (0..50).for_each(|n| r.chat("b", n));
        r.settle();
        assert_eq!(r.got("b"), (0..50).collect::<Vec<_>>(), "in order");
        assert!(r.undelivered().is_empty());

        r.chat("a", 4);
        r.out.gone("a");
        r.settle();
        assert_eq!(r.undelivered(), [1, 3, 4], "not what arrived, and never speech");

        // It is back.
        r.phones.dead.lock().unwrap().clear();
        r.chat("a", 5);
        r.settle();
        assert_eq!(r.got("a"), [0, 5]);
        assert!(r.undelivered().is_empty());
    }

    #[test]
    fn speech_and_messages_go_out_in_order_in_runs() {
        let mut r = rig();
        r.chat("a", 0);
        (1..100).for_each(|n| r.speech("a", n));
        r.chat("a", 100);
        r.settle();
        assert_eq!(r.got("a"), (0..=100).collect::<Vec<_>>());
        assert_eq!(*r.phones.runs.lock().unwrap(), [RUN, RUN, RUN, 5]);
    }

    #[test]
    fn a_big_message_goes_alone() {
        let item = |len| Item { message: ChatMessage::new(vec![0; len]), speech: false, at: Instant::now(), again: false };
        assert_eq!(run_of(&[item(RUN_BYTES + 1), item(1)].into()), 1);
        assert_eq!(run_of(&[item(1), item(RUN_BYTES), item(1)].into()), 1);
        assert_eq!(run_of(&[item(1), item(1)].into()), 2);
    }

    #[test]
    fn what_a_broken_link_kept_goes_once_more() {
        let mut r = rig();
        *r.phones.cuts.lock().unwrap() = vec![2];
        (0..4).for_each(|n| r.speech("a", n));
        r.chat("a", 4);
        r.settle();
        assert_eq!(r.got("a"), [0, 1, 2, 3, 4]);
        assert!(r.undelivered().is_empty());
        {
            let ids = r.phones.ids.lock().unwrap();
            assert_eq!(ids[1], ids[0][2..], "the same messages: the phone may have had them");
        }

        // Broken twice: the message is given back, the speech is gone.
        *r.phones.cuts.lock().unwrap() = vec![0, 0];
        r.speech("a", 5);
        r.chat("a", 6);
        r.settle();
        r.chat("a", 7);
        r.settle();
        assert_eq!(r.got("a"), [0, 1, 2, 3, 4, 7]);
        assert_eq!(r.undelivered(), [6]);

        *r.phones.nowhere.lock().unwrap() = true;
        r.speech("a", 8);
        r.chat("a", 9);
        r.settle();
        assert_eq!(r.undelivered(), [9]);
    }

    #[test]
    fn an_ended_answer_is_dropped_and_nothing_waits_behind_it() {
        let mut r = rig();
        r.chat("a", 0);
        (1..100).for_each(|n| r.speech("a", n));
        r.chat("a", 100);
        r.out.quiet("a");
        r.speech("a", 101);
        r.settle();
        assert_eq!(r.got("a"), [0, 100, 101]);
        assert!(r.undelivered().is_empty());
    }

    #[test]
    fn old_speech_is_not_sent_any_more() {
        let old = Instant::now().checked_sub(LATE).expect("the clock runs long enough");
        let item = |speech, at| Item { message: ChatMessage::new(vec![]), speech, at, again: false };
        assert!(item(true, old).is_late());
        assert!(!item(true, Instant::now()).is_late());
        assert!(!item(false, old).is_late());
    }
}
