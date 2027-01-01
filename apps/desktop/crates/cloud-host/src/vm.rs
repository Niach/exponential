//! One box's VMs: create, suspend (full snapshot), resume (UFFD or file
//! restore + the vsock "resumed" ping; a broken snapshot cold-boots from the
//! overlay), reset (a new disk), delete, the balloon, the egress throttle and
//! metering. Every machine effect goes through [`Platform`].
//!
//! A VMM that ends by itself (a crash, a reboot inside the guest, a reboot of
//! the box) leaves a VM without memory but with its disk: it is `Suspended`
//! without a snapshot, and the next resume cold-boots it. One that keeps
//! ending is `Failed`; its disk is kept too, and a resume tries again. Only
//! reset, delete and a restored backup ever replace a disk.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::abuse::{self, AuditEvent, Step, WatchState};
use crate::config::{rel, Encryption, HostConfig, Launch, Network, Restore};
use crate::fc_api::Fc;
use crate::guest_contract::{self, MmdsDocument, VsockMessage, CONTRACT_VERSION, RESUME_ACK_TIMEOUT_MS, RESUME_VSOCK_PORT};
use crate::jail;
use crate::network::{self, Slot, TAP};
use crate::platform::{Cmd, Platform};
use crate::secret::Secret;
use crate::storage;
use crate::tier::{Tier, THROTTLED_MBIT};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VmState {
    Creating,
    Running,
    Suspended,
    Resetting,
    Failed,
}

/// Counters for one billing period; the server owns the period and asks
/// for a new one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    /// Wall time in `running` this period (finished stretches).
    pub running_ms: u64,
    /// Start of the current running stretch.
    pub running_since_ms: Option<u64>,
    /// Bytes the guest sent out this period.
    pub egress_bytes: u64,
    /// The netns counter at the last read (it restarts with the netns).
    pub egress_counter_last: u64,
    /// When the VMM was last seen alive: the running stretch counts up to
    /// here, so time a dead VM was not noticed is never counted.
    #[serde(default)]
    pub alive_at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VmRecord {
    pub id: String,
    pub tier: Tier,
    pub image_version: String,
    pub slot: u32,
    pub state: VmState,
    /// The VMM's pid (ours; killed by pid only).
    pub pid: Option<u32>,
    /// The process that pid was ([`Platform::process_mark`]): after a reboot
    /// of the box the number may be somebody else's.
    #[serde(default)]
    pub pid_mark: Option<String>,
    /// The MMDS document WITHOUT the install token (never persisted).
    pub mmds: MmdsDocument,
    pub meter: Meter,
    pub throttled: bool,
    pub snapshot_at_ms: Option<u64>,
    /// Resumes that fell back to a cold boot (broken snapshot, new image).
    pub cold_boots: u32,
    /// The server says a session of this device is busy (a running turn or
    /// background tasks): the miner watchdog leaves it alone.
    #[serde(default)]
    pub session_busy: bool,
    /// The miner watchdog's state ([`abuse`]).
    #[serde(default)]
    pub watch: WatchState,
    /// The last finished backup (#EXP-2368).
    #[serde(default)]
    pub backup_at_ms: Option<u64>,
    /// The disk holds a system that has booted: a failed VM with one can be
    /// resumed. Not while a create, a restore or a reset makes a new disk.
    #[serde(default)]
    pub disk_ready: bool,
    /// The disk's mapping could not be closed yet.
    #[serde(default)]
    pub disk_left_open: bool,
    /// This daemon paused it (a snapshot, a disk copy): one that ends in
    /// between leaves it to the next to let it run on.
    #[serde(default)]
    pub paused: bool,
    /// Its memory comes page by page from this daemon ([`Restore::Uffd`]):
    /// it cannot run on without it.
    #[serde(default)]
    pub lazy_memory: bool,
    /// When its VMM ended by itself lately ([`ENDS_MAX`]).
    #[serde(default)]
    pub ends_ms: Vec<u64>,
}

/// A VM whose VMM ends more often than this within [`ENDS_WITHIN_MS`] is
/// failed: it is not started again by itself.
pub const ENDS_MAX: usize = 5;
pub const ENDS_WITHIN_MS: u64 = 30 * 60_000;

/// What the scheduler sends for a create.
#[derive(Debug, Clone)]
pub struct CreateVm {
    pub id: String,
    pub tier: Tier,
    pub image_version: String,
    pub device_name: String,
    pub install_token: String,
    /// The per-device LUKS key (None only with `encryption: plain`).
    pub key: Option<Secret>,
}

/// What a meter read reports upstream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeterReport {
    pub vm_id: String,
    pub state: VmState,
    pub running_seconds: u64,
    pub egress_bytes: u64,
    /// The VMM's CPU time (the jail's cgroup, else /proc/<pid>/stat).
    pub cpu_usec: Option<u64>,
    pub throttled: bool,
}

/// One VM on this box.
struct Entry {
    slot: u32,
    /// Locked for as long as an operation needs the VM (a snapshot, a disk
    /// copy). NEVER taken while `Host::vms` is held.
    rec: Arc<Mutex<VmRecord>>,
    /// The record as last saved, readable while an operation holds `rec`:
    /// what the server hears must not wait for one VM's long job.
    seen: VmRecord,
    /// `seen` is on the disk.
    saved: bool,
    cpu_usec: Option<u64>,
}

impl Entry {
    fn new(cell: Arc<Mutex<VmRecord>>, rec: &VmRecord) -> Self {
        Self { slot: rec.slot, rec: cell, seen: rec.clone(), saved: false, cpu_usec: None }
    }
}

fn free_slot(vms: &BTreeMap<String, Entry>, max: u32) -> Option<u32> {
    (0..max).find(|s| vms.values().all(|e| e.slot != *s))
}

pub struct Host {
    pub cfg: HostConfig,
    pub(crate) p: Arc<dyn Platform>,
    /// Held for map reads and writes only. Lock order: a record, then this.
    vms: Mutex<BTreeMap<String, Entry>>,
    /// Audit events not yet sent to the server (also in `audit.jsonl`).
    outbox: Mutex<Vec<AuditEvent>>,
    /// Per-VM operations that may outlast the record lock (backup, restore,
    /// reset, delete): one at a time per VM, taken BEFORE the record lock.
    gates: (Mutex<std::collections::BTreeSet<String>>, std::sync::Condvar),
    /// One restic upload or download at a time on this box.
    pub(crate) upload: Mutex<()>,
}

/// Held while a gated operation runs on one VM.
pub(crate) struct Gate<'a> {
    host: &'a Host,
    id: String,
}

impl Drop for Gate<'_> {
    fn drop(&mut self) {
        self.host.gates.0.lock().unwrap().remove(&self.id);
        self.host.gates.1.notify_all();
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl Host {
    /// Load the records of a previous run (a VMM that outlived us keeps running).
    /// A create, restore or reset it did not finish has nobody working on it
    /// any more: `Failed`, like one that ended in an error, so the server can
    /// ask again. A running VM whose VMM is gone (the box was rebooted) has
    /// ended ([`Host::vm_ended`]), and so has one whose memory only the last
    /// daemon could serve. Disk and backups stay as they are. One VM's trouble
    /// never keeps the others from starting.
    pub fn open(cfg: HostConfig, p: Arc<dyn Platform>) -> Result<Self> {
        cfg.validate()?;
        let mut vms = BTreeMap::new();
        let mut damaged = vec![];
        let dir = cfg.data_dir.join("vms");
        if dir.exists() {
            for e in std::fs::read_dir(&dir)? {
                let path = e?.path().join("record.json");
                // None at all: a create or a delete that did not finish.
                if !path.exists() {
                    continue;
                }
                let read = std::fs::read_to_string(&path).map_err(anyhow::Error::from);
                let mut rec: VmRecord = match read.and_then(|text| Ok(serde_json::from_str(&text)?)) {
                    Ok(rec) => rec,
                    Err(e) => {
                        log::error!("{}: {e:#}", path.display());
                        damaged.push(path);
                        continue;
                    }
                };
                if matches!(rec.state, VmState::Creating | VmState::Resetting) {
                    log::warn!("vm {}: {:?} when the daemon stopped, now failed", rec.id, rec.state);
                    rec.state = VmState::Failed;
                }
                // (a record from before the field)
                rec.disk_ready |= matches!(rec.state, VmState::Running | VmState::Suspended);
                vms.insert(rec.id.clone(), Entry::new(Arc::new(Mutex::new(rec.clone())), &rec));
            }
        }
        let host = Self { cfg, p, vms: Mutex::new(vms), outbox: Mutex::new(vec![]), gates: Default::default(), upload: Mutex::new(()) };
        for path in damaged {
            host.rebuild_record(&path);
        }
        // Side by side: a VMM that does not answer takes two minutes, and a
        // host silent for three counts as lost.
        std::thread::scope(|s| {
            for id in host.ids() {
                let host = &host;
                s.spawn(move || {
                    let taken = host.vm(&id).and_then(|cell| host.take_over(&mut cell.lock().unwrap()));
                    if let Err(e) = taken {
                        log::warn!("vm {id}: {e:#}");
                    }
                });
            }
        });
        Ok(host)
    }

    /// What a VM of the last daemon needs before this one goes on with it.
    fn take_over(&self, rec: &mut VmRecord) -> Result<()> {
        match rec.state {
            VmState::Running if !self.alive(rec) => self.vm_ended(rec),
            // It stops at the next page it has not read yet.
            VmState::Running if rec.lazy_memory => {
                log::warn!("vm {}: its memory came from the last daemon", rec.id);
                self.end_vmm(rec)?;
                self.ended(rec, false)
            }
            VmState::Running if rec.paused => self.run_on(rec),
            // A wake the last daemon did not finish: nobody counts what it
            // started.
            VmState::Suspended => self.settle_disk(rec),
            _ => Ok(()),
        }
    }

    /// A record that cannot be read: the VM stays known (one the server does
    /// not hear of counts as lost), as failed, and a resume boots its disk.
    fn rebuild_record(&self, path: &Path) {
        let Some(id) = path.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()).filter(|id| valid_id(id)) else { return };
        let _ = std::fs::copy(path, path.with_extension("json.damaged"));
        let mut vms = self.vms.lock().unwrap();
        let Some(slot) = free_slot(&vms, self.cfg.max_vms) else { return };
        // The disk's size is its tier's quota.
        let disk = std::fs::metadata(self.cfg.layout(id).overlay_file()).map(|m| m.len()).ok();
        let tier = if disk.is_some_and(|len| len > Tier::S.limits().disk_gib * 1024 * 1024 * 1024) { Tier::M } else { Tier::S };
        let mut rec = self.new_record(id, tier, "", &format!("Cloud {tier:?}"), slot);
        rec.state = VmState::Failed;
        rec.disk_ready = disk.is_some();
        // Unknown: closed before anything reads or opens it.
        rec.disk_left_open = true;
        vms.insert(id.to_string(), Entry::new(Arc::new(Mutex::new(rec.clone())), &rec));
        drop(vms);
        if let Err(e) = self.save(&rec) {
            log::warn!("vm {id}: {e:#}");
        }
    }

    fn new_record(&self, id: &str, tier: Tier, image_version: &str, device_name: &str, slot: u32) -> VmRecord {
        VmRecord {
            id: id.to_string(),
            tier,
            image_version: image_version.to_string(),
            slot,
            state: VmState::Creating,
            pid: None,
            pid_mark: None,
            mmds: MmdsDocument {
                v: CONTRACT_VERSION,
                install_token: None,
                server_url: self.cfg.guest_server_url.clone(),
                device_name: device_name.to_string(),
                cloud_device_id: id.to_string(),
                tier,
                image_version: image_version.to_string(),
                nameserver: self.cfg.network.resolver_ip().to_string(),
            },
            meter: Meter::default(),
            throttled: false,
            snapshot_at_ms: None,
            cold_boots: 0,
            session_busy: false,
            watch: WatchState::default(),
            backup_at_ms: None,
            disk_ready: false,
            disk_left_open: false,
            paused: false,
            lazy_memory: false,
            ends_ms: vec![],
        }
    }

    /// Once per boot of the box: forwarding, the resolver address, the host
    /// ruleset, the resolver's mining-pool denylist.
    pub fn setup_host(&self) -> Result<()> {
        std::fs::create_dir_all(&self.cfg.data_dir)?;
        std::fs::write(self.cfg.data_dir.join("unbound-denylist.conf"), crate::resolver::unbound_denylist())?;
        if let Network::Netns { uplink, resolver_ip, .. } = &self.cfg.network {
            let path = self.cfg.data_dir.join("host.nft");
            std::fs::write(&path, network::host_ruleset(uplink, resolver_ip))?;
            for cmd in network::host_setup(&self.cfg.network, &path.to_string_lossy()) {
                // The dummy link survives a daemon restart: "exists" is fine.
                if let Err(e) = self.p.exec(&cmd) {
                    if !(cmd.args.first().map(String::as_str) == Some("link") && e.to_string().contains("exists")) {
                        return Err(e);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn ids(&self) -> Vec<String> {
        self.vms.lock().unwrap().keys().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<VmRecord> {
        let cell = self.vm(id).ok()?;
        let rec = cell.lock().unwrap().clone();
        Some(rec)
    }

    /// Every VM and its last saved state; never waits for a running operation.
    pub fn states(&self) -> Vec<(String, VmState)> {
        self.vms.lock().unwrap().iter().map(|(id, e)| (id.clone(), e.seen.state)).collect()
    }

    /// Every VM's meters as last read; never waits for a running operation.
    /// Complete on purpose: the server takes a missing VM for a lost one.
    pub fn reports(&self) -> Vec<MeterReport> {
        self.vms.lock().unwrap().values().map(|e| report(&e.seen, e.cpu_usec)).collect()
    }

    pub(crate) fn vm_gate(&self, id: &str) -> Gate<'_> {
        let mut held = self.gates.0.lock().unwrap();
        while held.contains(id) {
            held = self.gates.1.wait(held).unwrap();
        }
        held.insert(id.to_string());
        Gate { host: self, id: id.to_string() }
    }

    pub(crate) fn vm(&self, id: &str) -> Result<Arc<Mutex<VmRecord>>> {
        self.vms.lock().unwrap().get(id).map(|e| e.rec.clone()).ok_or_else(|| anyhow!("unknown vm {id}"))
    }

    pub(crate) fn run(&self, cmds: Vec<Cmd>) -> Result<()> {
        for c in cmds {
            self.p.exec(&c)?;
        }
        Ok(())
    }

    /// Written through to the disk: a power cut never brings an older record
    /// back (its snapshot would be loaded again) or leaves an empty one.
    pub(crate) fn save(&self, rec: &VmRecord) -> Result<()> {
        match self.vms.lock().unwrap().get_mut(&rec.id) {
            Some(e) if e.saved && e.seen == *rec => return Ok(()),
            Some(e) => {
                e.seen = rec.clone();
                e.saved = false;
            }
            // Removed meanwhile: its files must not come back.
            None => return Ok(()),
        }
        let layout = self.cfg.layout(&rec.id);
        std::fs::create_dir_all(&layout.vm_dir)?;
        let tmp = layout.vm_dir.join("record.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(rec)?)?;
        std::fs::File::open(&tmp)?.sync_all()?;
        std::fs::rename(&tmp, layout.record())?;
        std::fs::File::open(&layout.vm_dir)?.sync_all()?;
        if let Some(e) = self.vms.lock().unwrap().get_mut(&rec.id) {
            e.saved = true;
        }
        Ok(())
    }

    fn netns_rules_path(&self, id: &str) -> PathBuf {
        self.cfg.layout(id).vm_dir.join("netns.nft")
    }

    pub fn create(&self, req: CreateVm) -> Result<VmRecord> {
        let key = req.key;
        self.place(&req.id, req.tier, &req.image_version, &req.device_name, Some(&req.install_token), |rec| {
            self.new_disk(rec, key.as_ref())
        })
    }

    /// A new VM on this box: the record, its disk (`disk`: a new one, or a
    /// restored backup, left open), the network, a cold boot.
    pub(crate) fn place(
        &self,
        id: &str,
        tier: Tier,
        image_version: &str,
        device_name: &str,
        install_token: Option<&str>,
        disk: impl FnOnce(&VmRecord) -> Result<()>,
    ) -> Result<VmRecord> {
        if !valid_id(id) {
            bail!("bad vm id {id:?}");
        }
        if self.vms.lock().unwrap().contains_key(id) {
            bail!("vm {id} exists");
        }
        if !self.cfg.image_dir(image_version).join("rootfs.ext4").exists() {
            bail!("image {image_version} is not on this host");
        }
        // The slot is chosen below.
        let record = self.new_record(id, tier, image_version, device_name, 0);
        // The slot is taken in the same step it is chosen in: VMs are placed
        // side by side. The record stays locked until the VM is placed: a
        // meter tick must not save its older state over ours.
        let cell = Arc::new(Mutex::new(record));
        let mut rec = cell.lock().unwrap();
        {
            let mut vms = self.vms.lock().unwrap();
            if vms.contains_key(id) {
                bail!("vm {id} exists");
            }
            rec.slot = free_slot(&vms, self.cfg.max_vms).ok_or_else(|| anyhow!("no free VM slot on this host"))?;
            vms.insert(id.to_string(), Entry::new(cell.clone(), &rec));
        }
        let overlay = self.cfg.layout(id).overlay_file();
        std::fs::create_dir_all(self.cfg.layout(id).vm_dir)?;
        if overlay.exists() {
            // A disk nobody has a record of: never overwritten. (A delete
            // takes the whole folder.)
            let aside = overlay.with_extension(format!("img.{}", self.p.now_unix_ms()));
            log::warn!("vm {id}: a disk without a record, moved to {}", aside.display());
            std::fs::rename(&overlay, aside)?;
        }
        self.save(&rec)?;
        let result = (|| -> Result<()> {
            disk(&rec)?;
            self.setup_network(&mut rec)?;
            self.cold_boot(&mut rec, install_token)
        })();
        if let Err(e) = result {
            self.clean_up(&mut rec);
            rec.state = VmState::Failed;
            let _ = self.save(&rec);
            return Err(e);
        }
        rec.state = VmState::Running;
        rec.disk_ready = true;
        self.start_meter(&mut rec);
        self.save(&rec)?;
        Ok(rec.clone())
    }

    /// After a start that failed: no VMM, no open disk. What cannot be undone
    /// now is noted in the record and undone before the next start.
    fn clean_up(&self, rec: &mut VmRecord) {
        if let Err(e) = self.end_vmm(rec) {
            log::warn!("vm {}: end the VMM: {e:#}", rec.id);
        }
        self.try_close_disk(rec);
    }

    /// Whether it is closed.
    fn try_close_disk(&self, rec: &mut VmRecord) -> bool {
        let closed = self.close_disk(&rec.id);
        rec.disk_left_open = closed.is_err();
        if let Err(e) = &closed {
            log::warn!("vm {}: {e:#}", rec.id);
        }
        closed.is_ok()
    }

    /// Before a suspended VM's overlay is read: nothing writes to it, and
    /// nothing written is still on its way (left by a stop or a wake that did
    /// not end).
    pub(crate) fn settle_disk(&self, rec: &mut VmRecord) -> Result<()> {
        if rec.pid.is_none() && !rec.disk_left_open {
            return Ok(());
        }
        self.end_vmm(rec)?;
        self.close_disk(&rec.id)?;
        rec.disk_left_open = false;
        self.save(rec)
    }

    fn drop_snapshot(&self, rec: &mut VmRecord) {
        rec.snapshot_at_ms = None;
        let _ = std::fs::remove_dir_all(self.cfg.layout(&rec.id).snapshot_dir());
    }

    /// Whether the VMM the record names still runs. One that cannot be looked
    /// at counts as running: it is never forgotten for that.
    fn alive(&self, rec: &VmRecord) -> bool {
        let Some(pid) = rec.pid.filter(|_| rec.pid_mark.is_some()) else { return false };
        match self.p.process_mark(pid) {
            Ok(mark) => mark == rec.pid_mark,
            Err(e) => {
                log::warn!("vm {}: pid {pid}: {e:#}", rec.id);
                true
            }
        }
    }

    /// Let a paused VM run on. One that does not has ended: its disk is kept.
    pub(crate) fn run_on(&self, rec: &mut VmRecord) -> Result<()> {
        let sock = self.cfg.layout(&rec.id).host(rel::API_SOCK);
        let fc = Fc { platform: &*self.p, sock: &sock };
        if let Err(e) = fc.resume() {
            log::warn!("vm {}: paused, and it does not run on: {e:#}", rec.id);
            self.end_vmm(rec)?;
            return self.vm_ended(rec);
        }
        rec.paused = false;
        self.save(rec)
    }

    /// The VMM of a running VM is gone: its clock stops where it was last
    /// seen alive, its disk stays, its memory is lost.
    fn vm_ended(&self, rec: &mut VmRecord) -> Result<()> {
        self.ended(rec, true)
    }

    /// `by_itself`: it counts towards [`ENDS_MAX`].
    fn ended(&self, rec: &mut VmRecord, by_itself: bool) -> Result<()> {
        let now = self.p.now_unix_ms();
        self.read_egress(rec);
        if let Some(since) = rec.meter.running_since_ms.take() {
            rec.meter.running_ms += rec.meter.alive_at_ms.unwrap_or(since).saturating_sub(since);
        }
        rec.pid = None;
        rec.pid_mark = None;
        self.try_close_disk(rec);
        self.drop_snapshot(rec);
        rec.watch = WatchState::default();
        rec.ends_ms.retain(|at| now.saturating_sub(*at) < ENDS_WITHIN_MS);
        if by_itself {
            rec.ends_ms.push(now);
        }
        rec.state = if rec.ends_ms.len() > ENDS_MAX { VmState::Failed } else { VmState::Suspended };
        log::warn!("vm {}: its VMM ended, now {:?}", rec.id, rec.state);
        self.audit(vec![AuditEvent {
            vm_id: rec.id.clone(),
            at_ms: now,
            kind: "vmm".into(),
            action: "ended".into(),
            detail: format!("{} in the last {} min, the disk is kept", rec.ends_ms.len(), ENDS_WITHIN_MS / 60_000),
        }]);
        self.save(rec)
    }

    fn new_disk(&self, rec: &VmRecord, key: Option<&Secret>) -> Result<()> {
        let layout = self.cfg.layout(&rec.id);
        std::fs::create_dir_all(&layout.vm_dir)?;
        let file = layout.overlay_file();
        // Sparse: the size is the quota, blocks are allocated on write.
        std::fs::File::create(&file)?.set_len(rec.tier.limits().disk_gib * 1024 * 1024 * 1024)?;
        self.run(storage::create(self.cfg.encryption, &rec.id, &file, key)?)
    }

    /// Before every start: a reboot of the box takes the netns and its rules
    /// away. What is left of an older one goes first.
    fn setup_network(&self, rec: &mut VmRecord) -> Result<()> {
        let rules = self.netns_rules_path(&rec.id);
        std::fs::write(&rules, network::vm_ruleset(self.cfg.network.resolver_ip(), self.cfg.network.host_addresses()))?;
        if let Network::Netns { .. } = self.cfg.network {
            self.teardown_network(rec);
            // Its counter starts at zero with it.
            rec.meter.egress_counter_last = 0;
            let (uid, gid) = jail::vm_ids(&self.cfg, Slot(rec.slot));
            self.run(network::vm_setup(Slot(rec.slot), uid, gid, &rules.to_string_lossy()))?;
        }
        Ok(())
    }

    fn teardown_network(&self, rec: &VmRecord) {
        if let Network::Netns { .. } = self.cfg.network {
            for c in network::vm_teardown(Slot(rec.slot)) {
                let _ = self.p.exec(&c);
            }
        }
    }

    /// Start the VMM process in a freshly staged root and note its pid.
    fn start_vmm(&self, rec: &mut VmRecord, with_snapshot: bool) -> Result<()> {
        let layout = self.cfg.layout(&rec.id);
        let dev = storage::overlay_device(self.cfg.encryption, &rec.id, &layout.overlay_file());
        let numbers = match self.cfg.encryption {
            Encryption::Luks => Some(self.p.block_dev(Path::new(&dev))?),
            Encryption::Plain => None,
        };
        let img = self.cfg.image_dir(&rec.image_version);
        let cmds = jail::stage(&self.cfg, &layout, Slot(rec.slot), &img, &dev, numbers, with_snapshot)?;
        self.run(cmds)?;
        let rules = self.netns_rules_path(&rec.id);
        let spawn = jail::spawn(&self.cfg, &layout, Slot(rec.slot), &rec.id, &rec.tier.limits(), Some(&rules));
        let mut pid = self.p.spawn(&spawn)?;
        // Known at once: a start that fails from here on ends it again.
        rec.pid = Some(pid);
        rec.pid_mark = self.p.process_mark(pid)?;
        rec.paused = false;
        rec.lazy_memory = false;
        let up = self.p.wait_api(&layout.host(rel::API_SOCK), Duration::from_secs(10));
        if let Launch::Jailer { .. } = self.cfg.launch {
            // --new-pid-ns: the jailer forked; the VMM wrote its host pid here
            // (also one whose API never came up: it is to be ended).
            let text = self.p.read_to_string(&layout.host("firecracker.pid"));
            if let Err(e) = up {
                if let Some(vmm) = text.ok().and_then(|t| t.trim().parse().ok()) {
                    rec.pid = Some(vmm);
                    rec.pid_mark = self.p.process_mark(vmm)?;
                }
                return Err(e);
            }
            pid = text?.trim().parse().context("firecracker.pid")?;
        } else {
            up?;
        }
        rec.pid = Some(pid);
        rec.pid_mark = self.p.process_mark(pid)?;
        Ok(())
    }

    /// End the VMM the record names, and wait until it is gone: two must never
    /// have the same disk. A pid that is another process by now is a VMM that
    /// is gone already.
    fn end_vmm(&self, rec: &mut VmRecord) -> Result<()> {
        let ours = |pid: u32| -> Result<bool> { Ok(rec.pid_mark.is_some() && self.p.process_mark(pid)? == rec.pid_mark) };
        if let Some(pid) = rec.pid {
            let mut tries = 0;
            while ours(pid)? {
                if tries == 0 {
                    self.p.kill(pid)?;
                }
                tries += 1;
                if tries > 1000 {
                    bail!("the VMM {pid} does not end");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        rec.pid = None;
        rec.pid_mark = None;
        rec.paused = false;
        rec.lazy_memory = false;
        Ok(())
    }

    fn cold_boot(&self, rec: &mut VmRecord, install_token: Option<&str>) -> Result<()> {
        self.start_vmm(rec, false)?;
        // Known from here on, also to a daemon that starts after us.
        self.save(rec)?;
        let layout = self.cfg.layout(&rec.id);
        let sock = layout.host(rel::API_SOCK);
        let fc = Fc { platform: &*self.p, sock: &sock };
        let limits = rec.tier.limits();
        let init = self.cfg.guest_init.clone().unwrap_or_else(|| guest_contract::OVERLAY_INIT.into());
        fc.machine_config(&limits)?;
        fc.boot_source(&layout.vmm(rel::KERNEL), &guest_contract::boot_args(&init))?;
        fc.drive("rootfs", &layout.vmm(rel::ROOTFS), true, true)?;
        fc.drive("overlay", &layout.vmm(rel::OVERLAY), false, false)?;
        fc.network(TAP, if rec.throttled { THROTTLED_MBIT } else { limits.egress_mbit })?;
        fc.vsock(&layout.vmm(rel::VSOCK))?;
        fc.balloon()?;
        fc.mmds_config()?;
        let mut doc = rec.mmds.clone();
        doc.install_token = install_token.map(str::to_string);
        fc.mmds_put(doc.tree())?;
        fc.start()?;
        Ok(())
    }

    /// Idle: deflate the balloon (the guest wakes with all its RAM), pause,
    /// write a full snapshot, end the VMM, close the disk. A VM whose VMM is
    /// gone or does not answer any more is stopped without a snapshot.
    pub fn suspend(&self, id: &str) -> Result<VmRecord> {
        let cell = self.vm(id)?;
        let mut rec = cell.lock().unwrap();
        // Sent again after a reconnect that came before the first one ended.
        if rec.state == VmState::Suspended {
            return Ok(rec.clone());
        }
        if rec.state != VmState::Running {
            bail!("vm {id} is {:?}, not running", rec.state);
        }
        if !self.alive(&rec) {
            self.vm_ended(&mut rec)?;
            return Ok(rec.clone());
        }
        let layout = self.cfg.layout(id);
        let sock = layout.host(rel::API_SOCK);
        let fc = Fc { platform: &*self.p, sock: &sock };
        self.read_egress(&mut rec);
        rec.paused = true;
        self.save(&rec)?;
        let snapshot = (|| -> Result<()> {
            fc.set_balloon(0)?;
            fc.pause()?;
            fc.snapshot_create(&layout.vmm(rel::SNAP_STATE), &layout.vmm(rel::SNAP_MEM))
        })();
        if let Err(e) = snapshot {
            // It runs on when it can; else only its disk is left to keep.
            if fc.resume().is_ok() {
                rec.paused = false;
                self.save(&rec)?;
                return Err(e);
            }
            log::warn!("vm {id}: no snapshot, and it does not run on: {e:#}");
        }
        self.end_vmm(&mut rec)?;
        self.stop_meter(&mut rec);
        let closed = self.try_close_disk(&mut rec);
        self.drop_snapshot(&mut rec);
        let kept = (|| -> Result<()> {
            if !closed {
                bail!("the disk may still be written to");
            }
            std::fs::create_dir_all(layout.snapshot_dir())?;
            std::fs::rename(layout.host(rel::SNAP_STATE), layout.snapshot_state())?;
            std::fs::rename(layout.host(rel::SNAP_MEM), layout.snapshot_mem())?;
            // Memory and disk belong together, also after a power cut: half
            // of either would destroy the file system on the wake.
            for file in [layout.overlay_file(), layout.snapshot_state(), layout.snapshot_mem()] {
                std::fs::File::open(&file)?.sync_all()?;
            }
            Ok(())
        })();
        match kept {
            Ok(()) => rec.snapshot_at_ms = Some(self.p.now_unix_ms()),
            Err(e) => {
                log::warn!("vm {id}: suspended without a snapshot: {e:#}");
                self.drop_snapshot(&mut rec);
            }
        }
        // The VMM and its cgroup (a throttle with them) are gone.
        rec.watch = WatchState::default();
        rec.state = VmState::Suspended;
        self.save(&rec)?;
        Ok(rec.clone())
    }

    /// Wake: open the disk, restore the snapshot (lazily over UFFD when
    /// configured), ping the guest over vsock. A VM on an older image, or one
    /// whose snapshot fails to load, cold-boots on its overlay instead; so
    /// does a failed one that has a disk. A wake that fails leaves the VM as
    /// it was, to be tried again.
    pub fn resume(&self, id: &str, key: Option<Secret>, image_version: &str) -> Result<VmRecord> {
        let cell = self.vm(id)?;
        let mut rec = cell.lock().unwrap();
        // Sent again, like a repeated suspend.
        if rec.state == VmState::Running {
            if self.alive(&rec) {
                return Ok(rec.clone());
            }
            self.vm_ended(&mut rec)?;
        }
        match rec.state {
            VmState::Suspended => {}
            VmState::Failed if rec.disk_ready => rec.ends_ms.clear(),
            other => bail!("vm {id} is {other:?}, not suspended"),
        }
        if let Err(e) = self.wake(&mut rec, key, image_version) {
            self.clean_up(&mut rec);
            let _ = self.save(&rec);
            return Err(e);
        }
        rec.state = VmState::Running;
        rec.disk_ready = true;
        self.start_meter(&mut rec);
        self.save(&rec)?;
        Ok(rec.clone())
    }

    fn wake(&self, rec: &mut VmRecord, key: Option<Secret>, image_version: &str) -> Result<()> {
        let id = &rec.id.clone();
        let layout = self.cfg.layout(id);
        // Left by a wake that did not end.
        self.end_vmm(rec)?;
        self.close_disk(id)?;
        rec.disk_left_open = false;
        self.setup_network(rec)?;
        self.run(storage::open(self.cfg.encryption, id, &layout.overlay_file(), key.as_ref())?)?;
        let fresh_image = rec.image_version != image_version;
        let has_snapshot = rec.snapshot_at_ms.is_some() && layout.snapshot_state().exists() && layout.snapshot_mem().exists();
        let restored = if fresh_image || !has_snapshot {
            false
        } else {
            match self.restore(rec) {
                Ok(()) => true,
                Err(e) => {
                    log::warn!("vm {id}: snapshot restore failed, cold boot: {e:#}");
                    self.end_vmm(rec)?;
                    false
                }
            }
        };
        // Whatever came of it: the guest may have written to its disk since.
        self.drop_snapshot(rec);
        if !restored {
            rec.image_version = image_version.to_string();
            rec.mmds.image_version = image_version.to_string();
            rec.cold_boots += 1;
            self.cold_boot(rec, None)?;
        }
        Ok(())
    }

    fn restore(&self, rec: &mut VmRecord) -> Result<()> {
        let layout = self.cfg.layout(&rec.id);
        self.start_vmm(rec, true)?;
        // A snapshot is loaded ONCE: old memory on a disk that has moved on
        // destroys its file system. Saved before the guest runs, so neither
        // a daemon that ends now nor a power cut loads it again.
        rec.snapshot_at_ms = None;
        self.save(rec)?;
        let sock = layout.host(rel::API_SOCK);
        let fc = Fc { platform: &*self.p, sock: &sock };
        match self.cfg.restore {
            Restore::Uffd => {
                rec.lazy_memory = true;
                self.save(rec)?;
                self.p.serve_uffd(&layout.uffd_socket(), &layout.snapshot_mem())?;
                fc.snapshot_load(&layout.vmm(rel::SNAP_STATE), ("Uffd", layout.vmm(rel::UFFD_SOCK).as_str()))?;
            }
            Restore::File => fc.snapshot_load(&layout.vmm(rel::SNAP_STATE), ("File", layout.vmm(rel::SNAP_MEM).as_str()))?,
        }
        // Firecracker keeps MMDS's config in a snapshot but not its data
        // store (the KVM test found an empty /exponential after a restore):
        // put the document back before the guest hears "resumed". The
        // install token is not: one-time, 15 minutes, burnt or expired.
        fc.mmds_put(rec.mmds.tree())?;
        // Unlink the restored files from the VMM's root: the next snapshot
        // must create new files, never truncate the one still backing guest
        // memory (the live mapping keeps its inode).
        for r in [rel::SNAP_STATE, rel::SNAP_MEM] {
            let _ = std::fs::remove_file(layout.host(r));
        }
        if rec.throttled {
            fc.set_egress_mbit(THROTTLED_MBIT)?;
        }
        let ping = VsockMessage::Resumed { v: CONTRACT_VERSION, host_unix_ms: self.p.now_unix_ms() };
        match self.p.vsock_exchange(&layout.host(rel::VSOCK), RESUME_VSOCK_PORT, &ping, Duration::from_millis(RESUME_ACK_TIMEOUT_MS)) {
            Ok(VsockMessage::Ack { .. }) => {}
            Ok(other) => log::warn!("vm {}: unexpected resume reply {other:?}", rec.id),
            Err(e) => log::warn!("vm {}: no resume ack: {e:#}", rec.id),
        }
        Ok(())
    }

    /// Reset to a clean image: a new disk (new key), nothing kept.
    /// The device's backups go too: they hold the old disk, under the old key.
    /// On an error the VM is `Failed` (as in `place`) and can be reset again.
    pub fn reset(&self, id: &str, key: Option<Secret>, image_version: &str, install_token: &str) -> Result<VmRecord> {
        let _gate = self.vm_gate(id);
        let cell = self.vm(id)?;
        let mut rec = cell.lock().unwrap();
        if rec.state == VmState::Running && !self.alive(&rec) {
            self.vm_ended(&mut rec)?;
        }
        let result = self.reset_locked(&mut rec, key, image_version, install_token);
        if result.is_err() {
            self.clean_up(&mut rec);
            rec.state = VmState::Failed;
            let _ = self.save(&rec);
        }
        result.map(|()| rec.clone())
    }

    fn reset_locked(&self, rec: &mut VmRecord, key: Option<Secret>, image_version: &str, install_token: &str) -> Result<()> {
        let id = &rec.id.clone();
        rec.state = VmState::Resetting;
        if rec.pid.is_some() {
            self.read_egress(rec);
        }
        // Before the save: a record left behind must not count hours.
        self.stop_meter(rec);
        self.save(rec)?;
        self.stop_vm(rec)?;
        // The old VMM's pid is not kept past its end, and from here on the
        // disk is not one to start any more.
        rec.disk_ready = false;
        self.save(rec)?;
        self.wipe_backups(id)?;
        rec.backup_at_ms = None;
        let layout = self.cfg.layout(id);
        self.drop_snapshot(rec);
        let _ = std::fs::remove_file(layout.overlay_file());
        rec.image_version = image_version.to_string();
        rec.mmds.image_version = image_version.to_string();
        self.new_disk(rec, key.as_ref())?;
        self.setup_network(rec)?;
        self.cold_boot(rec, Some(install_token))?;
        rec.state = VmState::Running;
        rec.disk_ready = true;
        rec.ends_ms.clear();
        self.start_meter(rec);
        self.save(rec)
    }

    fn stop_vm(&self, rec: &mut VmRecord) -> Result<()> {
        self.end_vmm(rec)?;
        self.stop_meter(rec);
        // Whatever the state says: a resume that failed after opening the disk
        // leaves the VM on `Suspended`.
        self.close_disk(&rec.id)
    }

    /// Closing an unopened mapping fails, which is fine; one that stays open
    /// (the killed VMM may hold it for a moment) is an error: the disk and its
    /// key are still there.
    fn close_disk(&self, id: &str) -> Result<()> {
        for cmd in storage::close(self.cfg.encryption, id) {
            let mut tries = 0;
            while let Err(e) = self.p.exec(&cmd) {
                if self.p.block_dev(Path::new(&storage::mapper_path(id))).is_err() {
                    break;
                }
                tries += 1;
                if tries == 10 {
                    return Err(e).context("close the disk");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Ok(())
    }

    /// The VM, its disk and its backups (the fixture's delete). Idempotent,
    /// and any host with backups configured deletes a device whose host was
    /// lost (only its backups are left). Ok = all of it is gone; the server
    /// forgets the device on that word.
    pub fn delete(&self, id: &str) -> Result<()> {
        if !valid_id(id) {
            bail!("bad vm id {id:?}");
        }
        let _gate = self.vm_gate(id);
        let local = if self.vm(id).is_ok() {
            self.remove_local(id)
        } else if self.dirs(id).iter().any(|d| d.symlink_metadata().is_ok()) {
            // Files without a record: an earlier delete that did not finish.
            self.close_disk(id).and_then(|()| self.remove_files(id))
        } else if self.cfg.backup.is_none() {
            bail!("unknown vm {id}");
        } else {
            Ok(())
        };
        // Each goes even when the other fails; both must be gone for an ok.
        let backups = self.wipe_backups(id);
        local.and(backups)
    }

    /// Everything of one VM on this box's disk.
    fn dirs(&self, id: &str) -> [PathBuf; 2] {
        let layout = self.cfg.layout(id);
        // Jailed: the jailer's folder of this VM. Direct: the same as vm_dir.
        let jail = layout.root.parent().expect("the root is inside the VM's folder").to_path_buf();
        [jail, layout.vm_dir]
    }

    fn remove_files(&self, id: &str) -> Result<()> {
        for dir in self.dirs(id) {
            match std::fs::remove_dir_all(&dir) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).with_context(|| format!("remove {}", dir.display())),
                _ => {}
            }
        }
        Ok(())
    }

    /// The VM off this box (process, mapping, netns, files); its backups stay.
    /// On an error the VM stays known, as failed, and can be removed again.
    /// The caller holds the VM's gate.
    pub(crate) fn remove_local(&self, id: &str) -> Result<()> {
        let cell = self.vm(id)?;
        let mut rec = cell.lock().unwrap();
        let removed = (|| -> Result<()> {
            self.stop_vm(&mut rec)?;
            self.teardown_network(&rec);
            rec.disk_ready = false;
            self.remove_files(id)
        })();
        if let Err(e) = removed {
            rec.state = VmState::Failed;
            let _ = self.save(&rec);
            return Err(e);
        }
        // Still under the record's lock: nobody saves the VM back.
        self.vms.lock().unwrap().remove(id);
        Ok(())
    }

    /// The guest registered: burn the install token in MMDS.
    pub fn clear_install_token(&self, id: &str) -> Result<()> {
        let cell = self.vm(id)?;
        let rec = cell.lock().unwrap();
        if rec.state == VmState::Running {
            let sock = self.cfg.layout(id).host(rel::API_SOCK);
            Fc { platform: &*self.p, sock: &sock }.mmds_patch(MmdsDocument::clear_install_token_patch())?;
        }
        Ok(())
    }

    pub fn set_balloon(&self, id: &str, amount_mib: u32) -> Result<()> {
        let cell = self.vm(id)?;
        let rec = cell.lock().unwrap();
        if amount_mib >= rec.tier.limits().mem_mib {
            bail!("balloon {amount_mib} MiB ≥ guest RAM");
        }
        let sock = self.cfg.layout(id).host(rel::API_SOCK);
        Fc { platform: &*self.p, sock: &sock }.set_balloon(amount_mib)
    }

    /// Read the meters; past the monthly egress cap the VM drops to
    /// [`THROTTLED_MBIT`] (never cut off).
    pub fn meter(&self, id: &str) -> Result<MeterReport> {
        let cell = self.vm(id)?;
        let mut rec = cell.lock().unwrap();
        self.meter_locked(&mut rec)
    }

    /// Read the meters of every VM no operation holds right now; the others
    /// keep their last reading (see [`Host::reports`]) until the next pass.
    pub fn refresh_meters(&self) {
        for id in self.ids() {
            let Ok(cell) = self.vm(&id) else { continue };
            let Ok(mut rec) = cell.try_lock() else { continue };
            if let Err(e) = self.meter_locked(&mut rec) {
                log::warn!("vm {id}: meter: {e:#}");
            }
        }
    }

    fn meter_locked(&self, rec: &mut VmRecord) -> Result<MeterReport> {
        let id = &rec.id.clone();
        if rec.state == VmState::Running && !self.alive(rec) {
            self.vm_ended(rec)?;
        }
        if rec.state == VmState::Running {
            rec.meter.alive_at_ms = Some(self.p.now_unix_ms());
            self.read_egress(rec);
        }
        let cap = rec.tier.limits().egress_month_bytes;
        if !rec.throttled && rec.meter.egress_bytes >= cap {
            if rec.state == VmState::Running {
                let sock = self.cfg.layout(id).host(rel::API_SOCK);
                Fc { platform: &*self.p, sock: &sock }.set_egress_mbit(THROTTLED_MBIT)?;
            }
            rec.throttled = true;
            self.audit(vec![AuditEvent {
                vm_id: id.to_string(),
                at_ms: self.p.now_unix_ms(),
                kind: "egress".into(),
                action: "throttled".into(),
                detail: format!("{} of {cap} bytes this period, {THROTTLED_MBIT} Mbit/s", rec.meter.egress_bytes),
            }]);
        }
        let cpu_usec = if rec.state == VmState::Running { self.cpu_usec(rec) } else { None };
        self.save(rec)?;
        if let Some(e) = self.vms.lock().unwrap().get_mut(id) {
            e.cpu_usec = cpu_usec;
        }
        Ok(report(rec, cpu_usec))
    }

    /// A new period: counters to zero, full speed again.
    pub fn new_period(&self, id: &str) -> Result<()> {
        let cell = self.vm(id)?;
        let mut rec = cell.lock().unwrap();
        if rec.state == VmState::Running {
            self.read_egress(&mut rec);
        }
        let now = self.p.now_unix_ms();
        rec.meter.running_ms = 0;
        rec.meter.egress_bytes = 0;
        if rec.meter.running_since_ms.is_some() {
            rec.meter.running_since_ms = Some(now);
            rec.meter.alive_at_ms = Some(now);
        }
        if rec.throttled && rec.state == VmState::Running {
            let sock = self.cfg.layout(id).host(rel::API_SOCK);
            Fc { platform: &*self.p, sock: &sock }.set_egress_mbit(rec.tier.limits().egress_mbit)?;
        }
        rec.throttled = false;
        self.save(&rec)
    }

    /// The server's view of the device's sessions (the watchdog's exemption).
    pub fn set_session_busy(&self, id: &str, busy: bool) -> Result<()> {
        let cell = self.vm(id)?;
        let mut rec = cell.lock().unwrap();
        rec.session_busy = busy;
        self.save(&rec)
    }

    /// The VMM's CPU time: the jail's cgroup, else the process's own.
    fn cpu_usec(&self, rec: &VmRecord) -> Option<u64> {
        if let Some(dir) = jail::cgroup_dir(&self.cfg, &rec.id) {
            return self.p.read_to_string(&dir.join("cpu.stat")).ok().and_then(|s| parse_cpu_usage_usec(&s));
        }
        let stat = self.p.read_to_string(Path::new(&format!("/proc/{}/stat", rec.pid?))).ok()?;
        // SAFETY: sysconf has no preconditions.
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
        abuse::parse_proc_stat_usec(&stat, ticks)
    }

    fn write_cpu_max(&self, id: &str, value: &str) -> String {
        match jail::cgroup_dir(&self.cfg, id) {
            Some(dir) => match self.p.write_file(&dir.join("cpu.max"), value) {
                Ok(()) => format!("cpu.max {value}"),
                Err(e) => {
                    log::warn!("vm {id}: cpu.max: {e:#}");
                    format!("cpu.max {value} failed: {e:#}")
                }
            },
            None => "no cgroup (direct launch)".into(),
        }
    }

    /// One miner-watchdog sample of one VM; acts on the result (throttle,
    /// lift, suspend) and audits it. Returns the step taken.
    /// A VM an operation holds is left for the next sample: its long job
    /// never stops the others' watchdog.
    pub fn watch(&self, id: &str) -> Result<Step> {
        let cell = self.vm(id)?;
        let (step, event) = {
            let Ok(mut rec) = cell.try_lock() else { return Ok(Step::Nothing) };
            if rec.state != VmState::Running {
                return Ok(Step::Nothing);
            }
            let Some(cpu) = self.cpu_usec(&rec) else { return Ok(Step::Nothing) };
            let now = self.p.now_unix_ms();
            let (vcpus, busy) = (rec.tier.limits().vcpus, rec.session_busy);
            let (step, load) = rec.watch.step(&self.cfg.watchdog, now, cpu, vcpus, busy);
            let load = load.map(|l| format!("load {l}‰")).unwrap_or_default();
            let action = match step {
                Step::Nothing => None,
                Step::Flag => Some(("flagged", format!("{load}, no busy session"))),
                Step::Throttle => Some(("throttled", format!("{load}, {}", self.write_cpu_max(id, &self.cfg.watchdog.throttled_cpu_max())))),
                Step::Suspend => Some(("suspended", format!("{load} while throttled"))),
                Step::Clear { unthrottle } => {
                    let lifted = if unthrottle { format!(", {}", self.write_cpu_max(id, &rec.tier.limits().cpu_max())) } else { String::new() };
                    Some(("cleared", format!("{load}{}{lifted}", if busy { ", a session is busy" } else { "" })))
                }
            };
            self.save(&rec)?;
            let event = action.map(|(action, detail)| AuditEvent { vm_id: id.to_string(), at_ms: now, kind: "miner".into(), action: action.into(), detail });
            (step, event)
        };
        if let Some(e) = event {
            log::warn!("vm {id}: miner watchdog {}: {}", e.action, e.detail);
            self.audit(vec![e]);
        }
        if step == Step::Suspend {
            self.suspend(id)?;
        }
        Ok(step)
    }

    /// The host's own tick (every `watchdog.sampleSecs`, with or without the
    /// server): egress meters (the monthly throttle) and the miner watchdog.
    pub fn watch_all(&self) {
        self.refresh_meters();
        for id in self.ids() {
            if let Err(e) = self.watch(&id) {
                log::warn!("vm {id}: watchdog: {e:#}");
            }
        }
    }

    fn audit(&self, events: Vec<AuditEvent>) {
        if let Err(e) = abuse::append(&self.audit_log(), &events) {
            log::warn!("audit.jsonl: {e:#}");
        }
        self.outbox.lock().unwrap().extend(events);
    }

    /// `<dataDir>/audit.jsonl`.
    pub fn audit_log(&self) -> PathBuf {
        self.cfg.data_dir.join("audit.jsonl")
    }

    /// Audit events for the server (drains the outbox).
    pub fn take_audit(&self) -> Vec<AuditEvent> {
        std::mem::take(&mut *self.outbox.lock().unwrap())
    }

    /// Put back events a failed send did not deliver.
    pub fn requeue_audit(&self, events: Vec<AuditEvent>) {
        let mut out = self.outbox.lock().unwrap();
        let later = std::mem::take(&mut *out);
        out.extend(events);
        out.extend(later);
    }

    fn start_meter(&self, rec: &mut VmRecord) {
        let now = self.p.now_unix_ms();
        rec.meter.running_since_ms = Some(now);
        rec.meter.alive_at_ms = Some(now);
    }

    fn stop_meter(&self, rec: &mut VmRecord) {
        if let Some(since) = rec.meter.running_since_ms.take() {
            rec.meter.running_ms += self.p.now_unix_ms().saturating_sub(since);
        }
    }

    fn read_egress(&self, rec: &mut VmRecord) {
        if !matches!(self.cfg.network, Network::Netns { .. }) {
            return;
        }
        let Ok(out) = self.p.exec(&network::egress_counter_cmd(Slot(rec.slot))) else { return };
        let Some(now) = network::parse_counter_bytes(&out) else { return };
        // A recreated netns (host reboot) restarts the counter at zero.
        let delta = if now >= rec.meter.egress_counter_last { now - rec.meter.egress_counter_last } else { now };
        rec.meter.egress_bytes += delta;
        rec.meter.egress_counter_last = now;
    }
}

/// The running stretch up to the last sign of life: the count never goes back
/// when the VMM turns out to have ended (the server adds what grew).
fn report(rec: &VmRecord, cpu_usec: Option<u64>) -> MeterReport {
    let running = |since: u64| rec.meter.alive_at_ms.unwrap_or(since).saturating_sub(since);
    let running_ms = rec.meter.running_ms + rec.meter.running_since_ms.map(running).unwrap_or(0);
    MeterReport {
        vm_id: rec.id.clone(),
        state: rec.state,
        running_seconds: running_ms / 1000,
        egress_bytes: rec.meter.egress_bytes,
        cpu_usec: if rec.state == VmState::Running { cpu_usec } else { None },
        throttled: rec.throttled,
    }
}

pub fn parse_cpu_usage_usec(cpu_stat: &str) -> Option<u64> {
    cpu_stat.lines().find_map(|l| l.strip_prefix("usage_usec ")?.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use crate::testing::FakePlatform;

    fn host(jailed: bool) -> (tempfile::TempDir, Arc<FakePlatform>, Host) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = test_config(dir.path(), jailed);
        for v in ["v1", "v2"] {
            let img = cfg.image_dir(v);
            std::fs::create_dir_all(&img).unwrap();
            std::fs::write(img.join("vmlinux"), b"k").unwrap();
            std::fs::write(img.join("rootfs.ext4"), b"r").unwrap();
        }
        let p = Arc::new(FakePlatform::default());
        let h = Host::open(cfg, p.clone()).unwrap();
        (dir, p, h)
    }

    fn req(id: &str) -> CreateVm {
        CreateVm {
            id: id.into(),
            tier: Tier::S,
            image_version: "v1".into(),
            device_name: "Cloud S".into(),
            install_token: "expi_once".into(),
            key: Some(Secret::new(b"device-key".to_vec())),
        }
    }

    #[test]
    fn create_builds_disk_network_and_boots_with_the_token_in_mmds() {
        let (_d, p, h) = host(true);
        let rec = h.create(req("vm1")).unwrap();
        assert_eq!(rec.state, VmState::Running);
        assert_eq!(rec.pid, Some(4242), "the jailed VMM's pid comes from firecracker.pid");
        assert_eq!(rec.mmds.install_token, None, "the token is never persisted");
        let log = p.log();
        let pos = |needle: &str| log.iter().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("{needle} in {log:#?}"));
        // Disk, then network, then the jail, then the VMM, then its API.
        assert!(pos("cryptsetup luksFormat") < pos("ip netns add expvm0"));
        assert!(pos("ip netns add expvm0") < pos("mknod -m 0600"));
        assert!(pos("mknod -m 0600") < pos("spawn /usr/local/bin/jailer"));
        assert!(pos("spawn /usr/local/bin/jailer") < pos("PUT /machine-config"));
        assert!(pos("PUT /mmds ") < pos("PUT /actions"));
        let mmds = log.iter().find(|l| l.starts_with("PUT /mmds ")).unwrap();
        assert!(mmds.contains("\"install_token\":\"expi_once\""), "{mmds}");
        assert!(mmds.contains("\"nameserver\":\"10.199.0.1\""));
        let drives: Vec<_> = log.iter().filter(|l| l.starts_with("PUT /drives/")).collect();
        assert!(drives[0].contains("\"is_read_only\":true") && drives[0].contains("\"is_root_device\":true"));
        assert!(drives[1].contains("\"path_on_host\":\"/overlay\"") && drives[1].contains("\"is_read_only\":false"));
        assert!(drives[1].contains("\"cache_type\":\"Writeback\""), "the guest's flushes count");
        assert!(log.iter().all(|l| !l.contains("device-key")), "the key never reaches a log line");
        // The overlay is sparse at the tier's quota.
        let meta = std::fs::metadata(h.cfg.layout("vm1").overlay_file()).unwrap();
        assert_eq!(meta.len(), 10 * 1024 * 1024 * 1024);
    }

    #[test]
    fn create_refuses_a_duplicate_an_unknown_image_and_a_full_box() {
        let (_d, _p, mut h) = host(true);
        h.create(req("vm1")).unwrap();
        assert!(h.create(req("vm1")).is_err());
        let mut r = req("vm2");
        r.image_version = "nope".into();
        assert!(h.create(r).is_err());
        assert!(h.create(req("../etc")).is_err());
        h.cfg.max_vms = 1;
        assert!(h.create(req("vm3")).unwrap_err().to_string().contains("no free VM slot"));
    }

    #[test]
    fn suspend_snapshots_kills_the_pid_and_closes_the_disk() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        p.clear();
        p.advance(90_000);
        let rec = h.suspend("vm1").unwrap();
        assert_eq!(rec.state, VmState::Suspended);
        assert_eq!(rec.pid, None);
        assert_eq!(rec.meter.running_ms, 90_000);
        let log = p.log();
        let order = ["PATCH /balloon {\"amount_mib\":0}", "PATCH /vm {\"state\":\"Paused\"}", "PUT /snapshot/create", "kill 4242", "cryptsetup close exp-vm1"];
        let idx: Vec<usize> = order.iter().map(|n| log.iter().position(|l| l.starts_with(n)).unwrap_or_else(|| panic!("{n}: {log:#?}"))).collect();
        assert!(idx.windows(2).all(|w| w[0] < w[1]), "{log:#?}");
        assert!(log.iter().any(|l| l.contains("\"snapshot_type\":\"Full\"") && l.contains("\"mem_file_path\":\"/snapshot/vm.mem\"")));
        assert!(h.cfg.layout("vm1").snapshot_mem().exists(), "the snapshot moved out of the jail");
    }

    #[test]
    fn a_repeated_suspend_or_resume_is_ok_and_does_nothing() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        let key = || Some(Secret::new(b"device-key".to_vec()));
        let suspended = h.suspend("vm1").unwrap();
        p.clear();
        assert_eq!(h.suspend("vm1").unwrap(), suspended);
        assert!(p.log().is_empty(), "{:?}", p.log());
        let running = h.resume("vm1", key(), "v1").unwrap();
        p.clear();
        assert_eq!(h.resume("vm1", key(), "v1").unwrap(), running);
        assert!(p.log().is_empty(), "{:?}", p.log());
        {
            let cell = h.vm("vm1").unwrap();
            let mut rec = cell.lock().unwrap();
            rec.state = VmState::Failed;
            rec.disk_ready = false;
        }
        assert!(h.suspend("vm1").is_err() && h.resume("vm1", key(), "v1").is_err(), "a failed VM without a disk is neither");
    }

    #[test]
    fn resume_restores_over_uffd_and_pings_the_guest() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        h.suspend("vm1").unwrap();
        p.clear();
        let rec = h.resume("vm1", Some(Secret::new(b"device-key".to_vec())), "v1").unwrap();
        assert_eq!(rec.state, VmState::Running);
        assert_eq!(rec.cold_boots, 0);
        let log = p.log();
        let pos = |needle: &str| log.iter().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("{needle} in {log:#?}"));
        assert!(pos("cryptsetup open") < pos("spawn /usr/local/bin/jailer"));
        assert!(pos("serve_uffd") < pos("PUT /snapshot/load"));
        let load = &log[pos("PUT /snapshot/load")];
        assert!(load.contains("\"backend_type\":\"Uffd\"") && load.contains("\"backend_path\":\"/uffd.sock\"") && load.contains("\"resume_vm\":true"));
        assert!(pos("PUT /snapshot/load") < pos("PUT /mmds ") && pos("PUT /mmds ") < pos("vsock 5264"), "MMDS data is not in a snapshot");
        assert!(log[pos("PUT /mmds ")].contains("\"install_token\":null"));
        assert!(log[pos("vsock 5264")].contains("{\"type\":\"resumed\",\"v\":1,\"host_unix_ms\":"));
        assert!(!log.iter().any(|l| l.contains("PUT /actions")), "a restore never cold-boots");
    }

    #[test]
    fn a_broken_snapshot_or_a_new_image_cold_boots_on_the_overlay() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        h.suspend("vm1").unwrap();
        p.fail_api("/snapshot/load");
        p.clear();
        let rec = h.resume("vm1", Some(Secret::new(b"k".to_vec())), "v1").unwrap();
        assert_eq!((rec.state, rec.cold_boots), (VmState::Running, 1));
        let log = p.log();
        assert!(log.iter().any(|l| l == "kill 4242"), "the failed VMM is ended: {log:#?}");
        assert!(log.iter().any(|l| l.starts_with("PUT /actions")));
        assert!(!log.iter().any(|l| l.contains("cryptsetup luksFormat")), "the overlay is kept");
        assert!(log.iter().find(|l| l.starts_with("PUT /mmds ")).unwrap().contains("\"install_token\":null"));

        p.ok_api();
        h.suspend("vm1").unwrap();
        p.clear();
        let rec = h.resume("vm1", Some(Secret::new(b"k".to_vec())), "v2").unwrap();
        assert_eq!((rec.image_version.as_str(), rec.cold_boots), ("v2", 2));
        assert!(!p.log().iter().any(|l| l.contains("/snapshot/load")), "an old image's snapshot is never loaded");
    }

    #[test]
    fn reset_makes_a_new_disk_with_a_new_token() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        p.clear();
        let rec = h.reset("vm1", Some(Secret::new(b"new-key".to_vec())), "v2", "expi_again").unwrap();
        assert_eq!((rec.state, rec.image_version.as_str()), (VmState::Running, "v2"));
        let log = p.log();
        let pos = |needle: &str| log.iter().position(|l| l.contains(needle)).unwrap();
        assert!(pos("kill 4242") < pos("cryptsetup close") && pos("cryptsetup close") < pos("cryptsetup luksFormat"));
        assert!(log.iter().any(|l| l.contains("\"install_token\":\"expi_again\"")));
    }

    #[test]
    fn delete_removes_everything() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        h.delete("vm1").unwrap();
        assert!(p.log().iter().any(|l| l == "ip netns del expvm0"));
        assert!(!h.cfg.layout("vm1").vm_dir.exists());
        assert!(h.get("vm1").is_none());
        h.create(req("vm2")).unwrap();
        assert_eq!(h.get("vm2").unwrap().slot, 0, "the slot is free again");
    }

    #[test]
    fn a_delete_is_ok_only_when_the_disk_is_closed_and_the_files_are_gone() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        // The mapping stays open.
        p.fail_exec("cryptsetup close", "Device exp-vm1 is still in use.");
        assert!(format!("{:#}", h.delete("vm1").unwrap_err()).contains("still in use"));
        assert_eq!(h.get("vm1").unwrap().state, VmState::Failed, "still known");
        assert!(h.cfg.layout("vm1").overlay_file().exists());
        p.fail_exec("no such command", "");
        // A folder that cannot be emptied.
        let stuck = h.cfg.layout("vm1").vm_dir.join("stuck");
        std::fs::create_dir(&stuck).unwrap();
        std::fs::write(stuck.join("file"), b"x").unwrap();
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o500)).unwrap();
        // Root removes it anyway: only an unprivileged run can see it fail.
        if std::fs::write(stuck.join("probe"), b"x").is_err() {
            let err = format!("{:#}", h.delete("vm1").unwrap_err());
            assert!(err.contains("remove ") && err.contains("vm1"), "{err}");
            assert!(p.log().last().unwrap().ends_with("rm -rf /exp-cloud/vm1"), "the backups go anyway");
            assert!(h.get("vm1").is_some());
        }
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o700)).unwrap();
        h.delete("vm1").unwrap();
        assert!(h.get("vm1").is_none());
        assert!(h.dirs("vm1").iter().all(|d| !d.exists()));
    }

    #[test]
    fn a_delete_after_a_failed_resume_closes_the_disk_and_stops_the_clock() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        h.suspend("vm1").unwrap();
        // The disk opens, then neither the snapshot nor a cold boot works.
        p.fail_api("/mmds");
        assert!(h.resume("vm1", Some(Secret::new(b"device-key".to_vec())), "v1").is_err());
        assert_eq!(h.get("vm1").unwrap().state, VmState::Suspended);
        p.ok_api();
        p.clear();
        h.delete("vm1").unwrap();
        assert!(p.log().iter().any(|l| l == "cryptsetup close exp-vm1"), "{:#?}", p.log());

        h.create(req("vm2")).unwrap();
        p.fail_exec("cryptsetup close", "Device exp-vm2 is still in use.");
        assert!(h.delete("vm2").is_err());
        let seconds = |h: &Host| h.reports()[0].running_seconds;
        let before = seconds(&h);
        p.advance(60_000);
        assert_eq!(seconds(&h), before, "a stopped VM counts no hours");
    }

    #[test]
    fn a_delete_finds_files_without_a_record_and_reports_backups_that_stay() {
        let (_d, p, h) = host(true);
        let layout = h.cfg.layout("vm1");
        std::fs::create_dir_all(&layout.vm_dir).unwrap();
        std::fs::write(layout.overlay_file(), b"disk").unwrap();
        std::fs::create_dir_all(&layout.root).unwrap();
        h.create(req("vm2")).unwrap();
        p.fail_exec("ssh", "Connection refused");
        assert!(format!("{:#}", h.delete("vm1").unwrap_err()).contains("Connection refused"));
        assert!(h.dirs("vm1").iter().all(|d| !d.exists()));
        assert!(h.get("vm2").is_some() && h.cfg.layout("vm2").overlay_file().exists(), "the neighbour stays");
    }

    #[test]
    fn a_removed_vm_is_not_saved_back() {
        let (_d, _p, h) = host(true);
        let rec = h.create(req("vm1")).unwrap();
        h.delete("vm1").unwrap();
        h.save(&rec).unwrap();
        assert!(!h.cfg.layout("vm1").vm_dir.exists());
    }

    #[test]
    fn egress_cap_throttles_and_a_new_period_lifts_it() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        p.set_egress(40_000_000_000);
        let m = h.meter("vm1").unwrap();
        assert_eq!((m.egress_bytes, m.throttled), (40_000_000_000, false));
        // The netns restarted (its counter began again at zero), then more traffic.
        p.set_egress(30_000_000_000);
        let m = h.meter("vm1").unwrap();
        assert_eq!((m.egress_bytes, m.throttled), (70_000_000_000, false));
        p.set_egress(60_000_000_000);
        let m = h.meter("vm1").unwrap();
        assert_eq!((m.egress_bytes, m.throttled), (100_000_000_000, true));
        assert!(p.log().iter().any(|l| l.starts_with("PATCH /network-interfaces/eth0") && l.contains("\"size\":125000")));
        p.clear();
        h.new_period("vm1").unwrap();
        let m = h.meter("vm1").unwrap();
        assert_eq!((m.egress_bytes, m.throttled), (0, false));
        assert!(p.log().iter().any(|l| l.starts_with("PATCH /network-interfaces/eth0") && l.contains("\"size\":6250000")));
    }

    #[test]
    fn running_seconds_count_only_running_time() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        p.advance(30_000);
        h.suspend("vm1").unwrap();
        p.advance(3_600_000);
        assert_eq!(h.meter("vm1").unwrap().running_seconds, 30);
        h.resume("vm1", Some(Secret::new(b"k".to_vec())), "v1").unwrap();
        p.advance(15_000);
        let m = h.meter("vm1").unwrap();
        assert_eq!(m.running_seconds, 45);
        assert_eq!(m.cpu_usec, Some(123456), "cgroup cpu.stat of the jail");
    }

    fn wake(h: &Host) -> Result<VmRecord> {
        h.resume("vm1", Some(Secret::new(b"device-key".to_vec())), "v1")
    }

    /// What `wake` did: a cold boot on the disk as it was.
    fn assert_cold_boot_on_the_same_disk(p: &FakePlatform, h: &Host) {
        let log = p.log();
        assert!(log.iter().any(|l| l.starts_with("PUT /actions")), "{log:#?}");
        assert!(log.iter().all(|l| !l.contains("/snapshot/load") && !l.contains("luksFormat") && !l.contains("rm -rf /exp-cloud")), "{log:#?}");
        assert_eq!(std::fs::read(h.cfg.layout("vm1").vm_dir.join("work")).unwrap(), b"files");
        assert_eq!(h.get("vm1").unwrap().state, VmState::Running);
    }

    fn with_files(h: &Host) {
        h.create(req("vm1")).unwrap();
        std::fs::write(h.cfg.layout("vm1").vm_dir.join("work"), b"files").unwrap();
    }

    #[test]
    fn a_vmm_that_ends_leaves_a_vm_that_wakes_on_its_disk() {
        let (_d, p, h) = host(true);
        with_files(&h);
        p.advance(30_000);
        h.refresh_meters();
        p.advance(20_000);
        p.end_vmm();
        p.advance(3_600_000);
        p.clear();
        h.refresh_meters();
        assert_eq!(h.states(), [("vm1".to_string(), VmState::Suspended)], "the server wakes it");
        assert!(p.log().iter().any(|l| l == "cryptsetup close exp-vm1"));
        assert_eq!(h.reports()[0].running_seconds, 30, "up to the last sign of life");
        assert!(h.take_audit().iter().any(|e| e.kind == "vmm" && e.action == "ended"));
        p.clear();
        wake(&h).unwrap();
        assert_cold_boot_on_the_same_disk(&p, &h);
        assert_eq!(h.reports()[0].running_seconds, 30);
        assert_eq!(h.get("vm1").unwrap().pid, Some(4242));
    }

    #[test]
    fn a_dead_vmm_is_noticed_by_a_suspend_and_by_a_resume() {
        let (_d, p, h) = host(true);
        with_files(&h);
        p.end_vmm();
        let rec = h.suspend("vm1").unwrap();
        assert_eq!((rec.state, rec.pid, rec.snapshot_at_ms), (VmState::Suspended, None, None));
        wake(&h).unwrap();
        p.end_vmm();
        p.clear();
        wake(&h).unwrap();
        assert_cold_boot_on_the_same_disk(&p, &h);
    }

    #[test]
    fn a_reboot_of_the_box_keeps_running_and_sleeping_vms() {
        for asleep in [false, true] {
            let (_d, p, h) = host(true);
            with_files(&h);
            p.advance(10_000);
            h.refresh_meters();
            if asleep {
                h.suspend("vm1").unwrap();
            }
            let cfg = h.cfg.clone();
            drop(h);
            p.reboot();
            p.advance(3_600_000);
            p.clear();
            let h = Host::open(cfg, p.clone()).unwrap();
            assert_eq!(h.get("vm1").unwrap().state, VmState::Suspended);
            assert!(!p.log().iter().any(|l| l.starts_with("kill")), "its pid is another process now");
            assert_eq!(h.reports()[0].running_seconds, 10);
            p.clear();
            wake(&h).unwrap();
            let log = p.log();
            let pos = |needle: &str| log.iter().position(|l| l.contains(needle)).unwrap_or_else(|| panic!("{needle} in {log:#?}"));
            // The reboot took the netns: a new one, before the VMM.
            assert!(pos("ip netns del expvm0") < pos("ip netns add expvm0") && pos("ip netns add expvm0") < pos("spawn "));
            if asleep {
                assert!(log.iter().any(|l| l.starts_with("PUT /snapshot/load")), "{log:#?}");
                assert_eq!(h.get("vm1").unwrap().state, VmState::Running);
            } else {
                assert_cold_boot_on_the_same_disk(&p, &h);
            }
        }
    }

    #[test]
    fn a_daemon_restart_leaves_a_running_vm_alone() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        let (cfg, rec) = (h.cfg.clone(), h.get("vm1").unwrap());
        drop(h);
        p.clear();
        let h = Host::open(cfg, p.clone()).unwrap();
        assert_eq!(h.get("vm1").unwrap(), rec);
        assert!(p.log().is_empty(), "{:?}", p.log());
    }

    #[test]
    fn a_failed_wake_can_be_tried_again() {
        let (_d, p, h) = host(true);
        with_files(&h);
        h.suspend("vm1").unwrap();
        // The disk does not open: nothing was started, the snapshot stays good.
        p.fail_exec("cryptsetup open", "No key available with this passphrase.");
        assert!(wake(&h).is_err());
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.pid), (VmState::Suspended, None));
        assert!(rec.snapshot_at_ms.is_some());
        p.fail_exec("no such command", "");
        // It opens and nothing boots: what was started is ended.
        p.fail_api("/mmds");
        p.clear();
        assert!(wake(&h).is_err());
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.pid, rec.snapshot_at_ms), (VmState::Suspended, None, None));
        let log = p.log();
        assert_eq!(log.iter().filter(|l| *l == "kill 4242").count(), 2, "{log:#?}");
        assert_eq!(log.last().unwrap(), "cryptsetup close exp-vm1");
        p.ok_api();
        p.clear();
        wake(&h).unwrap();
        assert_cold_boot_on_the_same_disk(&p, &h);
    }

    #[test]
    fn a_snapshot_is_loaded_once() {
        let (_d, p, h) = host(true);
        with_files(&h);
        h.suspend("vm1").unwrap();
        // The daemon ends right after the guest got its memory back.
        let (p, h) = restarted_at(h, &p, "PUT /snapshot/load", |h| drop(wake(h)));
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.pid, rec.snapshot_at_ms), (VmState::Suspended, None, None));
        p.clear();
        wake(&h).unwrap();
        assert_cold_boot_on_the_same_disk(&p, &h);
        assert!(!h.cfg.layout("vm1").snapshot_dir().exists());
    }

    #[test]
    fn a_snapshot_that_fails_leaves_the_vm_running_or_stops_it_without_one() {
        let (_d, p, h) = host(true);
        with_files(&h);
        p.fail_api("/snapshot/create");
        p.clear();
        assert!(h.suspend("vm1").is_err());
        assert_eq!(h.get("vm1").unwrap().state, VmState::Running);
        assert!(p.log().iter().any(|l| l == "PATCH /vm {\"state\":\"Resumed\"}"), "{:#?}", p.log());
        // It does not even run on.
        p.fail_api("/vm");
        let rec = h.suspend("vm1").unwrap();
        assert_eq!((rec.state, rec.pid, rec.snapshot_at_ms), (VmState::Suspended, None, None));
        p.ok_api();
        p.clear();
        wake(&h).unwrap();
        assert_cold_boot_on_the_same_disk(&p, &h);
    }

    #[test]
    fn a_vm_that_keeps_ending_is_failed_and_a_resume_tries_again() {
        let (_d, p, h) = host(true);
        with_files(&h);
        for n in 1..=ENDS_MAX + 1 {
            p.advance(60_000);
            p.end_vmm();
            h.refresh_meters();
            let state = h.get("vm1").unwrap().state;
            assert_eq!(state, if n > ENDS_MAX { VmState::Failed } else { VmState::Suspended }, "end {n}");
            if state == VmState::Suspended {
                wake(&h).unwrap();
            }
        }
        p.clear();
        wake(&h).unwrap();
        assert_cold_boot_on_the_same_disk(&p, &h);
        // Counted anew; ends far apart never add up.
        for _ in 0..2 * ENDS_MAX {
            p.advance(ENDS_WITHIN_MS / 2);
            p.end_vmm();
            h.refresh_meters();
            assert_eq!(h.get("vm1").unwrap().state, VmState::Suspended);
            wake(&h).unwrap();
        }
    }

    fn next_daemon(h: Host, p: &Arc<FakePlatform>) -> Host {
        let cfg = h.cfg.clone();
        drop(h);
        p.clear();
        Host::open(cfg, p.clone()).unwrap()
    }

    #[test]
    fn a_vm_whose_memory_the_last_daemon_served_boots_again() {
        let (_d, p, h) = host(true);
        with_files(&h);
        h.suspend("vm1").unwrap();
        assert!(wake(&h).unwrap().lazy_memory);
        let h = next_daemon(h, &p);
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.pid, rec.ends_ms.len()), (VmState::Suspended, None, 0), "not its own end");
        assert!(p.log().contains(&"kill 4242".to_string()));
        p.clear();
        assert!(!wake(&h).unwrap().lazy_memory);
        assert_cold_boot_on_the_same_disk(&p, &h);
    }

    #[test]
    fn a_vm_the_last_daemon_paused_runs_on_or_ends() {
        let (_d, p, h) = host(true);
        with_files(&h);
        let (p, h) = restarted_at(h, &p, "PUT /snapshot/create", |h| drop(h.suspend("vm1")));
        assert_eq!(p.log(), ["PATCH /vm {\"state\":\"Resumed\"}"]);
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.paused), (VmState::Running, false));

        // One that does not answer any more.
        {
            let cell = h.vm("vm1").unwrap();
            let mut rec = cell.lock().unwrap();
            rec.paused = true;
            h.save(&rec).unwrap();
        }
        p.fail_api("/vm");
        let h = next_daemon(h, &p);
        assert!(p.log().contains(&"kill 4242".to_string()));
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.paused, rec.pid), (VmState::Suspended, false, None));
    }

    #[test]
    fn a_damaged_record_keeps_its_vm_and_the_others() {
        let (_d, p, h) = host(true);
        with_files(&h);
        h.suspend("vm1").unwrap();
        h.create(req("vm2")).unwrap();
        std::fs::write(h.cfg.layout("vm1").record(), b"").unwrap();
        // An older record, without the fields of today.
        let path = h.cfg.layout("vm2").record();
        let mut old: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for field in ["diskReady", "diskLeftOpen", "paused", "lazyMemory", "endsMs"] {
            assert!(old.as_object_mut().unwrap().remove(field).is_some(), "{field}");
        }
        old["meter"].as_object_mut().unwrap().remove("aliveAtMs").unwrap();
        std::fs::write(&path, old.to_string()).unwrap();
        let h = next_daemon(h, &p);
        let rec = h.get("vm2").unwrap();
        assert_eq!((rec.state, rec.disk_ready, rec.slot), (VmState::Running, true, 1));
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.tier, rec.slot), (VmState::Failed, Tier::S, 0));
        p.clear();
        wake(&h).unwrap();
        assert_cold_boot_on_the_same_disk(&p, &h);
    }

    #[test]
    fn a_vmm_whose_api_never_comes_up_is_ended() {
        let (_d, p, h) = host(true);
        with_files(&h);
        h.suspend("vm1").unwrap();
        p.fail_api("/");
        p.clear();
        assert!(wake(&h).is_err());
        assert!(p.log().contains(&"kill 4242".to_string()), "the VMM, not the jailer: {:#?}", p.log());
        assert_eq!(h.get("vm1").unwrap().pid, None);
    }

    #[test]
    fn a_disk_that_stays_open_takes_no_snapshot_and_no_copy() {
        let (_d, p, h) = host(true);
        with_files(&h);
        p.fail_exec("cryptsetup close", "Device exp-vm1 is still in use.");
        let rec = h.suspend("vm1").unwrap();
        assert_eq!((rec.state, rec.snapshot_at_ms, rec.disk_left_open), (VmState::Suspended, None, true));
        let backup = || h.backup("vm1", Some(Secret::new(b"device-key".to_vec())));
        assert!(format!("{:#}", backup().unwrap_err()).contains("still in use"));
        p.fail_exec("no such command", "");
        p.clear();
        backup().unwrap();
        assert_eq!(p.log()[0], "cryptsetup close exp-vm1");
        assert!(!h.get("vm1").unwrap().disk_left_open);
    }

    #[test]
    fn a_disk_without_a_record_is_never_overwritten() {
        let (_d, _p, h) = host(true);
        let layout = h.cfg.layout("vm1");
        std::fs::create_dir_all(&layout.vm_dir).unwrap();
        std::fs::write(layout.overlay_file(), b"somebody's work").unwrap();
        h.create(req("vm1")).unwrap();
        let kept = std::fs::read_dir(&layout.vm_dir).unwrap().map(|e| e.unwrap().path()).find(|p| p != &layout.overlay_file() && p.to_string_lossy().contains("overlay.img"));
        assert_eq!(std::fs::read(kept.unwrap()).unwrap(), b"somebody's work");
    }

    #[test]
    fn a_failed_reset_leaves_no_disk_to_resume() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        p.fail_exec("cryptsetup luksFormat", "no space");
        assert!(h.reset("vm1", Some(Secret::new(b"new-key".to_vec())), "v1", "expi_again").is_err());
        p.fail_exec("no such command", "");
        assert!(wake(&h).is_err());
        assert_eq!(h.get("vm1").unwrap().state, VmState::Failed);
    }

    #[test]
    fn records_survive_a_daemon_restart() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        h.suspend("vm1").unwrap();
        let cfg = h.cfg.clone();
        drop(h);
        let h = Host::open(cfg, p).unwrap();
        assert_eq!(h.get("vm1").unwrap().state, VmState::Suspended);
    }

    /// A daemon that ends in the middle of `job`, at the command `at`, and the
    /// next one on the same files.
    fn restarted_at(h: Host, p: &FakePlatform, at: &str, job: impl FnOnce(&Host) + Send + 'static) -> (Arc<FakePlatform>, Host) {
        let cfg = h.cfg.clone();
        p.hold_exec(at);
        // Never released: this daemon does nothing more.
        std::thread::spawn(move || job(&h));
        for _ in 0..1000 {
            if p.is_held() {
                let p = Arc::new(FakePlatform::default());
                return (p.clone(), Host::open(cfg, p).unwrap());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the job never reached {at}");
    }

    fn restore_req() -> crate::backup::RestoreVm {
        let key = Some(Secret::new(b"device-key".to_vec()));
        crate::backup::RestoreVm { id: "vm1".into(), tier: Tier::S, image_version: "v1".into(), device_name: "Cloud S".into(), key }
    }

    fn wiped(p: &FakePlatform) -> bool {
        p.log().iter().any(|l| l.ends_with("rm -rf /exp-cloud/vm1"))
    }

    #[test]
    fn a_restore_the_daemon_did_not_finish_is_failed_and_restores_again() {
        // While the backup downloads, and once the VMM is up.
        for (at, vmm) in [("/usr/local/bin/restic", false), ("PUT /actions", true)] {
            let (_d, p, h) = host(true);
            let (p, h) = restarted_at(h, &p, at, |h| drop(h.restore_backup(restore_req())));
            assert_eq!(h.states(), [("vm1".to_string(), VmState::Failed)], "{at}");
            assert!(p.log().is_empty(), "a start touches nothing: {:?}", p.log());
            assert_eq!(h.restore_backup(restore_req()).unwrap().state, VmState::Running);
            let log = p.log();
            assert_eq!(log.iter().any(|l| l == "kill 4242"), vmm, "{at}: {log:#?}");
            assert!(!wiped(&p), "the backups stay");
        }
    }

    #[test]
    fn a_tick_during_a_restore_never_saves_an_older_record() {
        let (_d, p, h) = host(true);
        let h = Arc::new(h);
        p.hold_exec("PUT /actions");
        let job = std::thread::spawn({
            let h = h.clone();
            move || h.restore_backup(restore_req()).unwrap()
        });
        while !p.is_held() {
            std::thread::sleep(Duration::from_millis(10));
        }
        h.watch_all();
        assert!(h.vm("vm1").unwrap().try_lock().is_err(), "the restore holds the record");
        let saved = || Host::open(h.cfg.clone(), p.clone()).unwrap().get("vm1").unwrap();
        assert_eq!(saved().pid, Some(4242));
        p.release_exec();
        assert_eq!(job.join().unwrap().state, VmState::Running);
        assert_eq!((saved().state, saved().pid), (VmState::Running, Some(4242)));
        h.watch_all();
        assert_eq!(saved().state, VmState::Running);
    }

    #[test]
    fn a_pid_of_another_boot_is_never_killed() {
        let killed = |p: &FakePlatform| p.log().iter().any(|l| l.starts_with("kill "));
        let (_d, p, h) = host(true);
        let (p, h) = restarted_at(h, &p, "PUT /actions", |h| drop(h.restore_backup(restore_req())));
        p.reboot();
        h.restore_backup(restore_req()).unwrap();
        assert!(!killed(&p), "{:#?}", p.log());
        // A VM of this boot is still ended.
        h.delete("vm1").unwrap();
        assert!(killed(&p));

        p.clear();
        h.create(req("vm2")).unwrap();
        p.reboot();
        h.delete("vm2").unwrap();
        assert!(!killed(&p));
    }

    #[test]
    fn a_create_the_daemon_did_not_finish_is_failed() {
        let (_d, p, h) = host(true);
        let (p, h) = restarted_at(h, &p, "cryptsetup luksFormat", |h| drop(h.create(req("vm1"))));
        assert_eq!(h.get("vm1").unwrap().state, VmState::Failed);
        assert!(p.log().is_empty());
        h.delete("vm1").unwrap();
    }

    #[test]
    fn a_reset_the_daemon_did_not_finish_is_failed_and_only_a_command_goes_on() {
        // Before the backups are wiped, while they are, and on the new disk.
        for at in ["cryptsetup close", "ssh", "cryptsetup luksFormat"] {
            let (_d, p, h) = host(true);
            h.create(req("vm1")).unwrap();
            p.advance(60_000);
            let (p, h) = restarted_at(h, &p, at, |h| drop(h.reset("vm1", Some(Secret::new(b"new-key".to_vec())), "v1", "expi_again")));
            assert_eq!(h.states(), [("vm1".to_string(), VmState::Failed)], "{at}");
            p.advance(3_600_000);
            assert_eq!(h.meter("vm1").unwrap().running_seconds, 60, "{at}: the hours stopped with the VM");
            h.watch_all();
            assert!(p.log().is_empty(), "{at}: nothing is wiped by itself: {:?}", p.log());
            let rec = h.reset("vm1", Some(Secret::new(b"newer-key".to_vec())), "v1", "expi_third").unwrap();
            assert_eq!(rec.state, VmState::Running, "{at}");
        }
    }

    #[test]
    fn a_failed_reset_is_failed_and_can_be_repeated() {
        let again = |h: &Host| h.reset("vm1", Some(Secret::new(b"new-key".to_vec())), "v1", "expi_again");
        for (at, backups_left) in [("cryptsetup close", true), ("ssh", false), ("cryptsetup luksFormat", false)] {
            let (_d, p, h) = host(true);
            h.create(req("vm1")).unwrap();
            p.clear();
            p.fail_exec(at, "fake failure");
            assert!(again(&h).is_err(), "{at}");
            assert_eq!(h.states(), [("vm1".to_string(), VmState::Failed)], "{at}");
            assert_eq!(wiped(&p), !backups_left, "{at}: a disk that stays open keeps its backups");
            assert!(h.cfg.layout("vm1").overlay_file().exists(), "{at}");
            // The same after a restart of the daemon.
            let h = Host::open(h.cfg.clone(), p.clone()).unwrap();
            assert_eq!(h.get("vm1").unwrap().state, VmState::Failed);
            p.fail_exec("no such command", "");
            assert_eq!(again(&h).unwrap().state, VmState::Running, "{at}");
        }
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        p.fail_api("/actions");
        assert!(again(&h).is_err());
        assert_eq!(h.get("vm1").unwrap().pid, None);
        // The old VMM, and the new one that did not boot: none is left.
        assert_eq!(p.log().iter().filter(|l| *l == "kill 4242").count(), 2);
        p.ok_api();
        again(&h).unwrap();
    }

    #[test]
    fn balloon_and_token_burn() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        h.set_balloon("vm1", 512).unwrap();
        assert!(h.set_balloon("vm1", 2048).is_err());
        h.clear_install_token("vm1").unwrap();
        let log = p.log();
        assert!(log.contains(&"PATCH /balloon {\"amount_mib\":512}".to_string()));
        assert!(log.contains(&"PATCH /mmds {\"exponential\":{\"install_token\":null}}".to_string()));
    }

    #[test]
    fn direct_plain_hosts_skip_luks_and_netns() {
        let (_d, p, h) = host(false);
        let mut r = req("vm1");
        r.key = None;
        h.create(r).unwrap();
        let log = p.log();
        assert!(!log.iter().any(|l| l.contains("cryptsetup") || l.contains("ip netns")));
        assert!(log.iter().any(|l| l.starts_with("mkfs.ext4")));
        assert!(log.iter().any(|l| l.starts_with("spawn /usr/local/bin/firecracker --api-sock")));
    }

    #[test]
    fn host_setup_loads_the_host_ruleset() {
        let (_d, p, h) = host(true);
        p.fail_exec("ip link add expdns0", "RTNETLINK answers: File exists");
        h.setup_host().unwrap();
        assert!(p.log().iter().any(|l| l.starts_with("nft -f") && l.ends_with("host.nft")));
    }

    fn fast_watchdog() -> abuse::WatchdogConfig {
        abuse::WatchdogConfig { sample_secs: 60, busy_permille: 500, flag_after_secs: 120, throttle_after_secs: 120, suspend_after_secs: 120, throttle_permille: 100 }
    }

    /// One minute of a pegged vCPU per sample; the steps that did something.
    fn mine(h: &Host, p: &FakePlatform, cpu: &mut u64, minutes: u32) -> Vec<Step> {
        let mut out = vec![];
        for _ in 0..minutes {
            p.advance(60_000);
            *cpu += 60_000_000;
            p.set_cpu_usec(*cpu);
            let step = h.watch("vm1").unwrap();
            if step != Step::Nothing {
                out.push(step);
            }
        }
        out
    }

    #[test]
    fn the_miner_watchdog_flags_throttles_suspends_and_audits() {
        let (_d, p, mut h) = host(true);
        h.cfg.watchdog = fast_watchdog();
        h.create(req("vm1")).unwrap();
        let mut cpu = 1;
        p.set_cpu_usec(cpu);
        assert_eq!(h.watch("vm1").unwrap(), Step::Nothing, "the baseline");
        p.clear();
        assert_eq!(mine(&h, &p, &mut cpu, 6), vec![Step::Flag, Step::Throttle, Step::Suspend]);
        let log = p.log();
        let cpu_max = log.iter().position(|l| l.ends_with("/sys/fs/cgroup/exponential-cloud/vm1/cpu.max 10000 100000")).expect("throttled cpu.max");
        let snap = log.iter().position(|l| l.starts_with("PUT /snapshot/create")).expect("suspended");
        assert!(cpu_max < snap);
        let rec = h.get("vm1").unwrap();
        assert_eq!((rec.state, rec.watch.stage), (VmState::Suspended, abuse::Stage::Clear));
        let events = h.take_audit();
        let actions: Vec<_> = events.iter().map(|e| (e.kind.as_str(), e.action.as_str())).collect();
        assert_eq!(actions, vec![("miner", "flagged"), ("miner", "throttled"), ("miner", "suspended")]);
        assert!(events[1].detail.contains("cpu.max 10000 100000"), "{:?}", events[1]);
        assert!(h.take_audit().is_empty(), "drained");
        assert_eq!(std::fs::read_to_string(h.audit_log()).unwrap().lines().count(), 3, "kept on the box");
        assert_eq!(h.watch("vm1").unwrap(), Step::Nothing, "a suspended VM is not watched");
    }

    #[test]
    fn a_busy_session_exempts_the_vm_and_lifts_a_throttle() {
        let (_d, p, mut h) = host(true);
        h.cfg.watchdog = fast_watchdog();
        h.create(req("vm1")).unwrap();
        let mut cpu = 1;
        p.set_cpu_usec(cpu);
        h.watch("vm1").unwrap();
        h.set_session_busy("vm1", true).unwrap();
        assert_eq!(mine(&h, &p, &mut cpu, 30), vec![], "a long build in a session");
        h.set_session_busy("vm1", false).unwrap();
        assert_eq!(mine(&h, &p, &mut cpu, 4), vec![Step::Flag, Step::Throttle]);
        h.set_session_busy("vm1", true).unwrap();
        p.clear();
        assert_eq!(mine(&h, &p, &mut cpu, 1), vec![Step::Clear { unthrottle: true }]);
        assert!(p.log().iter().any(|l| l.ends_with("/vm1/cpu.max 200000 100000")), "the tier's cpu.max is back");
        assert_eq!(h.take_audit().last().unwrap().action, "cleared");
        assert!(h.get("vm1").unwrap().session_busy, "persisted");
    }

    #[test]
    fn watch_all_applies_the_egress_cap_without_the_server() {
        let (_d, p, h) = host(true);
        h.create(req("vm1")).unwrap();
        p.set_egress(100_000_000_001);
        h.watch_all();
        assert!(h.get("vm1").unwrap().throttled);
        let e = h.take_audit();
        assert_eq!((e[0].kind.as_str(), e[0].action.as_str()), ("egress", "throttled"));
        assert!(e[0].detail.contains("of 100000000000 bytes"), "{:?}", e[0]);
        h.watch_all();
        assert!(h.take_audit().is_empty(), "audited once");
    }

    #[test]
    fn setup_host_writes_the_resolver_denylist() {
        let (_d, _p, h) = host(false);
        h.setup_host().unwrap();
        let conf = std::fs::read_to_string(h.cfg.data_dir.join("unbound-denylist.conf")).unwrap();
        assert!(conf.contains("local-zone: \"supportxmr.com.\" always_nxdomain"));
    }

    #[test]
    fn cpu_stat_parse() {
        assert_eq!(parse_cpu_usage_usec("usage_usec 991\nuser_usec 5\n"), Some(991));
    }
}
