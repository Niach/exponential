//! #EDE-314: the taskbar widgets, the shell's half. ede-widgets parses,
//! paces and builds the feeds; this module reads the machine and the
//! weather service and keeps the layout in shell.json (`widgets`).
//!
//! ONE sampler thread for every widget ([`sample`]): it reads only what a
//! visible widget needs (the strip while the taskbar is shown and the
//! screen unlocked, the open details, the Add widget picker's samples), at
//! most once a second, and blocks on its channel with no timer at all while
//! nothing is visible. Each due source is one file (`/proc/stat`,
//! `/proc/meminfo`, hwmon, the DRM cards), `nvidia-smi` only while a GPU
//! reading is visible and only when installed.
//!
//! The weather fetches nothing until a person adds it AND picks a place (a
//! search of the GeoNames list eDE ships: nothing leaves the machine), then
//! MET Norway's forecast no sooner than its `Expires` allows, with a
//! User-Agent that names eDE and its site, never a person.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use ede_widgets::{
    cpu, feed, gpu, mem,
    places::{Place, Places},
    sampler::{Sampler, Source},
    temp,
    weather::{self, Cached, ForecastProvider, MetNorway, WeatherError},
    Snapshot, WidgetInstance, WidgetKind, WidgetLayout, ZoneId,
};
use serde_json::{json, Value};

/// The details popup (anchored at the pressed widget) and the picker.
pub const DETAIL: &str = "applet-widget";
pub const PICKER: &str = "widget-picker";
/// The strip's widget buttons: `widget_button.<id>` in the taskbar.
pub const BUTTON: &str = "widget_button";
/// Where the place list is installed (packaging/stage.sh).
const PLACES_FILE: &str = "/usr/share/exponential-desktop/data/geonames-cities15000.tsv";
/// Results under the city field.
const PLACE_RESULTS: usize = 8;

/// What a visible widget is: its id and kind.
pub type Visible = Vec<(String, WidgetKind)>;

/// The widgets' state on the main thread.
pub struct Widgets {
    pub layout: WidgetLayout,
    /// The sampler's last readings (the colour and the weather are the main thread's).
    pub snap: Snapshot,
    pub cached: Option<Cached>,
    /// Not before this (ms): `Expires`, a 429's `Retry-After`, a failure's back-off.
    pub weather_not_before: Option<u64>,
    pub weather_fetching: bool,
    pub color: Option<(u8, u8, u8)>,
    /// The widget whose details are open.
    pub detail: Option<String>,
    pub picker_open: bool,
    pub picker_query: String,
    pub picker_zone: ZoneId,
    pub added_now: usize,
    /// The last Remove, for Undo.
    pub undo: Option<(ZoneId, usize, WidgetInstance)>,
    pub city_query: String,
    places: Option<Places>,
    place_results: Vec<Place>,
    sampler_tx: Option<mpsc::Sender<Visible>>,
    sent: Visible,
}

/// The weather's state file: the last forecast, across restarts.
fn cached_path() -> Option<PathBuf> {
    crate::clipboard::data_dir().map(|d| d.join("widgets-weather.json"))
}

pub fn provider() -> MetNorway {
    MetNorway::new(env!("CARGO_PKG_VERSION"))
}

impl Widgets {
    /// The layout shell.json keeps (`widgets`), the last forecast.
    pub fn open(saved: &Value, sampler_tx: Option<mpsc::Sender<Visible>>) -> Widgets {
        let layout = saved.get("widgets").cloned().and_then(|v| serde_json::from_value::<WidgetLayout>(v).ok()).unwrap_or_default();
        let cached = cached_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Cached>(&t).ok());
        let weather_not_before = cached.as_ref().map(|c| weather::not_before(c, 0));
        Widgets {
            layout,
            snap: Snapshot::default(),
            cached,
            weather_not_before,
            weather_fetching: false,
            color: None,
            detail: None,
            picker_open: false,
            picker_query: String::new(),
            picker_zone: ZoneId::Right,
            added_now: 0,
            undo: None,
            city_query: String::new(),
            places: None,
            place_results: Vec::new(),
            sampler_tx,
            sent: Vec::new(),
        }
    }

    pub fn persist(&self) {
        if crate::clipboard::demo() {
            return;
        }
        crate::settings::persist_shell(json!({"widgets": self.layout}));
    }

    /// The panel's widgets in order (left, centre, right).
    pub fn ordered(&self) -> Vec<WidgetInstance> {
        ZoneId::ALL.iter().filter_map(|z| self.layout.zone(*z)).flat_map(|z| z.widgets.iter().cloned()).collect()
    }

    /// The readings the feeds draw: the sampler's, the colour, the weather.
    fn readings(&self) -> Snapshot {
        let mut snap = self.snap.clone();
        snap.color = self.color;
        snap.weather = self.cached.as_ref().map(|c| c.weather.clone());
        snap
    }

    /// `/widgets`: the strip, the open details and the picker.
    pub fn feed(&self) -> Value {
        let snap = self.readings();
        let detail = self.detail.as_deref().and_then(|id| self.layout.get(id)).map(|w| {
            let mut detail = feed::popup(w, &snap, &provider());
            detail["places"] = feed::place_results(&self.place_results.iter().collect::<Vec<_>>());
            if !self.city_query.is_empty() && self.place_results.is_empty() && feed::weather_place(w).is_none() {
                detail["emptyText"] = json!("No place found");
            }
            if !self.city_query.is_empty() {
                detail["city"] = json!(self.city_query);
            }
            detail
        });
        let added: Vec<WidgetKind> = self.ordered().into_iter().map(|w| w.kind).collect();
        let idle = Snapshot::default();
        json!({
            "strip": feed::strip(&self.ordered(), &snap),
            "detail": detail.unwrap_or_else(|| json!({"id": "", "kind": "", "title": "", "rows": [], "actions": [], "city": "", "places": [], "showCity": false, "privacy": "", "attribution": false, "empty": true, "emptyText": ""})),
            // Closed, the picker's samples stand still (no redraw a tick).
            "picker": feed::picker_page(&self.picker_query, self.picker_zone, &added, self.added_now, if self.picker_open { &snap } else { &idle }),
        })
    }

    /// What is on screen now: the strip (the taskbar shown, the screen
    /// unlocked), the open details, the picker's samples.
    pub fn visible(&self, strip_shown: bool) -> Visible {
        let mut out: Visible = Vec::new();
        if strip_shown {
            for w in self.ordered() {
                // The weather counts only once its place is picked.
                if w.kind != WidgetKind::Weather || feed::weather_place(&w).is_some() {
                    out.push((w.id.clone(), w.kind.clone()));
                }
            }
        }
        if let Some(w) = self.detail.as_deref().and_then(|id| self.layout.get(id)) {
            if !out.iter().any(|(id, _)| id == &w.id) && (w.kind != WidgetKind::Weather || feed::weather_place(w).is_some()) {
                out.push((w.id.clone(), w.kind.clone()));
            }
        }
        if self.picker_open {
            for kind in [WidgetKind::Cpu, WidgetKind::Ram, WidgetKind::Temp, WidgetKind::Gpu] {
                out.push((format!("picker-{}", kind.as_str()), kind));
            }
        }
        out
    }

    /// Tells the sampler when what is visible changed.
    pub fn follow_visible(&mut self, strip_shown: bool) {
        let visible = self.visible(strip_shown);
        if visible != self.sent {
            if let Some(tx) = &self.sampler_tx {
                let _ = tx.send(visible.clone());
            }
            self.sent = visible;
        }
    }

    /// The weather widget's place, when one is visible and has a place.
    pub fn weather_place(&self) -> Option<Place> {
        self.sent.iter().find(|(_, k)| *k == WidgetKind::Weather).and_then(|(id, _)| self.layout.get(id)).and_then(feed::weather_place)
    }

    /// A fetch to start now: the place, the last forecast.
    pub fn weather_due(&self, now: u64) -> Option<(Place, Option<Cached>)> {
        if self.weather_fetching {
            return None;
        }
        let place = self.weather_place()?;
        // A forecast for another place is no cache for this one.
        let cached = self.cached.clone().filter(|c| c.weather.city == place.name);
        let not_before = if cached.is_some() { self.weather_not_before } else { None };
        (not_before.is_none_or(|t| now >= t)).then_some((place, cached))
    }

    /// A fetch came back.
    pub fn weather_done(&mut self, result: Result<Cached, WeatherError>, now: u64) {
        self.weather_fetching = false;
        match result {
            Ok(cached) => {
                if cached.deprecated {
                    tracing::warn!("MET Norway marks this Locationforecast version deprecated (203)");
                }
                // Installs never ask on the same second: up to 10 minutes later.
                let jitter = (now.wrapping_mul(2654435761) % 600_000) as u64;
                self.weather_not_before = Some(weather::not_before(&cached, jitter));
                if let Ok(text) = serde_json::to_string(&cached) {
                    if let (Some(dir), Some(path)) = (crate::clipboard::data_dir(), cached_path()) {
                        let _ = std::fs::create_dir_all(dir);
                        let _ = std::fs::write(path, text);
                    }
                }
                self.cached = Some(cached);
            }
            Err(WeatherError::RateLimited { retry_at }) => {
                tracing::warn!("the weather service asks to slow down until {retry_at}");
                self.weather_not_before = Some(retry_at);
            }
            Err(e) => {
                tracing::warn!("weather: {e}");
                self.weather_not_before = Some(now + weather::MIN_REFETCH_MS);
            }
        }
    }

    /// The city field's search (the list is read the first time).
    pub fn search_places(&mut self, query: &str) {
        self.city_query = query.to_string();
        if query.trim().is_empty() {
            self.place_results.clear();
            return;
        }
        if self.places.is_none() {
            let path = std::env::var_os("EDE_PLACES_FILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(PLACES_FILE));
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                tracing::warn!(path = %path.display(), "the place list: {e}");
                String::new()
            });
            self.places = Some(Places::parse(&text));
        }
        self.place_results = self.places.as_ref().map(|p| p.search(query, PLACE_RESULTS).into_iter().cloned().collect()).unwrap_or_default();
    }

    /// Picks result `index` for widget `id`; `true` when it changed.
    pub fn pick_place(&mut self, id: &str, index: usize) -> bool {
        let Some(place) = self.place_results.get(index).cloned() else { return false };
        let Some((zone, at)) = self.layout.find(id) else { return false };
        let Some(widget) = self.layout.zones.iter_mut().find(|z| z.id == zone).and_then(|z| z.widgets.get_mut(at)) else { return false };
        feed::set_weather_place(widget, &place);
        self.place_results.clear();
        self.city_query.clear();
        self.weather_not_before = None;
        true
    }

    pub fn add(&mut self, kind: WidgetKind, zone: ZoneId) -> String {
        let at = self.layout.zone(zone).map_or(0, |z| z.widgets.len());
        self.added_now += 1;
        self.layout.add(kind, zone, at)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let removed = self.layout.remove(id);
        let done = removed.is_some();
        if removed.is_some() {
            self.undo = removed;
        }
        if self.detail.as_deref() == Some(id) {
            self.detail = None;
        }
        done
    }

    pub fn undo_remove(&mut self) -> bool {
        let Some((zone, index, widget)) = self.undo.take() else { return false };
        self.layout.restore(zone, index, widget);
        true
    }
}

/// One fetch, off the main thread.
pub fn fetch(place: &Place, cached: Option<&Cached>, now: u64) -> Result<Cached, WeatherError> {
    let met = provider();
    let request = met.request(place, cached);
    let client = exp_http::blocking().timeout(Duration::from_secs(20)).build().map_err(|e| WeatherError::Json(e.to_string()))?;
    let mut call = client.get(&request.url);
    for (name, value) in &request.headers {
        // reqwest asks for gzip itself and undoes it.
        if !name.eq_ignore_ascii_case("Accept-Encoding") {
            call = call.header(name, value);
        }
    }
    let answer = call.send().map_err(|e| WeatherError::Json(e.to_string()))?;
    let status = answer.status().as_u16();
    let headers = answer.headers().iter().map(|(n, v)| (n.as_str().to_string(), v.to_str().unwrap_or_default().to_string())).collect();
    let body = answer.text().unwrap_or_default();
    met.read(place, &weather::Response { status, headers, body }, cached, now)
}

fn read(path: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Every `tempN_input` of `/sys/class/hwmon`.
fn hwmon() -> Vec<temp::HwmonInput> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir("/sys/class/hwmon") else { return out };
    let mut dirs: Vec<PathBuf> = dirs.flatten().map(|d| d.path()).collect();
    dirs.sort();
    for dir in dirs {
        let Some(chip) = read(dir.join("name")).map(|n| n.trim().to_string()) else { continue };
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        let mut indices: Vec<u32> = files.flatten().filter_map(|f| f.file_name().to_str().and_then(|n| n.strip_prefix("temp")).and_then(|n| n.strip_suffix("_input")).and_then(|n| n.parse().ok())).collect();
        indices.sort();
        for index in indices {
            let Some(input) = read(dir.join(format!("temp{index}_input"))) else { continue };
            out.push(temp::HwmonInput { chip_name: chip.clone(), label: read(dir.join(format!("temp{index}_label"))).map(|l| l.trim().to_string()), input, index });
        }
    }
    out
}

/// The DRM cards' readings (amdgpu, i915/xe) and NVIDIA's through
/// `nvidia-smi` when it is installed.
/// How NVIDIA cards are read: the driver's library, else `nvidia-smi`.
enum Nvidia {
    /// Not looked for yet (no NVIDIA card seen, or nothing asked for a GPU).
    Unknown,
    Nvml(crate::nvml::Nvml),
    Smi,
    None,
}

/// The fallback's one binary, by absolute path: a bare name would let
/// anything on the person's PATH (`~/.local/bin`) run inside the shell's
/// process tree on every GPU tick. Where distributions install it; anywhere
/// else the widget shows no NVIDIA readings.
const NVIDIA_SMI: &str = "/usr/bin/nvidia-smi";

impl Nvidia {
    fn read(&mut self) -> Vec<gpu::GpuReading> {
        if matches!(self, Nvidia::Unknown) {
            *self = match crate::nvml::Nvml::load() {
                Some(nvml) => Nvidia::Nvml(nvml),
                None if std::path::Path::new(NVIDIA_SMI).is_file() => Nvidia::Smi,
                None => Nvidia::None,
            };
        }
        match self {
            Nvidia::Nvml(nvml) => nvml.read(),
            Nvidia::Smi => std::process::Command::new(NVIDIA_SMI).args(gpu::NVIDIA_SMI_ARGS).stderr(std::process::Stdio::null()).output().map(|o| gpu::parse_nvidia_smi(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default(),
            Nvidia::Unknown | Nvidia::None => Vec::new(),
        }
    }
}

fn gpus(nvidia_reader: &mut Nvidia) -> Vec<gpu::GpuReading> {
    let mut out = Vec::new();
    let mut nvidia = false;
    if let Ok(cards) = std::fs::read_dir("/sys/class/drm") {
        let mut cards: Vec<(String, PathBuf)> = cards.flatten().filter_map(|c| c.file_name().to_str().filter(|n| n.starts_with("card") && !n.contains('-')).map(|n| (n.to_string(), c.path()))).collect();
        cards.sort();
        for (id, card) in cards {
            let device = card.join("device");
            let vendor = read(device.join("vendor")).map(|v| v.trim().to_lowercase()).unwrap_or_default();
            let temp = || std::fs::read_dir(device.join("hwmon")).ok().and_then(|mut d| d.next()).and_then(|d| d.ok()).and_then(|d| read(d.path().join("temp1_input")));
            match vendor.as_str() {
                "0x1002" => out.push(gpu::amdgpu(&gpu::AmdGpuInput {
                    id: id.clone(),
                    name: read(device.join("product_name")).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "AMD Radeon".into()),
                    busy_percent: read(device.join("gpu_busy_percent")),
                    vram_used: read(device.join("mem_info_vram_used")),
                    vram_total: read(device.join("mem_info_vram_total")),
                    temp_input: temp(),
                })),
                "0x8086" => out.push(gpu::intel(&gpu::IntelGpuInput {
                    id: id.clone(),
                    name: "Intel Graphics".into(),
                    cur_freq_mhz: read(card.join("gt_cur_freq_mhz")).or_else(|| read(device.join("tile0/gt0/freq0/cur_freq"))),
                    temp_input: temp(),
                })),
                "0x10de" => nvidia = true,
                _ => {}
            }
        }
    }
    if nvidia {
        out.extend(nvidia_reader.read());
    }
    out
}

/// How early a source due soon is read along with one due now.
const SAMPLE_SLACK_MS: u64 = 250;

/// THE sampler, for the shell's life: `visible` says what is on screen,
/// each sample's readings go to `tx`. With nothing visible it waits on the
/// channel alone (no wakeup at all).
pub fn sample(visible: mpsc::Receiver<Visible>, tx: mpsc::Sender<Snapshot>) {
    if crate::clipboard::demo() && std::env::var("EDE_SHELL_DEMO_WIDGETS").is_ok_and(|v| v == "1") {
        return demo_sample(visible, tx);
    }
    std::thread::Builder::new()
        .name("ede-shell-widgets".into())
        .spawn(move || {
            let started = Instant::now();
            let now = || started.elapsed().as_millis() as u64;
            let mut nvidia = Nvidia::Unknown;
            let mut sampler = Sampler::default();
            let mut shown: Visible = Vec::new();
            let mut snap = Snapshot::default();
            let mut prev_stat: Option<cpu::CpuStat> = None;
            loop {
                let next = match sampler.next_due(now()) {
                    None => visible.recv().map_err(|_| ()),
                    Some(at) => match visible.recv_timeout(Duration::from_millis(at.saturating_sub(now()))) {
                        Ok(v) => Ok(v),
                        Err(mpsc::RecvTimeoutError::Timeout) => Ok(shown.clone()),
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    },
                };
                let Ok(now_visible) = next else { return };
                if now_visible != shown {
                    for (id, kind) in &shown {
                        sampler.set_visible(id, kind.clone(), false);
                    }
                    for (id, kind) in &now_visible {
                        sampler.set_visible(id, kind.clone(), true);
                    }
                    shown = now_visible;
                }
                let needed: BTreeSet<Source> = sampler.needed();
                // One read of every source due within the slack, stamped
                // alike, so the sources stay in step: one wakeup an interval
                // (nvidia-smi alone takes tens of ms).
                let tick = now();
                let due = sampler.due_sources(tick + SAMPLE_SLACK_MS);
                if due.is_empty() {
                    continue;
                }
                for source in &due {
                    match source {
                        Source::Cpu => {
                            let stat = read("/proc/stat").and_then(|t| cpu::parse_stat(&t));
                            snap.cpu = match (&prev_stat, &stat) {
                                (Some(prev), Some(next)) => Some(cpu::usage(prev, next)),
                                _ => snap.cpu.take(),
                            };
                            prev_stat = stat;
                        }
                        Source::Mem => snap.mem = read("/proc/meminfo").and_then(|t| mem::parse_meminfo(&t)),
                        Source::Temp => snap.temps = temp::temperatures(&hwmon()),
                        Source::Gpu => snap.gpus = gpus(&mut nvidia),
                    }
                    sampler.mark_sampled(*source, tick);
                }
                // What nobody shows any more is not drawn from stale readings.
                if !needed.contains(&Source::Cpu) {
                    snap.cpu = None;
                    prev_stat = None;
                }
                if !needed.contains(&Source::Mem) {
                    snap.mem = None;
                }
                if !needed.contains(&Source::Temp) {
                    snap.temps.clear();
                }
                if !needed.contains(&Source::Gpu) {
                    snap.gpus.clear();
                }
                snap.record_sampled(&due);
                if tx.send(snap.clone()).is_err() {
                    return;
                }
            }
        })
        .expect("the widgets' sampler");
}

/// The goldens (`EDE_SHELL_DEMO_WIDGETS=1`): the same readings and
/// histories every capture, never the capturing machine's, sent once the
/// strip shows.
fn demo_sample(visible: mpsc::Receiver<Visible>, tx: mpsc::Sender<Snapshot>) {
    std::thread::Builder::new()
        .name("ede-shell-widgets".into())
        .spawn(move || {
            let gib = 1u64 << 30;
            let mut snap = Snapshot::default();
            for (i, load) in [12.0f32, 18.0, 15.0, 24.0, 31.0, 22.0, 17.0, 14.0].into_iter().enumerate() {
                let step = i as f32;
                snap.cpu = Some(cpu::CpuUsage { total: load, cores: (1..=6).map(|c| (format!("cpu{}", c - 1), (load + c as f32 * 3.0 + step * 2.0) % 60.0)).collect() });
                let used = (9 * gib) + (i as u64) * gib / 4;
                snap.mem = Some(mem::MemInfo { total: 32 * gib, available: 32 * gib - used, used, swap_total: 8 * gib, swap_free: 8 * gib });
                snap.temps = vec![temp::Temperature { id: "coretemp.temp1".into(), chip: "coretemp".into(), label: "CPU".into(), celsius: 48.0 + step }];
                snap.gpus = vec![gpu::GpuReading { id: "card1".into(), name: "Demo GPU".into(), vendor: gpu::GpuVendor::Amd, load: Some(5.0 + step * 3.0), vram_used: Some(2 * gib), vram_total: Some(8 * gib), celsius: Some(41.0 + step), freq_mhz: Some(1200) }];
                snap.record();
            }
            // Sent whenever what is shown changes, as the sampler would.
            while visible.recv().is_ok() {
                if tx.send(snap.clone()).is_err() {
                    return;
                }
            }
        })
        .expect("the widgets' demo sampler");
}

/// The pixel the person clicks, through the compositor: its point pick,
/// then that output's capture (as the Screenshot portal's PickColor).
pub fn pick_color(ede: &mut ede_protocol::Client) -> Result<Option<(u8, u8, u8)>, ede_protocol::Error> {
    let Some(at) = ede.pick_region(ede_protocol::PickMode::Point)? else { return Ok(None) };
    let outputs = ede.outputs()?;
    let Some(o) = outputs.iter().find(|o| o.is_persons() && at.x >= o.x && at.x < o.x + o.width && at.y >= o.y && at.y < o.y + o.height) else { return Ok(None) };
    let capture = ede.capture(ede_protocol::CaptureTarget::Output { name: o.name.clone() })?;
    let ratio = capture.info.width as f64 / o.width.max(1) as f64;
    let px = ((((at.x - o.x) as f64) + 0.5) * ratio) as i32;
    let py = ((((at.y - o.y) as f64) + 0.5) * ratio) as i32;
    let p = capture.at(px.clamp(0, capture.info.width - 1), py.clamp(0, capture.info.height - 1));
    Ok(Some((((p >> 16) & 0xff) as u8, ((p >> 8) & 0xff) as u8, (p & 0xff) as u8)))
}

/// `remove {id}` and friends: the args' action (a Menu's pick names it in `value`).
pub fn action_of(args: &Value) -> Option<String> {
    let value = args.get("value").and_then(Value::as_str);
    match args.get("action").and_then(Value::as_str) {
        Some(action) => Some(action.to_string()),
        None => value.map(String::from),
    }
}

/// The widget a strip button's component id names (`widget_button.<id>`).
pub fn button_widget(component: &str) -> Option<String> {
    component.strip_prefix(BUTTON).and_then(|rest| rest.strip_prefix('.')).map(|seg| crate::instance_key(seg.rsplit('.').next().unwrap_or(seg)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_round_trips_through_shell_json_and_the_weather_waits_for_a_place() {
        let (tx, rx) = mpsc::channel();
        let mut w = Widgets::open(&json!({}), Some(tx));
        let cpu = w.add(WidgetKind::Cpu, ZoneId::Right);
        let weather = w.add(WidgetKind::Weather, ZoneId::Right);
        w.follow_visible(true);
        let sent = rx.try_recv().unwrap();
        assert_eq!(sent, vec![(cpu.clone(), WidgetKind::Cpu)], "the weather without a place is never sampled");
        assert!(w.weather_due(0).is_none(), "and never fetched");
        w.follow_visible(true);
        assert!(rx.try_recv().is_err(), "nothing new: nothing sent");
        w.follow_visible(false);
        assert_eq!(rx.try_recv().unwrap(), Vec::<(String, WidgetKind)>::new(), "a hidden strip samples nothing");
        // A place picked: due now, then not before Expires.
        w.place_results = vec![Place { name: "Vienna".into(), country: "AT".into(), admin1: "Vienna".into(), latitude: 48.2085, longitude: 16.3721, population: 1 }];
        assert!(w.pick_place(&weather, 0));
        w.follow_visible(true);
        let (place, cached) = w.weather_due(1000).expect("due");
        assert_eq!((place.name.as_str(), cached), ("Vienna", None));
        let saved: Value = json!({"widgets": w.layout});
        let back = Widgets::open(&saved, None);
        assert_eq!(back.ordered().iter().map(|w| w.id.clone()).collect::<Vec<_>>(), vec![cpu.clone(), weather.clone()]);
        assert!(feed::weather_place(back.layout.get(&weather).unwrap()).is_some());
        // Remove, undo.
        assert!(w.remove(&cpu));
        assert_eq!(w.ordered().len(), 1);
        assert!(w.undo_remove());
        assert_eq!(w.ordered()[0].id, cpu);
    }

    #[test]
    fn a_menu_pick_names_its_action_and_a_button_its_widget() {
        assert_eq!(action_of(&json!({"id": "cpu-1", "value": "move_left"})).as_deref(), Some("move_left"));
        assert_eq!(action_of(&json!({"action": "zone", "value": "left"})).as_deref(), Some("zone"));
        assert_eq!(button_widget("widget_button.cpu-1").as_deref(), Some("cpu-1"));
        assert_eq!(button_widget("widget_button"), None);
        assert_eq!(button_widget("applet_sound"), None);
    }

    #[test]
    fn the_machine_reads_without_panicking() {
        let _ = hwmon();
        let _ = gpus(&mut Nvidia::None);
        assert!(read("/proc/meminfo").and_then(|t| mem::parse_meminfo(&t)).is_some());
    }
}
