//! #EDE-314: the data the genUI Express documents render (taskbar strip,
//! popup detail, add-widget picker) and the widget layout in shell.json.

use crate::color;
use crate::cpu::CpuUsage;
use crate::gpu::GpuReading;
use crate::mem::MemInfo;
use crate::sampler::History;
use crate::temp::{self, Temperature};
use crate::places::Place;
use crate::weather::{ForecastProvider, Weather};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// The value of a widget whose reading is unavailable.
pub const UNAVAILABLE: &str = "–";
const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;

/// A widget kind; an unknown one from a newer shell.json is kept as `Other`
/// and skipped by the feeds.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WidgetKind {
    Cpu,
    Ram,
    Temp,
    Gpu,
    Color,
    Weather,
    Other(String),
}

impl WidgetKind {
    /// The picker's fixed order.
    pub const CATALOGUE: [WidgetKind; 6] =
        [WidgetKind::Cpu, WidgetKind::Ram, WidgetKind::Temp, WidgetKind::Gpu, WidgetKind::Color, WidgetKind::Weather];

    pub fn as_str(&self) -> &str {
        match self {
            Self::Cpu => "cpu",
            Self::Ram => "ram",
            Self::Temp => "temp",
            Self::Gpu => "gpu",
            Self::Color => "color",
            Self::Weather => "weather",
            Self::Other(kind) => kind,
        }
    }

    pub fn parse(kind: &str) -> Self {
        match kind {
            "cpu" => Self::Cpu,
            "ram" => Self::Ram,
            "temp" => Self::Temp,
            "gpu" => Self::Gpu,
            "color" => Self::Color,
            "weather" => Self::Weather,
            other => Self::Other(other.to_string()),
        }
    }

    pub fn is_known(&self) -> bool {
        !matches!(self, Self::Other(_))
    }

    /// The accessible name, popup title and picker title.
    pub fn title(&self) -> &str {
        match self {
            Self::Cpu => "Processor",
            Self::Ram => "Memory",
            Self::Temp => "Temperature",
            Self::Gpu => "Graphics",
            Self::Color => "Colour picker",
            Self::Weather => "Weather",
            Self::Other(kind) => kind,
        }
    }

    /// The icon with no live reading (weather shows its condition's icon).
    pub fn icon(&self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Ram => "gauge",
            Self::Temp | Self::Gpu => "activity",
            Self::Color => "palette",
            Self::Weather => "cloud",
            Self::Other(_) => "activity",
        }
    }
}

impl Serialize for WidgetKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for WidgetKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(|k| Self::parse(&k))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoneId {
    Left,
    Center,
    Right,
}

impl ZoneId {
    pub const ALL: [ZoneId; 3] = [ZoneId::Left, ZoneId::Center, ZoneId::Right];

    fn prev(self) -> Option<Self> {
        match self {
            Self::Left => None,
            Self::Center => Some(Self::Left),
            Self::Right => Some(Self::Center),
        }
    }

    fn next(self) -> Option<Self> {
        match self {
            Self::Left => Some(Self::Center),
            Self::Center => Some(Self::Right),
            Self::Right => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetInstance {
    pub id: String,
    pub kind: WidgetKind,
    /// Per instance: `sensor` (a temperature id), `gpu` (a GPU id), the
    /// weather city…
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub settings: Map<String, Value>,
}

impl WidgetInstance {
    pub fn new(id: impl Into<String>, kind: WidgetKind) -> Self {
        Self { id: id.into(), kind, settings: Map::new() }
    }

    fn setting(&self, key: &str) -> Option<&str> {
        self.settings.get(key).and_then(Value::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    pub id: ZoneId,
    #[serde(default)]
    pub widgets: Vec<WidgetInstance>,
}

/// The taskbar's widgets as shell.json keeps them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetLayout {
    #[serde(default)]
    pub zones: Vec<Zone>,
}

impl Default for WidgetLayout {
    fn default() -> Self {
        Self { zones: ZoneId::ALL.iter().map(|&id| Zone { id, widgets: Vec::new() }).collect() }
    }
}

impl WidgetLayout {
    pub fn zone(&self, id: ZoneId) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    fn zone_mut(&mut self, id: ZoneId) -> &mut Zone {
        if let Some(i) = self.zones.iter().position(|z| z.id == id) {
            return &mut self.zones[i];
        }
        self.zones.push(Zone { id, widgets: Vec::new() });
        self.zones.last_mut().expect("just pushed")
    }

    pub fn find(&self, id: &str) -> Option<(ZoneId, usize)> {
        self.zones.iter().find_map(|z| z.widgets.iter().position(|w| w.id == id).map(|i| (z.id, i)))
    }

    pub fn get(&self, id: &str) -> Option<&WidgetInstance> {
        self.find(id).and_then(|(z, i)| self.zone(z).map(|z| &z.widgets[i]))
    }

    /// Adds a new instance (`<kind>-<n>`) at `index` (clamped); returns its id.
    pub fn add(&mut self, kind: WidgetKind, zone: ZoneId, index: usize) -> String {
        let id = (1..).map(|n| format!("{}-{n}", kind.as_str())).find(|id| self.find(id).is_none()).expect("unbounded");
        let widgets = &mut self.zone_mut(zone).widgets;
        widgets.insert(index.min(widgets.len()), WidgetInstance::new(id.clone(), kind));
        id
    }

    /// Removes an instance; the result undoes through [`Self::restore`].
    pub fn remove(&mut self, id: &str) -> Option<(ZoneId, usize, WidgetInstance)> {
        let (zone, index) = self.find(id)?;
        Some((zone, index, self.zone_mut(zone).widgets.remove(index)))
    }

    pub fn restore(&mut self, zone: ZoneId, index: usize, widget: WidgetInstance) {
        if self.find(&widget.id).is_some() {
            return;
        }
        let widgets = &mut self.zone_mut(zone).widgets;
        widgets.insert(index.min(widgets.len()), widget);
    }

    /// Move left (< 0) / right (> 0) by `delta` places, spilling into the
    /// neighbouring zone at a zone's edge. False when nothing moved.
    pub fn move_by(&mut self, id: &str, delta: i32) -> bool {
        let mut moved = false;
        for _ in 0..delta.unsigned_abs() {
            if !self.step(id, delta > 0) {
                break;
            }
            moved = true;
        }
        moved
    }

    fn step(&mut self, id: &str, right: bool) -> bool {
        let Some((zone, i)) = self.find(id) else { return false };
        let widgets = &mut self.zone_mut(zone).widgets;
        if right && i + 1 < widgets.len() {
            widgets.swap(i, i + 1);
            return true;
        }
        if !right && i > 0 {
            widgets.swap(i, i - 1);
            return true;
        }
        let Some(neighbour) = (if right { zone.next() } else { zone.prev() }) else { return false };
        let widget = widgets.remove(i);
        let target = &mut self.zone_mut(neighbour).widgets;
        if right {
            target.insert(0, widget);
        } else {
            target.push(widget);
        }
        true
    }

    /// Moves an instance to the end of `zone`. False when absent or already there.
    pub fn move_to_zone(&mut self, id: &str, zone: ZoneId) -> bool {
        match self.find(id) {
            Some((from, _)) if from != zone => {
                let (_, _, widget) = self.remove(id).expect("found");
                self.zone_mut(zone).widgets.push(widget);
                true
            }
            _ => false,
        }
    }
}

/// The latest readings plus their sparkline series.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub cpu: Option<CpuUsage>,
    pub mem: Option<MemInfo>,
    pub temps: Vec<Temperature>,
    pub gpus: Vec<GpuReading>,
    pub weather: Option<Weather>,
    pub color: Option<(u8, u8, u8)>,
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
    /// Appends the current readings to their series (call after each sample).
    pub fn record(&mut self) {
        self.record_sampled(&crate::sampler::Source::ALL);
    }

    /// [`Snapshot::record`] of the sources read this tick alone: a source on
    /// a slower cadence (temperatures) gets one point per reading.
    pub fn record_sampled(&mut self, sampled: &[crate::sampler::Source]) {
        use crate::sampler::Source;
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

    /// A series' points, rounded to one decimal.
    pub fn series(&self, key: &str) -> Vec<f64> {
        self.history
            .get(key)
            .map(|h| h.values().into_iter().map(|v| (v as f64 * 10.0).round() / 10.0).collect())
            .unwrap_or_default()
    }

    fn temp_for(&self, widget: Option<&WidgetInstance>) -> Option<&Temperature> {
        let chosen = widget.and_then(|w| w.setting("sensor")).and_then(|id| self.temps.iter().find(|t| t.id == id));
        chosen.or_else(|| temp::primary_cpu(&self.temps)).or_else(|| self.temps.first())
    }

    fn gpu_for(&self, widget: Option<&WidgetInstance>) -> Option<&GpuReading> {
        let chosen = widget.and_then(|w| w.setting("gpu")).and_then(|id| self.gpus.iter().find(|g| g.id == id));
        // Unchosen: the first GPU with a reading (an Intel iGPU beside an
        // NVIDIA card reports only its clock).
        chosen.or_else(|| self.gpus.iter().find(|g| gpu_value(g).is_some())).or_else(|| self.gpus.first())
    }

    fn weather_icon(&self) -> &str {
        self.weather.as_ref().map_or(WidgetKind::Weather.icon(), |w| w.icon.as_str())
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

/// The taskbar strip: one item per known widget, in order.
pub fn strip(widgets: &[WidgetInstance], snap: &Snapshot) -> Value {
    let items: Vec<Value> = widgets
        .iter()
        .filter(|w| w.kind.is_known())
        .map(|w| {
            let (value, values, icon) = match &w.kind {
                WidgetKind::Cpu => (snap.cpu.as_ref().map(|c| format_percent(c.total)), snap.series(series::CPU), "cpu"),
                WidgetKind::Ram => (snap.mem.map(|m| format_bytes(m.used)), snap.series(series::RAM), "gauge"),
                WidgetKind::Temp => {
                    let t = snap.temp_for(Some(w));
                    (t.map(|t| format_celsius(t.celsius)), t.map(|t| snap.series(&series::temp(&t.id))).unwrap_or_default(), w.kind.icon())
                }
                WidgetKind::Gpu => {
                    let g = snap.gpu_for(Some(w));
                    (g.and_then(gpu_value), g.map(|g| snap.series(&series::gpu_load(&g.id))).unwrap_or_default(), w.kind.icon())
                }
                WidgetKind::Color => (snap.color.map(color::hex), Vec::new(), "palette"),
                WidgetKind::Weather => (snap.weather.as_ref().map(|w| format_celsius(w.celsius)), Vec::new(), snap.weather_icon()),
                WidgetKind::Other(_) => unreachable!("filtered"),
            };
            // The strip's line in whole units: a steady reading feeds (and
            // redraws) nothing.
            let values: Vec<f64> = values.into_iter().map(f64::round).collect();
            json!({
                "id": w.id,
                "kind": w.kind.as_str(),
                "label": w.kind.title(),
                "value": value.as_deref().unwrap_or(UNAVAILABLE),
                "values": values,
                "icon": icon,
            })
        })
        .collect();
    Value::Array(items)
}

fn row(id: impl Into<String>, title: impl Into<String>, meta: impl Into<String>, values: Vec<f64>) -> Value {
    json!({"id": id.into(), "title": title.into(), "meta": meta.into(), "values": values})
}

/// A widget's popup: a title and its rows; readings that are None are omitted.
pub fn detail(kind: &WidgetKind, snap: &Snapshot) -> Value {
    let mut rows = Vec::new();
    match kind {
        WidgetKind::Cpu => {
            if let Some(cpu) = &snap.cpu {
                rows.push(row("all", "All cores", format_percent(cpu.total), snap.series(series::CPU)));
                for (i, (name, v)) in cpu.cores.iter().enumerate() {
                    let n = name.strip_prefix("cpu").and_then(|n| n.parse::<usize>().ok()).unwrap_or(i);
                    rows.push(row(name.as_str(), format!("Core {}", n + 1), format_percent(*v), snap.series(&series::core(name))));
                }
            }
        }
        WidgetKind::Ram => {
            if let Some(m) = &snap.mem {
                rows.push(row("used", "Used", format_bytes(m.used), snap.series(series::RAM)));
                rows.push(row("available", "Available", format_bytes(m.available), Vec::new()));
                if m.swap_total > 0 {
                    rows.push(row("swap", "Swap", format_bytes_pair(m.swap_used(), m.swap_total), Vec::new()));
                }
            }
        }
        WidgetKind::Temp => {
            // The CPU's first (its package, then its cores), then the rest
            // in the machine's order.
            let primary = crate::temp::primary_cpu(&snap.temps).map(|t| t.id.as_str());
            let mut temps: Vec<&crate::temp::Temperature> = snap.temps.iter().collect();
            temps.sort_by_key(|t| if Some(t.id.as_str()) == primary { 0 } else if t.label.starts_with("CPU") { 1 } else { 2 });
            for t in temps {
                rows.push(row(t.id.as_str(), t.label.as_str(), format_celsius(t.celsius), snap.series(&series::temp(&t.id))));
            }
        }
        WidgetKind::Gpu => {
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
        WidgetKind::Weather => {
            if let Some(w) = &snap.weather {
                rows.push(row("now", "Now", format!("{}, {}", format_celsius(w.celsius), w.text), Vec::new()));
                if let Some(wind) = w.wind_kmh {
                    rows.push(row("wind", "Wind", format!("{} km/h", (wind as f64).round() as i64), Vec::new()));
                }
            }
        }
        WidgetKind::Color => {
            if let Some(c) = snap.color {
                rows.push(row("hex", "Hex", color::hex(c), Vec::new()));
                rows.push(row("rgb", "RGB", color::rgb(c), Vec::new()));
            }
        }
        WidgetKind::Other(_) => {}
    }
    json!({"title": kind.title(), "rows": rows})
}

/// The weather widget's place (`settings.place`), picked from the bundled
/// list. None = nothing is fetched: the widget is off until a person adds
/// it AND picks a place, so the shell registers it with the sampler only
/// then.
pub fn weather_place(widget: &WidgetInstance) -> Option<Place> {
    (widget.kind == WidgetKind::Weather).then(|| widget.settings.get("place").and_then(|p| serde_json::from_value(p.clone()).ok())).flatten()
}

pub fn set_weather_place(widget: &mut WidgetInstance, place: &Place) {
    widget.settings.insert("place".into(), serde_json::to_value(place).unwrap_or(Value::Null));
}

/// `$/widgets/detail/places`: a place search's results, for the list under
/// the city field (a press picks `index`).
pub fn place_results(found: &[&Place]) -> Value {
    json!(found.iter().enumerate().map(|(i, p)| json!({"index": i.to_string(), "label": p.label()})).collect::<Vec<_>>())
}

/// `$/widgets/detail` (apps/ede/ui/applet-widget.express): [`detail`] for
/// one widget on the panel, with its id, its actions (the colour picker's
/// Pick colour and copies, the weather's Refresh), and for the weather its
/// place, where the forecast comes from (the person's address reaches that
/// service) and the credit its licence asks for.
pub fn popup(widget: &WidgetInstance, snap: &Snapshot, weather: &dyn ForecastProvider) -> Value {
    let mut out = detail(&widget.kind, snap);
    let empty = out["rows"].as_array().is_none_or(Vec::is_empty);
    let place = weather_place(widget);
    let action = |action: &str, label: &str| json!({"action": action, "label": label});
    let (actions, empty_text) = match &widget.kind {
        WidgetKind::Color => (vec![action("pick", "Pick colour"), action("copy_hex", "Copy hex"), action("copy_rgb", "Copy RGB")], "No colour picked yet"),
        WidgetKind::Weather if place.is_none() => (Vec::new(), "Pick a place"),
        WidgetKind::Weather => (vec![action("refresh", "Refresh")], "No weather yet"),
        _ => (Vec::new(), "Not available on this machine"),
    };
    let actions: Vec<Value> = actions.into_iter().filter(|a| !(empty && a["action"].as_str().is_some_and(|a| a.starts_with("copy_")))).collect();
    let is_weather = widget.kind == WidgetKind::Weather;
    let credit = weather.credit();
    out["id"] = json!(widget.id);
    out["kind"] = json!(widget.kind.as_str());
    out["actions"] = json!(actions);
    out["city"] = json!(place.as_ref().map(Place::label).unwrap_or_default());
    out["places"] = json!([]);
    out["showCity"] = json!(is_weather);
    out["privacy"] = json!(if is_weather { format!("Forecast fetched from {}", weather.name()) } else { String::new() });
    // The data's licence (CC BY 4.0): credited, with a link, wherever shown.
    out["attribution"] = json!(is_weather && snap.weather.is_some());
    out["creditLabel"] = json!(credit.label);
    out["creditUrl"] = json!(credit.url);
    out["empty"] = json!(empty);
    out["emptyText"] = json!(empty_text);
    out
}

/// `$/widgets/picker` (apps/ede/ui/widget-picker.express): [`picker`] plus
/// the panel area new widgets go to and how many were added while it is
/// open.
pub fn picker_page(query: &str, zone: ZoneId, added: &[WidgetKind], added_now: usize, snap: &Snapshot) -> Value {
    let mut out = picker(query, added, snap);
    let label = |z: ZoneId| match z {
        ZoneId::Left => "Left panel area",
        ZoneId::Center => "Centre panel area",
        ZoneId::Right => "Right panel area",
    };
    let value = |z: ZoneId| serde_json::to_value(z).unwrap_or(Value::Null);
    out["empty"] = json!(out["items"].as_array().is_none_or(Vec::is_empty));
    out["zone"] = value(zone);
    out["zoneLabel"] = json!(label(zone));
    out["zones"] = json!(ZoneId::ALL.iter().map(|z| json!({"label": label(*z), "value": value(*z)})).collect::<Vec<_>>());
    out["addedText"] = json!(match added_now {
        0 => String::new(),
        1 => "1 widget added".to_string(),
        n => format!("{n} widgets added"),
    });
    out
}

/// `NVIDIA GeForce RTX 3080` → `RTX 3080`: the vendor's prefix off.
fn short_gpu_name(name: &str) -> &str {
    ["NVIDIA GeForce ", "NVIDIA ", "AMD Radeon ", "AMD ", "Intel(R) ", "Intel "].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(name)
}

fn sample(kind: &WidgetKind, snap: &Snapshot) -> String {
    let or_dash = |v: Option<String>| v.unwrap_or_else(|| UNAVAILABLE.to_string());
    match kind {
        WidgetKind::Cpu => format!("CPU   {}", or_dash(snap.cpu.as_ref().map(|c| format_percent(c.total)))),
        WidgetKind::Ram => format!("RAM   {}", or_dash(snap.mem.map(|m| format_bytes(m.used)))),
        WidgetKind::Temp => match snap.temp_for(None) {
            Some(t) => format!("{}   {}", t.label, format_celsius(t.celsius)),
            None => format!("CPU   {UNAVAILABLE}"),
        },
        WidgetKind::Gpu => format!("GPU   {}", or_dash(snap.gpu_for(None).and_then(gpu_value))),
        WidgetKind::Color => or_dash(snap.color.map(color::hex)),
        WidgetKind::Weather => {
            or_dash(snap.weather.as_ref().map(|w| format!("{}   {}", w.city, format_celsius(w.celsius))))
        }
        WidgetKind::Other(_) => String::new(),
    }
}

/// The add-widget picker, filtered case-insensitively over title and kind.
/// Several instances of a kind are allowed: `added` only labels the button.
pub fn picker(query: &str, added: &[WidgetKind], snap: &Snapshot) -> Value {
    let q = query.trim().to_lowercase();
    let items: Vec<Value> = WidgetKind::CATALOGUE
        .iter()
        .filter(|k| q.is_empty() || k.title().to_lowercase().contains(&q) || k.as_str().contains(&q))
        .map(|k| {
            json!({
                "kind": k.as_str(),
                "title": k.title(),
                "sample": sample(k, snap),
                "added": added.contains(k),
                "icon": if *k == WidgetKind::Weather { snap.weather_icon() } else { k.icon() },
            })
        })
        .collect();
    json!({"query": query, "items": items})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cpu, gpu, mem, temp, weather};
    use crate::weather::MetNorway;

    fn snapshot() -> Snapshot {
        let s1 = cpu::parse_stat(include_str!("../tests/fixtures/proc_stat_1.txt")).unwrap();
        let s2 = cpu::parse_stat(include_str!("../tests/fixtures/proc_stat_2.txt")).unwrap();
        let mut snap = Snapshot {
            cpu: Some(cpu::usage(&s1, &s2)),
            mem: mem::parse_meminfo(include_str!("../tests/fixtures/proc_meminfo.txt")),
            temps: temp::temperatures(&temp::tests::hwmon(temp::tests::AMD)),
            gpus: gpu::parse_nvidia_smi(gpu::tests::NVIDIA),
            weather: weather::parse_compact(weather::tests::COMPACT, "Vienna").ok(),
            color: Some((169, 181, 255)),
            history: BTreeMap::new(),
        };
        snap.record();
        snap
    }

    fn widgets() -> Vec<WidgetInstance> {
        ["cpu", "ram", "clock", "temp", "gpu", "color", "weather"]
            .iter()
            .map(|k| WidgetInstance::new(format!("{k}-1"), WidgetKind::parse(k)))
            .collect()
    }

    #[test]
    fn strip_shape() {
        assert_eq!(
            strip(&widgets(), &snapshot()),
            json!([
                {"id": "cpu-1", "kind": "cpu", "label": "Processor", "value": "37%", "values": [37.0], "icon": "cpu"},
                {"id": "ram-1", "kind": "ram", "label": "Memory", "value": "9.2 GB", "values": [30.0], "icon": "gauge"},
                {"id": "temp-1", "kind": "temp", "label": "Temperature", "value": "48 °C", "values": [48.0], "icon": "activity"},
                {"id": "gpu-1", "kind": "gpu", "label": "Graphics", "value": "17%", "values": [17.0], "icon": "activity"},
                {"id": "color-1", "kind": "color", "label": "Colour picker", "value": "#A9B5FF", "values": [], "icon": "palette"},
                {"id": "weather-1", "kind": "weather", "label": "Weather", "value": "5 °C", "values": [], "icon": "droplet"},
            ])
        );
    }

    #[test]
    fn strip_unavailable_and_settings() {
        let empty = strip(&widgets(), &Snapshot::default());
        let items = empty.as_array().unwrap();
        assert_eq!(items.len(), 6);
        assert!(items.iter().all(|i| i["value"] == "–" && i["values"] == json!([])));

        let mut w = WidgetInstance::new("temp-2", WidgetKind::Temp);
        w.settings.insert("sensor".into(), json!("nvme.temp1"));
        let mut g = WidgetInstance::new("gpu-2", WidgetKind::Gpu);
        g.settings.insert("gpu".into(), json!("nvidia1"));
        let s = strip(&[w, g], &snapshot());
        assert_eq!(s[0]["value"], "39 °C");
        // No load, no temperature on the second GPU: never shown as 0.
        assert_eq!(s[1]["value"], "–");
    }

    #[test]
    fn an_unchosen_gpu_is_the_first_with_a_reading() {
        let reading = |id: &str, load: Option<f32>| GpuReading { id: id.into(), name: id.into(), vendor: crate::gpu::GpuVendor::Intel, load, vram_used: None, vram_total: None, celsius: None, freq_mhz: Some(300) };
        let snap = Snapshot { gpus: vec![reading("card0", None), reading("nvidia0", Some(7.0))], ..Default::default() };
        let s = strip(&[WidgetInstance::new("gpu-1", WidgetKind::Gpu)], &snap);
        assert_eq!(s[0]["value"], "7%");
    }

    #[test]
    fn popup_and_picker_page() {
        let snap = snapshot();
        let mut colour = WidgetInstance { id: "color-1".into(), kind: WidgetKind::Color, settings: Default::default() };
        let met = MetNorway::new("1");
        let p = popup(&colour, &snap, &met);
        assert_eq!((p["id"].as_str(), p["empty"].as_bool(), p["showCity"].as_bool()), (Some("color-1"), Some(false), Some(false)));
        assert_eq!(p["actions"][0], json!({"action": "pick", "label": "Pick colour"}));
        assert_eq!(p["actions"].as_array().unwrap().len(), 3);
        let p = popup(&colour, &Snapshot::default(), &met);
        assert_eq!((p["actions"].as_array().unwrap().len(), p["emptyText"].as_str()), (1, Some("No colour picked yet")));
        colour.kind = WidgetKind::Weather;
        let p = popup(&colour, &Snapshot::default(), &met);
        assert_eq!((p["showCity"].as_bool(), p["emptyText"].as_str(), p["actions"].as_array().unwrap().len()), (Some(true), Some("Pick a place"), 0));
        assert_eq!((p["privacy"].as_str(), p["attribution"].as_bool()), (Some("Forecast fetched from MET Norway"), Some(false)));
        assert_eq!(weather_place(&colour), None);
        set_weather_place(&mut colour, &weather::tests::vienna());
        assert_eq!(weather_place(&colour), Some(weather::tests::vienna()));
        let p = popup(&colour, &snap, &met);
        assert_eq!((p["city"].as_str(), p["attribution"].as_bool(), p["creditLabel"].as_str()), (Some("Vienna, AT"), Some(true), Some("Weather data from MET Norway")));
        assert_eq!(p["actions"][0]["action"], "refresh");
        let places = crate::places::Places::parse("Vienna\tAT\tVienna\t48.2085\t16.3721\t1\nVienna\tUS\tVirginia\t38.9\t-77.26\t1\n");
        assert_eq!(place_results(&places.search("vienna", 5)), json!([{"index": "0", "label": "Vienna, AT"}, {"index": "1", "label": "Vienna, Virginia, US"}]));
        let gpu = WidgetInstance { id: "gpu-1".into(), kind: WidgetKind::Gpu, settings: Default::default() };
        assert_eq!(popup(&gpu, &Snapshot::default(), &met)["emptyText"], "Not available on this machine");

        let page = picker_page("", ZoneId::Right, &[WidgetKind::Cpu], 1, &snap);
        assert_eq!((page["zone"].as_str(), page["zoneLabel"].as_str(), page["addedText"].as_str(), page["empty"].as_bool()), (Some("right"), Some("Right panel area"), Some("1 widget added"), Some(false)));
        assert_eq!(page["zones"][1], json!({"label": "Centre panel area", "value": "center"}));
        assert_eq!(picker_page("zzz", ZoneId::Left, &[], 0, &snap)["empty"], true);
    }

    #[test]
    fn detail_cpu() {
        let d = detail(&WidgetKind::Cpu, &snapshot());
        assert_eq!(d["title"], "Processor");
        let rows = d["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 9);
        assert_eq!(rows[0], json!({"id": "all", "title": "All cores", "meta": "37%", "values": [37.0]}));
        assert_eq!(rows[1], json!({"id": "cpu0", "title": "Core 1", "meta": "10%", "values": [10.0]}));
        assert_eq!(rows[8], json!({"id": "cpu7", "title": "Core 8", "meta": "16%", "values": [16.0]}));
    }

    #[test]
    fn detail_ram_temp_gpu_weather_color() {
        let snap = snapshot();
        assert_eq!(
            detail(&WidgetKind::Ram, &snap),
            json!({"title": "Memory", "rows": [
                {"id": "used", "title": "Used", "meta": "9.2 GB", "values": [29.6]},
                {"id": "available", "title": "Available", "meta": "21.9 GB", "values": []},
                {"id": "swap", "title": "Swap", "meta": "1.0 / 8.0 GB", "values": []},
            ]})
        );
        let temps = detail(&WidgetKind::Temp, &snap);
        assert_eq!(temps["rows"].as_array().unwrap().len(), 9);
        // The CPU first.
        assert_eq!(temps["rows"][0], json!({"id": "k10temp.temp1", "title": "CPU", "meta": "48 °C", "values": [48.3]}));
        assert_eq!(
            detail(&WidgetKind::Gpu, &snap),
            json!({"title": "Graphics", "rows": [
                {"id": "nvidia0.load", "title": "RTX 3080 load", "meta": "17%", "values": [17.0]},
                {"id": "nvidia0.vram", "title": "RTX 3080 VRAM", "meta": "3.1 / 10.0 GB", "values": []},
                {"id": "nvidia0.temp", "title": "RTX 3080 temperature", "meta": "48 °C", "values": []},
                {"id": "nvidia1.vram", "title": "GTX 1050 Ti VRAM", "meta": "0.5 / 4.0 GB", "values": []},
            ]})
        );
        assert_eq!(
            detail(&WidgetKind::Weather, &snap),
            json!({"title": "Weather", "rows": [
                {"id": "now", "title": "Now", "meta": "5 °C, Rain", "values": []},
                {"id": "wind", "title": "Wind", "meta": "21 km/h", "values": []},
            ]})
        );
        assert_eq!(
            detail(&WidgetKind::Color, &snap),
            json!({"title": "Colour picker", "rows": [
                {"id": "hex", "title": "Hex", "meta": "#A9B5FF", "values": []},
                {"id": "rgb", "title": "RGB", "meta": "rgb(169, 181, 255)", "values": []},
            ]})
        );
        assert_eq!(detail(&WidgetKind::Ram, &Snapshot::default()), json!({"title": "Memory", "rows": []}));
    }

    #[test]
    fn picker_shape_and_filter() {
        let snap = snapshot();
        assert_eq!(
            picker("", &[WidgetKind::Cpu], &snap),
            json!({"query": "", "items": [
                {"kind": "cpu", "title": "Processor", "sample": "CPU   37%", "added": true, "icon": "cpu"},
                {"kind": "ram", "title": "Memory", "sample": "RAM   9.2 GB", "added": false, "icon": "gauge"},
                {"kind": "temp", "title": "Temperature", "sample": "CPU   48 °C", "added": false, "icon": "activity"},
                {"kind": "gpu", "title": "Graphics", "sample": "GPU   17%", "added": false, "icon": "activity"},
                {"kind": "color", "title": "Colour picker", "sample": "#A9B5FF", "added": false, "icon": "palette"},
                {"kind": "weather", "title": "Weather", "sample": "Vienna   5 °C", "added": false, "icon": "droplet"},
            ]})
        );
        let kinds = |q: &str| -> Vec<String> {
            picker(q, &[], &snap)["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(kinds("MEM"), ["ram"]);
        assert_eq!(kinds(" gr "), ["gpu"]);
        assert_eq!(kinds("ram"), ["ram"]);
        assert_eq!(kinds("col"), ["color"]);
        assert_eq!(kinds("AT"), ["temp", "weather"]);
        assert!(kinds("zzz").is_empty());
        assert_eq!(picker("MEM", &[], &snap)["query"], "MEM");
        let none = picker("", &[], &Snapshot::default());
        assert_eq!(none["items"][0]["sample"], "CPU   –");
        assert_eq!(none["items"][5]["sample"], "–");
    }

    #[test]
    fn layout_round_trip_keeps_unknown_kinds() {
        let file = r##"{"zones":[{"id":"left","widgets":[{"id":"cpu-1","kind":"cpu"},{"id":"clock-1","kind":"clock","settings":{"format":"24h"}}]},{"id":"right","widgets":[{"id":"weather-1","kind":"weather","settings":{"city":"Vienna"}}]}]}"##;
        let layout: WidgetLayout = serde_json::from_str(file).unwrap();
        assert_eq!(layout.get("clock-1").unwrap().kind, WidgetKind::Other("clock".into()));
        assert_eq!(serde_json::to_value(&layout).unwrap(), serde_json::from_str::<Value>(file).unwrap());
        let left = &layout.zone(ZoneId::Left).unwrap().widgets;
        assert_eq!(strip(left, &Snapshot::default()).as_array().unwrap().len(), 1);
    }

    #[test]
    fn layout_edits() {
        let mut l = WidgetLayout::default();
        let cpu = l.add(WidgetKind::Cpu, ZoneId::Right, 0);
        let ram = l.add(WidgetKind::Ram, ZoneId::Right, 99);
        let cpu2 = l.add(WidgetKind::Cpu, ZoneId::Right, 0);
        assert_eq!((cpu.as_str(), ram.as_str(), cpu2.as_str()), ("cpu-1", "ram-1", "cpu-2"));
        let ids = |l: &WidgetLayout, z: ZoneId| -> Vec<String> { l.zone(z).unwrap().widgets.iter().map(|w| w.id.clone()).collect() };
        assert_eq!(ids(&l, ZoneId::Right), ["cpu-2", "cpu-1", "ram-1"]);

        // Remove + undo.
        let removed = l.remove("cpu-1").unwrap();
        assert_eq!((removed.0, removed.1), (ZoneId::Right, 1));
        assert_eq!(l.remove("cpu-1"), None);
        l.restore(removed.0, removed.1, removed.2);
        assert_eq!(ids(&l, ZoneId::Right), ["cpu-2", "cpu-1", "ram-1"]);

        // Move right/left within a zone, then across zone edges.
        assert!(l.move_by("cpu-2", 1));
        assert_eq!(ids(&l, ZoneId::Right), ["cpu-1", "cpu-2", "ram-1"]);
        assert!(!l.move_by("ram-1", 1));
        assert!(l.move_by("cpu-1", -1));
        assert_eq!(ids(&l, ZoneId::Center), ["cpu-1"]);
        assert!(l.move_by("cpu-1", -5));
        assert_eq!(ids(&l, ZoneId::Left), ["cpu-1"]);
        assert!(l.zone(ZoneId::Center).unwrap().widgets.is_empty());
        assert!(!l.move_by("cpu-1", -1));
        assert!(!l.move_by("nope", 1));

        assert!(l.move_to_zone("ram-1", ZoneId::Center));
        assert!(!l.move_to_zone("ram-1", ZoneId::Center));
        assert_eq!(l.find("ram-1"), Some((ZoneId::Center, 0)));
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
