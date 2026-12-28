//! #EDE-314, #AOS-3: the `system` port's readings (`packages/eengine/fixtures/ports.json`
//! `builtins`, type `Reading`) as the shell's widget apps bind them.

use crate::color;
use crate::cpu::CpuUsage;
use crate::gpu::GpuReading;
use crate::mem::MemInfo;
use crate::sampler::{History, Source};
use crate::temp::{self, Temperature};
use crate::weather::Weather;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The value of a reading that is unavailable.
pub const UNAVAILABLE: &str = "–";
const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

/// The latest readings plus their sparkline series.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub cpu: Option<CpuUsage>,
    pub mem: Option<MemInfo>,
    pub temps: Vec<Temperature>,
    pub gpus: Vec<GpuReading>,
    /// Keyed by [`series`] keys.
    pub history: BTreeMap<String, History>,
}

/// Sparkline series keys.
pub mod series {
    pub const CPU: &str = "cpu";
    pub const RAM: &str = "ram";

    pub fn core(name: &str) -> String {
        format!("cpu/{name}")
    }

    pub fn temp(id: &str) -> String {
        format!("temp/{id}")
    }

    pub fn gpu_load(id: &str) -> String {
        format!("gpu/{id}/load")
    }
}

impl Snapshot {
    /// Appends the readings of the sources read this tick to their series:
    /// a source on a slower cadence (temperatures) gets one point per reading.
    pub fn record(&mut self, sampled: &[Source]) {
        let history = &mut self.history;
        let mut push = |key: String, v: f32| history.entry(key).or_default().push(v);
        if let Some(cpu) = self.cpu.as_ref().filter(|_| sampled.contains(&Source::Cpu)) {
            push(series::CPU.into(), cpu.total);
            for (name, v) in &cpu.cores {
                push(series::core(name), *v);
            }
        }
        if let Some(mem) = self.mem.as_ref().filter(|_| sampled.contains(&Source::Mem)) {
            push(series::RAM.into(), mem.used_percent());
        }
        for t in self.temps.iter().filter(|_| sampled.contains(&Source::Temp)) {
            push(series::temp(&t.id), t.celsius);
        }
        for g in self.gpus.iter().filter(|_| sampled.contains(&Source::Gpu)) {
            if let Some(load) = g.load {
                push(series::gpu_load(&g.id), load);
            }
        }
    }

    /// Drops the readings of the sources nobody shows (`needed` = the others):
    /// shown again, a widget waits for a new one instead of starting with an old one.
    pub fn keep(&mut self, needed: &BTreeSet<Source>) {
        if !needed.contains(&Source::Cpu) {
            self.cpu = None;
        }
        if !needed.contains(&Source::Mem) {
            self.mem = None;
        }
        if !needed.contains(&Source::Temp) {
            self.temps.clear();
        }
        if !needed.contains(&Source::Gpu) {
            self.gpus.clear();
        }
    }

    /// A series' points, rounded to one decimal.
    pub fn series(&self, key: &str) -> Vec<f64> {
        self.history
            .get(key)
            .map(|h| h.values().into_iter().map(|v| (v as f64 * 10.0).round() / 10.0).collect())
            .unwrap_or_default()
    }

    fn temp_for(&self, sensor: &str) -> Option<&Temperature> {
        let chosen = self.temps.iter().find(|t| t.id == sensor);
        chosen.or_else(|| temp::primary_cpu(&self.temps)).or_else(|| self.temps.first())
    }

    fn gpu_for(&self, card: &str) -> Option<&GpuReading> {
        let chosen = self.gpus.iter().find(|g| g.id == card);
        // Unchosen: the first GPU with a reading (an Intel iGPU beside an
        // NVIDIA card reports only its clock).
        chosen.or_else(|| self.gpus.iter().find(|g| gpu_value(g).is_some())).or_else(|| self.gpus.first())
    }
}

pub fn format_percent(v: f32) -> String {
    format!("{}%", (v.clamp(0.0, 100.0) as f64).round() as i64)
}

pub fn format_celsius(c: f32) -> String {
    format!("{} °C", (c as f64).round() as i64)
}

/// GB with one decimal (1 GB = 1024³), whole MB below 1 GB.
pub fn format_bytes(bytes: u64) -> String {
    if bytes >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    } else {
        format!("{} MB", (bytes as f64 / MIB as f64).round() as u64)
    }
}

/// "3.1 / 8.0 GB", in the total's unit.
pub fn format_bytes_pair(used: u64, total: u64) -> String {
    if total >= GIB {
        format!("{:.1} / {:.1} GB", used as f64 / GIB as f64, total as f64 / GIB as f64)
    } else {
        format!("{} / {} MB", (used as f64 / MIB as f64).round() as u64, (total as f64 / MIB as f64).round() as u64)
    }
}

fn gpu_value(g: &GpuReading) -> Option<String> {
    g.load.map(format_percent).or_else(|| g.celsius.map(format_celsius))
}

pub fn row(id: impl Into<String>, title: impl Into<String>, meta: impl Into<String>, values: Vec<f64>) -> Value {
    json!({"id": id.into(), "title": title.into(), "meta": meta.into(), "values": values})
}

/// A `Reading`: its line in whole units, so a steady one feeds (and redraws) nothing.
pub fn reading_of(title: &str, icon: &str, value: Option<String>, values: Vec<f64>, rows: Vec<Value>) -> Value {
    let values: Vec<f64> = values.into_iter().map(f64::round).collect();
    json!({"title": title, "icon": icon, "value": value.as_deref().unwrap_or(UNAVAILABLE), "values": values, "rows": rows, "empty": value.is_none() && rows.is_empty()})
}

/// `system:cpu`, `memory`, `temperature` and `gpu`: `chosen` = the sensor
/// or the card a person chose, `with_rows` = the details' rows too.
pub fn reading(source: Source, chosen: &str, with_rows: bool, snap: &Snapshot) -> Value {
    let rows = if with_rows { rows(source, snap) } else { Vec::new() };
    match source {
        Source::Cpu => reading_of("Processor", "cpu", snap.cpu.as_ref().map(|c| format_percent(c.total)), snap.series(series::CPU), rows),
        Source::Mem => reading_of("Memory", "gauge", snap.mem.map(|m| format_bytes(m.used)), snap.series(series::RAM), rows),
        Source::Temp => {
            let t = snap.temp_for(chosen);
            reading_of("Temperature", "activity", t.map(|t| format_celsius(t.celsius)), t.map(|t| snap.series(&series::temp(&t.id))).unwrap_or_default(), rows)
        }
        Source::Gpu => {
            let g = snap.gpu_for(chosen);
            reading_of("Graphics", "activity", g.and_then(gpu_value), g.map(|g| snap.series(&series::gpu_load(&g.id))).unwrap_or_default(), rows)
        }
    }
}

/// `system:weather`: the last forecast of its place.
pub fn weather(weather: Option<&Weather>) -> Value {
    let mut rows = Vec::new();
    if let Some(w) = weather {
        rows.push(row("now", "Now", format!("{}, {}", format_celsius(w.celsius), w.text), Vec::new()));
        if let Some(wind) = w.wind_kmh {
            rows.push(row("wind", "Wind", format!("{} km/h", (wind as f64).round() as i64), Vec::new()));
        }
    }
    reading_of("Weather", weather.map_or("cloud", |w| w.icon.as_str()), weather.map(|w| format_celsius(w.celsius)), Vec::new(), rows)
}

/// `system:color`: the colour a placement's person picked.
pub fn color(color: Option<(u8, u8, u8)>) -> Value {
    let rows = color.map(|c| vec![row("hex", "Hex", color::hex(c), Vec::new()), row("rgb", "RGB", color::rgb(c), Vec::new())]).unwrap_or_default();
    reading_of("Colour picker", "palette", color.map(color::hex), Vec::new(), rows)
}

/// A source's details; readings that are None are omitted.
fn rows(source: Source, snap: &Snapshot) -> Vec<Value> {
    let mut rows = Vec::new();
    match source {
        Source::Cpu => {
            if let Some(cpu) = &snap.cpu {
                rows.push(row("all", "All cores", format_percent(cpu.total), snap.series(series::CPU)));
                for (i, (name, v)) in cpu.cores.iter().enumerate() {
                    let n = name.strip_prefix("cpu").and_then(|n| n.parse::<usize>().ok()).unwrap_or(i);
                    rows.push(row(name.as_str(), format!("Core {}", n + 1), format_percent(*v), snap.series(&series::core(name))));
                }
            }
        }
        Source::Mem => {
            if let Some(m) = &snap.mem {
                rows.push(row("used", "Used", format_bytes(m.used), snap.series(series::RAM)));
                rows.push(row("available", "Available", format_bytes(m.available), Vec::new()));
                if m.swap_total > 0 {
                    rows.push(row("swap", "Swap", format_bytes_pair(m.swap_used(), m.swap_total), Vec::new()));
                }
            }
        }
        Source::Temp => {
            // The CPU's first (its package, then its cores), then the rest
            // in the machine's order.
            let primary = crate::temp::primary_cpu(&snap.temps).map(|t| t.id.as_str());
            let mut temps: Vec<&crate::temp::Temperature> = snap.temps.iter().collect();
            temps.sort_by_key(|t| if Some(t.id.as_str()) == primary { 0 } else if t.label.starts_with("CPU") { 1 } else { 2 });
            for t in temps {
                rows.push(row(t.id.as_str(), t.label.as_str(), format_celsius(t.celsius), snap.series(&series::temp(&t.id))));
            }
        }
        Source::Gpu => {
            // One adapter: plain titles; several: each titled by its short name.
            let many = snap.gpus.len() > 1;
            for g in &snap.gpus {
                let title = |what: &str| if many { format!("{} {}", short_gpu_name(&g.name), what.to_lowercase()) } else { what.to_string() };
                if let Some(load) = g.load {
                    rows.push(row(format!("{}.load", g.id), title("Load"), format_percent(load), snap.series(&series::gpu_load(&g.id))));
                }
                if let (Some(used), Some(total)) = (g.vram_used, g.vram_total) {
                    rows.push(row(format!("{}.vram", g.id), if many { format!("{} VRAM", short_gpu_name(&g.name)) } else { "VRAM".to_string() }, format_bytes_pair(used, total), Vec::new()));
                }
                if let Some(c) = g.celsius {
                    rows.push(row(format!("{}.temp", g.id), title("Temperature"), format_celsius(c), Vec::new()));
                }
                if let Some(f) = g.freq_mhz {
                    rows.push(row(format!("{}.freq", g.id), title("Frequency"), format!("{f} MHz"), Vec::new()));
                }
            }
        }
    }
    rows
}

/// `NVIDIA GeForce RTX 3080` → `RTX 3080`: the vendor's prefix off.
fn short_gpu_name(name: &str) -> &str {
    ["NVIDIA GeForce ", "NVIDIA ", "AMD Radeon ", "AMD ", "Intel(R) ", "Intel "].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cpu, gpu, mem, temp, weather};

    fn snapshot() -> Snapshot {
        let s1 = cpu::parse_stat(include_str!("../tests/fixtures/proc_stat_1.txt")).unwrap();
        let s2 = cpu::parse_stat(include_str!("../tests/fixtures/proc_stat_2.txt")).unwrap();
        let mut snap = Snapshot {
            cpu: Some(cpu::usage(&s1, &s2)),
            mem: mem::parse_meminfo(include_str!("../tests/fixtures/proc_meminfo.txt")),
            temps: temp::temperatures(&temp::tests::hwmon(temp::tests::AMD)),
            gpus: gpu::parse_nvidia_smi(gpu::tests::NVIDIA),
            history: BTreeMap::new(),
        };
        snap.record(&Source::ALL);
        snap
    }

    #[test]
    fn a_reading_is_its_value_and_line() {
        let snap = snapshot();
        let short = |s: Source| reading(s, "", false, &snap);
        assert_eq!(short(Source::Cpu), json!({"title": "Processor", "icon": "cpu", "value": "37%", "values": [37.0], "rows": [], "empty": false}));
        assert_eq!(short(Source::Mem), json!({"title": "Memory", "icon": "gauge", "value": "9.2 GB", "values": [30.0], "rows": [], "empty": false}));
        assert_eq!(short(Source::Temp), json!({"title": "Temperature", "icon": "activity", "value": "48 °C", "values": [48.0], "rows": [], "empty": false}));
        assert_eq!(short(Source::Gpu), json!({"title": "Graphics", "icon": "activity", "value": "17%", "values": [17.0], "rows": [], "empty": false}));
        // Chosen: that sensor, that card (no load, no temperature: never shown as 0).
        assert_eq!(reading(Source::Temp, "nvme.temp1", false, &snap)["value"], "39 °C");
        assert_eq!(reading(Source::Gpu, "nvidia1", false, &snap)["value"], "–");
        for source in Source::ALL {
            let none = reading(source, "", true, &Snapshot::default());
            assert_eq!((none["value"].as_str(), none["values"].clone(), none["empty"].as_bool()), (Some("–"), json!([]), Some(true)));
        }
    }

    #[test]
    fn an_unchosen_gpu_is_the_first_with_a_reading() {
        let card = |id: &str, load: Option<f32>| GpuReading { id: id.into(), name: id.into(), vendor: crate::gpu::GpuVendor::Intel, load, vram_used: None, vram_total: None, celsius: None, freq_mhz: Some(300) };
        let snap = Snapshot { gpus: vec![card("card0", None), card("nvidia0", Some(7.0))], ..Default::default() };
        assert_eq!(reading(Source::Gpu, "", false, &snap)["value"], "7%");
    }

    #[test]
    fn the_details_rows() {
        let snap = snapshot();
        let rows = |s: Source| reading(s, "", true, &snap)["rows"].clone();
        let cpu = rows(Source::Cpu);
        assert_eq!(cpu.as_array().unwrap().len(), 9);
        assert_eq!(cpu[0], json!({"id": "all", "title": "All cores", "meta": "37%", "values": [37.0]}));
        assert_eq!(cpu[8], json!({"id": "cpu7", "title": "Core 8", "meta": "16%", "values": [16.0]}));
        assert_eq!(
            rows(Source::Mem),
            json!([
                {"id": "used", "title": "Used", "meta": "9.2 GB", "values": [29.6]},
                {"id": "available", "title": "Available", "meta": "21.9 GB", "values": []},
                {"id": "swap", "title": "Swap", "meta": "1.0 / 8.0 GB", "values": []},
            ])
        );
        let temps = rows(Source::Temp);
        assert_eq!(temps.as_array().unwrap().len(), 9);
        // The CPU first.
        assert_eq!(temps[0], json!({"id": "k10temp.temp1", "title": "CPU", "meta": "48 °C", "values": [48.3]}));
        assert_eq!(
            rows(Source::Gpu),
            json!([
                {"id": "nvidia0.load", "title": "RTX 3080 load", "meta": "17%", "values": [17.0]},
                {"id": "nvidia0.vram", "title": "RTX 3080 VRAM", "meta": "3.1 / 10.0 GB", "values": []},
                {"id": "nvidia0.temp", "title": "RTX 3080 temperature", "meta": "48 °C", "values": []},
                {"id": "nvidia1.vram", "title": "GTX 1050 Ti VRAM", "meta": "0.5 / 4.0 GB", "values": []},
            ])
        );
    }

    #[test]
    fn the_weather_and_the_colour() {
        let vienna = weather::parse_compact(weather::tests::COMPACT, "Vienna").unwrap();
        assert_eq!(
            super::weather(Some(&vienna)),
            json!({"title": "Weather", "icon": "droplet", "value": "5 °C", "values": [], "empty": false, "rows": [
                {"id": "now", "title": "Now", "meta": "5 °C, Rain", "values": []},
                {"id": "wind", "title": "Wind", "meta": "21 km/h", "values": []},
            ]})
        );
        assert_eq!(super::weather(None)["empty"], true);
        assert_eq!(
            super::color(Some((169, 181, 255))),
            json!({"title": "Colour picker", "icon": "palette", "value": "#A9B5FF", "values": [], "empty": false, "rows": [
                {"id": "hex", "title": "Hex", "meta": "#A9B5FF", "values": []},
                {"id": "rgb", "title": "RGB", "meta": "rgb(169, 181, 255)", "values": []},
            ]})
        );
        assert_eq!(super::color(None)["value"], "–");
    }

    #[test]
    fn byte_formatting() {
        assert_eq!(format_bytes(9_651_708 * 1024), "9.2 GB");
        assert_eq!(format_bytes(512 << 20), "512 MB");
        assert_eq!(format_bytes(1 << 30), "1.0 GB");
        assert_eq!(format_bytes_pair(300 << 20, 512 << 20), "300 / 512 MB");
        assert_eq!(format_celsius(-0.3), "0 °C");
        assert_eq!(format_percent(140.0), "100%");
    }

}
