//! The sync keeper (design v2 §5, phase 1): KeePass files shared through
//! Syncthing pile up conflict copies nobody merges. The keeper finds them
//! ([`naming`], [`scan`]), backs everything up outside the synced folder
//! ([`backup`]) and merges them with one confirmation ([`keeper`], through
//! a [`keeper::MergeTool`]; the real one is [`keepassxc::KeepassxcCli`]).
//! KeePassXC stays the only writer of a `.kdbx` file besides the keeper's one rename of a merge result; the keeper
//! deletes nothing but its own backups past retention.

pub mod backup;
pub mod keeper;
pub mod keepassxc;
pub mod naming;
pub mod scan;

pub use backup::{Backup, BackupError, FileRecord, Manifest};
pub use keeper::{BothChanged, Credentials, EntryRef, Event, Keeper, KeeperConfig, KeeperError, MergeError, MergeTool, Outcome, Phase, Report, Returned, Side, SourceReport, Step};
pub use keepassxc::{KeepassxcCli, Unusable, Version};
pub use naming::{ConflictCopy, ConflictName, Stamp};
pub use scan::{scan, Scan, WatchHandle, Watcher};
