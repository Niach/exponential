//! The neutral adapter interface (#EDE-316, design v2 §4.3) with the one
//! adapter this crate has: an in-memory one, for tests only.

use std::{collections::BTreeMap, sync::Mutex};

use ede_secrets::{
    adapter::*,
    policy::{testing, ClearedAction, Consumer, Destination, ItemRef},
};

/// An in-memory backend: items with a value each, a fixed channel and
/// capability set, so the same backend can be served several ways.
struct Memory {
    backend: &'static str,
    name: &'static str,
    channel: ValueChannel,
    caps: Capabilities,
    state: BackendState,
    items: BTreeMap<String, (ItemMeta, Vec<u8>)>,
    signed: Mutex<Vec<Vec<u8>>>,
}

impl Memory {
    fn new(backend: &'static str, name: &'static str, channel: ValueChannel, caps: &[Capability]) -> Self {
        let mut items = BTreeMap::new();
        let login = ItemMeta { id: ItemId("e1".into()), name: "Forge".into(), kind: ItemKind::Login, folder: vec!["Work".into()], hosts: vec!["forge.example".into()], user: Some("dev".into()) };
        items.insert("e1".into(), (login, b"value-for-tests".to_vec()));
        let key = ItemMeta { id: ItemId("k1".into()), name: "deploy key".into(), kind: ItemKind::SshKey, folder: vec![], hosts: vec![], user: None };
        items.insert("k1".into(), (key, Vec::new()));
        Self { backend, name, channel, caps: caps.iter().copied().collect(), state: BackendState::Open, items, signed: Mutex::new(Vec::new()) }
    }

    fn need(&self, cap: Capability) -> Result<(), AdapterError> {
        if !self.caps.contains(&cap) {
            return Err(AdapterError::Unsupported(cap));
        }
        if self.state != BackendState::Open {
            return Err(AdapterError::Unavailable(self.state.clone()));
        }
        Ok(())
    }
}

impl Adapter for Memory {
    fn info(&self) -> AdapterInfo {
        AdapterInfo { backend: BackendId(self.backend.into()), kind: BackendKind::Keepass, name: self.name.into() }
    }
    fn capabilities(&self) -> Capabilities {
        self.caps.clone()
    }
    fn value_channel(&self) -> ValueChannel {
        self.channel
    }
    fn state(&self) -> BackendState {
        self.state.clone()
    }
    fn list(&self) -> Result<Vec<ItemMeta>, AdapterError> {
        self.need(Capability::List)?;
        Ok(self.items.values().map(|(m, _)| m.clone()).collect())
    }
    fn use_item(&self, cleared: Handover, sink: &mut dyn Sink) -> Result<(), AdapterError> {
        let ClearedAction::Use(op) = cleared.action() else {
            return Err(AdapterError::Unsupported(Capability::Sign));
        };
        self.need(op.capability())?;
        let id = cleared.item();
        if cleared.backend().0 != self.backend {
            return Err(AdapterError::NotFound(id.clone()));
        }
        let (_, value) = self.items.get(&id.0).ok_or_else(|| AdapterError::NotFound(id.clone()))?;
        sink.accept(Field::Password, Secret::new(value.clone()))?;
        Ok(())
    }
    fn sign(&self, cleared: Handover) -> Result<Signature, AdapterError> {
        self.need(Capability::Sign)?;
        let ClearedAction::Sign(data) = cleared.action() else {
            return Err(AdapterError::Unsupported(Capability::UseLogin));
        };
        let id = cleared.item();
        self.items.get(&id.0).ok_or_else(|| AdapterError::NotFound(id.clone()))?;
        self.signed.lock().unwrap().push(data.to_vec());
        Ok(Signature(data.iter().rev().copied().collect()))
    }
}

fn item(backend: &str, id: &str) -> ItemRef {
    ItemRef { backend: BackendId(backend.into()), id: ItemId(id.into()) }
}

/// A handover for calling an adapter directly (its own tests).
fn cleared(backend: &str, id: &str, action: ClearedAction) -> Handover {
    testing::handover(testing::person(), item(backend, id), action, Destination::Pipe)
}

fn use_(id: &str, op: UseOp) -> Handover {
    cleared("vault", id, ClearedAction::Use(op))
}

/// The registry's use, as the policy's handover calls it.
fn via(registry: &Registry, consumer: Consumer, backend: &str, id: &str, action: ClearedAction, destination: Destination, sink: &mut dyn Sink) -> Result<(), AdapterError> {
    testing::registry_use(registry, consumer, item(backend, id), action, destination, sink)
}

struct Collect(Vec<(Field, Secret)>);

impl Sink for Collect {
    fn destination(&self) -> Destination {
        Destination::Pipe
    }
    fn accept(&mut self, field: Field, value: Secret) -> Result<(), SinkError> {
        self.0.push((field, value));
        Ok(())
    }
}

struct Refuse;

impl Sink for Refuse {
    fn destination(&self) -> Destination {
        Destination::Pipe
    }
    fn accept(&mut self, _: Field, _: Secret) -> Result<(), SinkError> {
        Err(SinkError::Closed)
    }
}

#[test]
fn capabilities_spell_as_the_design() {
    let spelled: Vec<&str> = Capability::ALL.iter().map(|c| c.as_str()).collect();
    assert_eq!(spelled, ["list", "use:login", "use:totp", "use:passkey", "sign", "put", "edit", "merge", "unlock"]);
    for c in Capability::ALL {
        assert_eq!(Capability::parse(c.as_str()), Some(c));
    }
    assert_eq!(Capability::parse("use"), None);
}

#[test]
fn channels_order_safest_first() {
    assert!(ValueChannel::Sealed < ValueChannel::Screen && ValueChannel::Screen < ValueChannel::Clipboard);
}

#[test]
fn a_secret_prints_nothing() {
    let secret = Secret::new(b"hunter-test-value".to_vec());
    assert_eq!(format!("{secret:?}"), "Secret");
    assert_eq!(format!("{:?}", (Field::Password, &secret)), "(Password, Secret)");
    let credentials = ede_secrets::sync::Credentials { password: Secret::new(b"x".to_vec()), key_file: None };
    assert_eq!(format!("{credentials:?}"), "Credentials { password: Secret, key_file: None }");
    assert_eq!(secret.expose(), b"hunter-test-value");
}

#[test]
fn list_is_metadata_and_use_goes_to_the_sink() {
    let adapter = Memory::new("vault", "KeePassXC", ValueChannel::Sealed, &[Capability::List, Capability::UseLogin, Capability::Sign]);
    let items = adapter.list().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].hosts, ["forge.example"]);

    let mut sink = Collect(Vec::new());
    let returned: () = adapter.use_item(use_("e1", UseOp::Login), &mut sink).unwrap();
    assert_eq!(returned, ());
    assert_eq!(sink.0.len(), 1);
    assert_eq!(sink.0[0].1.expose(), b"value-for-tests");

    assert_eq!(adapter.use_item(use_("e1", UseOp::Totp), &mut sink), Err(AdapterError::Unsupported(Capability::UseTotp)));
    assert_eq!(adapter.use_item(use_("nope", UseOp::Login), &mut sink), Err(AdapterError::NotFound(ItemId("nope".into()))));
    assert_eq!(adapter.use_item(use_("e1", UseOp::Login), &mut Refuse), Err(AdapterError::Sink(SinkError::Closed)));
    assert_eq!(adapter.use_item(cleared("keyring", "e1", ClearedAction::Use(UseOp::Login)), &mut sink), Err(AdapterError::NotFound(ItemId("e1".into()))), "another backend's item");

    assert_eq!(adapter.sign(cleared("vault", "k1", ClearedAction::Sign(b"abc".to_vec()))).unwrap(), Signature(b"cba".to_vec()));
    assert_eq!(UseOp::Passkey { request: vec![1] }.capability(), Capability::UsePasskey);
}

#[test]
fn a_locked_backend_answers_nothing() {
    let mut adapter = Memory::new("vault", "KeePassXC", ValueChannel::Sealed, &[Capability::List]);
    adapter.state = BackendState::Locked;
    assert_eq!(adapter.list(), Err(AdapterError::Unavailable(BackendState::Locked)));
}

#[test]
fn the_registry_picks_the_safest_adapter_with_the_capability() {
    let vault = BackendId("vault".into());
    let mut registry = Registry::new();
    // A GUI wrapper that can do everything through the clipboard, a CLI
    // through the screen, the app's protocol sealed but without `edit`.
    registry.add(Box::new(Memory::new("vault", "wrapper", ValueChannel::Clipboard, &Capability::ALL)));
    registry.add(Box::new(Memory::new("vault", "cli", ValueChannel::Screen, &[Capability::UseLogin, Capability::UseTotp, Capability::Merge])));
    registry.add(Box::new(Memory::new("vault", "protocol", ValueChannel::Sealed, &[Capability::List, Capability::UseLogin, Capability::UsePasskey])));
    registry.add(Box::new(Memory::new("keyring", "secret service", ValueChannel::Sealed, &[Capability::List, Capability::Edit])));

    let pick = |c| registry.pick(&vault, c).map(|a| a.info().name);
    assert_eq!(pick(Capability::UseLogin).as_deref(), Some("protocol"));
    assert_eq!(pick(Capability::UseTotp).as_deref(), Some("cli"));
    assert_eq!(pick(Capability::Merge).as_deref(), Some("cli"));
    assert_eq!(pick(Capability::Edit).as_deref(), Some("wrapper"), "the keyring's sealed `edit` is another backend's");
    assert_eq!(registry.pick(&BackendId("gpg".into()), Capability::Sign).map(|a| a.info().name), None);

    assert_eq!(registry.backends(), [vault.clone(), BackendId("keyring".into())]);
    assert_eq!(registry.for_backend(&vault).count(), 3);

    let mut sink = Collect(Vec::new());
    let person = testing::person;
    via(&registry, person(), "vault", "e1", ClearedAction::Use(UseOp::Login), Destination::Pipe, &mut sink).unwrap();
    assert_eq!(sink.0.len(), 1);
    assert_eq!(via(&registry, person(), "gpg", "k1", ClearedAction::Use(UseOp::Login), Destination::Pipe, &mut sink), Err(AdapterError::Unsupported(Capability::UseLogin)));
    assert_eq!(testing::registry_sign(&registry, person(), item("vault", "k1"), ClearedAction::Use(UseOp::Login)), Err(AdapterError::Unsupported(Capability::Sign)));
    // What the registry shows cannot use or sign: an AdapterView has no such call.
    assert_eq!(registry.adapters().map(|a| a.info().name).count(), 4);
}

#[test]
fn the_registry_hands_over_to_the_named_sink_and_sealed_to_agents() {
    let mut registry = Registry::new();
    registry.add(Box::new(Memory::new("vault", "wrapper", ValueChannel::Clipboard, &[Capability::UseLogin, Capability::Sign])));
    let mut sink = Collect(Vec::new());
    // A sink for another destination.
    let fill = Destination::Fill { space: 2, field: "login.password".into() };
    assert_eq!(via(&registry, testing::person(), "vault", "e1", ClearedAction::Use(UseOp::Login), fill, &mut sink), Err(AdapterError::WrongSink));
    assert!(sink.0.is_empty());
    // The person may be served through the clipboard wrapper; an agent not.
    via(&registry, testing::person(), "vault", "e1", ClearedAction::Use(UseOp::Login), Destination::Pipe, &mut sink).unwrap();
    let agent = Consumer::from_channel("session", Some("s1"), None).unwrap();
    assert_eq!(via(&registry, agent.clone(), "vault", "e1", ClearedAction::Use(UseOp::Login), Destination::Pipe, &mut sink), Err(AdapterError::Unsupported(Capability::UseLogin)));
    assert_eq!(testing::registry_sign(&registry, agent, item("vault", "k1"), ClearedAction::Sign(b"x".to_vec())), Err(AdapterError::Unsupported(Capability::Sign)));
    assert_eq!(sink.0.len(), 1);
}

#[test]
fn adapter_and_sink_errors_carry_no_text() {
    // Closed lists: a value cannot be formatted into them.
    assert_eq!(format!("{}", AdapterError::Sink(SinkError::Refused)), "the sink refused the value");
    assert_eq!(format!("{}", AdapterError::Backend(BackendFailure::Refused)), "the backend refused");
    assert_eq!(format!("{}", AdapterError::Unavailable(BackendState::NeedsAttention { reason: Attention::Association })), "the backend is not open (NeedsAttention { reason: Association })");
}

#[test]
fn a_tie_goes_to_the_adapter_added_first() {
    let vault = BackendId("vault".into());
    let mut registry = Registry::new();
    registry.add(Box::new(Memory::new("vault", "first", ValueChannel::Sealed, &[Capability::List])));
    registry.add(Box::new(Memory::new("vault", "second", ValueChannel::Sealed, &[Capability::List])));
    assert_eq!(registry.pick(&vault, Capability::List).map(|a| a.info().name).as_deref(), Some("first"));
}
