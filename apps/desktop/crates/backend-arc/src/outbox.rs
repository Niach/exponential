//! What the hub sends, one ordered queue per phone: chat messages must not
//! overtake each other, and a phone that doesn't answer holds up nobody
//! else (a send to it takes many seconds to fail).
//!
//! Once a phone is gone nothing more is tried: what was still on its way is
//! reported as [`Input::Undelivered`], so the hub can give an answer again
//! when the phone is back (amendments 27).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use arc_proto::relay::Channel;
use tokio::sync::{mpsc, watch};

use crate::hub::{Input, Output};
use crate::net::Net;

type Sending<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Delivers one message.
pub trait Deliver: Send + Sync + 'static {
    /// `false` = a chat message the phone did not get.
    fn deliver(&self, out: Output) -> Sending<bool>;
    /// The phone is gone and a send to it was cut off.
    fn forget(&self, phone: String) -> Sending<()>;
}

impl Deliver for Arc<Net> {
    fn deliver(&self, out: Output) -> Sending<bool> {
        let net = self.clone();
        Box::pin(async move { net.send(out).await })
    }
    fn forget(&self, phone: String) -> Sending<()> {
        let net = self.clone();
        Box::pin(async move { Net::forget(&net, &phone).await })
    }
}

struct Queue {
    tx: mpsc::UnboundedSender<Output>,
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
        let Output::Send { to, .. } = &out;
        if !self.phones.contains_key(to) {
            let (tx, rx) = mpsc::unbounded_channel();
            let (here, gone) = watch::channel(());
            self.rt
                .spawn(run(to.clone(), rx, gone, self.net.clone(), self.hub.clone()));
            self.phones.insert(to.clone(), Queue { tx, _here: here });
        }
        let _ = self.phones[to].tx.send(out);
    }

    /// `phone`'s connection closed.
    pub fn gone(&mut self, phone: &str) {
        self.phones.remove(phone);
    }
}

async fn run(
    phone: String,
    mut rx: mpsc::UnboundedReceiver<Output>,
    mut gone: watch::Receiver<()>,
    net: Arc<dyn Deliver>,
    hub: flume::Sender<Input>,
) {
    let mut cut = false;
    while let Some(out) = rx.recv().await {
        let Output::Send { channel, bytes, .. } = &out;
        // Sound that is late is of no use.
        let kept = (*channel == Channel::Chat).then(|| bytes.clone());
        let arrived = !cut
            && tokio::select! {
                biased;
                _ = gone.changed() => {
                    cut = true;
                    false
                }
                arrived = net.deliver(out) => arrived,
            };
        if let Some(bytes) = kept.filter(|_| !arrived) {
            let to = phone.clone();
            let _ = hub.send(Input::Undelivered { to, bytes });
        }
    }
    if cut {
        net.forget(phone).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// `dead` never answers; every other phone gets everything.
    #[derive(Default)]
    struct Phones {
        got: Mutex<Vec<(String, Vec<u8>)>>,
        dead: Mutex<Option<String>>,
        forgotten: Mutex<Vec<String>>,
    }

    impl Deliver for Arc<Phones> {
        fn deliver(&self, out: Output) -> Sending<bool> {
            let me = self.clone();
            Box::pin(async move {
                let Output::Send { to, bytes, .. } = out;
                if me.dead.lock().unwrap().as_ref() == Some(&to) {
                    std::future::pending::<()>().await;
                }
                me.got.lock().unwrap().push((to, bytes));
                true
            })
        }
        fn forget(&self, phone: String) -> Sending<()> {
            self.forgotten.lock().unwrap().push(phone);
            Box::pin(async {})
        }
    }

    fn msg(to: &str, n: u8, channel: Channel) -> Output {
        let (to, bytes) = (to.to_string(), vec![n]);
        Output::Send { to, channel, bytes }
    }

    fn until(what: &str, ok: impl Fn() -> bool) {
        for _ in 0..1000 {
            if ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{what}");
    }

    #[test]
    fn a_dead_phone_holds_up_nobody_and_its_messages_come_back() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let phones = Arc::new(Phones::default());
        *phones.dead.lock().unwrap() = Some("a".into());
        let (tx, hub) = flume::unbounded();
        let mut out = Outbox::new(rt.handle().clone(), Arc::new(phones.clone()), tx);
        out.send(msg("a", 1, Channel::Chat));
        out.send(msg("a", 2, Channel::Call));
        out.send(msg("a", 3, Channel::Chat));
        for n in 0..50 {
            out.send(msg("b", n, Channel::Chat));
        }
        let of_b = || phones.got.lock().unwrap().clone();
        until("b gets its messages", || of_b().len() == 50);
        assert!(of_b().iter().enumerate().all(|(i, (to, m))| to == "b" && m[0] == i as u8), "in order");
        assert!(hub.is_empty());

        out.gone("a");
        for n in [1, 3] {
            let Ok(Input::Undelivered { to, bytes }) = hub.recv_timeout(Duration::from_secs(5)) else {
                panic!("undelivered {n}")
            };
            assert_eq!((to.as_str(), bytes), ("a", vec![n]));
        }
        until("the cut call is forgotten", || *phones.forgotten.lock().unwrap() == ["a"]);

        // It is back.
        *phones.dead.lock().unwrap() = None;
        out.send(msg("a", 4, Channel::Chat));
        until("a gets the new one", || of_b().last() == Some(&("a".into(), vec![4])));
        assert!(hub.is_empty());
    }
}
