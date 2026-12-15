//! #EDE-314: eDE's taskbar widget library, platform-free. Callers read
//! `/proc`, sysfs, `nvidia-smi` and the weather service themselves and pass the text in;
//! this crate parses it, paces ONE shared sampler and builds the genUI feeds.

pub mod color;
pub mod cpu;
pub mod feed;
pub mod gpu;
pub mod mem;
pub mod places;
pub mod sampler;
pub mod temp;
pub mod weather;

pub use feed::{Snapshot, WidgetInstance, WidgetKind, WidgetLayout, Zone, ZoneId};
pub use sampler::{History, Sampler, Source};
