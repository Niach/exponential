//! #AOS-3: the `system` port on this computer (`packages/eengine/fixtures/ports.json`
//! `builtins`): what the shipped widgets show of it. A bound `system:` source
//! gets its value while a surface shows it; nothing of it is stored, and
//! nothing is read that no source asks for.
//!
//! ONE sampler thread ([`sample`]) reads what the bound sources need (none
//! while the screen is locked), at most every two seconds, and blocks on its
//! channel with no timer at all while they need nothing. Each due source is
//! one file (`/proc/stat`, `/proc/meminfo`, hwmon, the DRM cards), NVIDIA's
//! library or `nvidia-smi` only while a graphics reading is asked for.
//!
//! The weather fetches nothing until a widget has a place (a search of the
//! GeoNames list arcOS ships: nothing leaves the machine), then MET Norway's
//! forecast no sooner than its `Expires` allows, with a User-Agent that names
//! arcOS and its site, never a person. A fetch without an answer is tried
//! again soon, and at once when the network is back.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use ede_widgets::{
    cpu, feed, gpu, mem,
    places::{Place, Places},
    temp,
    weather::{self, Cached, ForecastProvider, MetNorway, WeatherError},
    Sampler, Snapshot, Source,
};
use crate::computer::Computer;
use eui_core::host::ParsedSource;
use eui_gpui::runtime::Emit;
use serde_json::{json, Value};

/// Where the place list is installed (packaging/stage.sh).
const PLACES_FILE: &str = "/usr/share/arcos/data/geonames-cities15000.tsv";
/// Results under the city field.
const PLACE_RESULTS: usize = 8;

/// What a source asks for (the port's read ops).
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    Reading { source: Source, chosen: String, rows: bool },
    /// A place's key; "" = none picked yet.
    Weather(String),
    Places(String),
    /// The colour picked in the app's widget of this placement.
    Color(String),
    Agent,
    Devices,
    Arc,
}

impl Ask {
    fn of(source: &ParsedSource) -> Option<Ask> {
        let param = |key: &str| source.params.get(key).cloned().unwrap_or_default();
        let reading = |source, chosen| Some(Ask::Reading { source, chosen: param(chosen), rows: param("rows") == "true" });
        match source.name.as_str() {
            "cpu" => reading(Source::Cpu, ""),
            "memory" => reading(Source::Mem, ""),
            "temperature" => reading(Source::Temp, "sensor"),
            "gpu" => reading(Source::Gpu, "card"),
            "weather" => Some(Ask::Weather(param("place"))),
            "places" => Some(Ask::Places(param("query"))),
            "color" => Some(Ask::Color(param("placement"))),
            "agent" => Some(Ask::Agent),
            "devices" => Some(Ask::Devices),
            "arc" => Some(Ask::Arc),
            _ => None,
        }
    }
}

struct Bound {
    id: u64,
    app: String,
    ask: Ask,
    emit: Emit,
    sent: Value,
}

/// One place's forecast and when it may be asked for again.
#[derive(Default)]
struct Forecast {
    cached: Option<Cached>,
    /// `Expires`, a 429's `Retry-After`, the wait after a failure (ms).
    not_before: u64,
    /// Fetches in a row without an answer, since the network was last back.
    misses: u32,
    /// The last one had none: it waits for the network.
    offline: bool,
    fetching: bool,
}

/// A fetch's answer: the place's key and what came back.
pub type Fetched = (String, Result<Cached, WeatherError>);

/// What the `system` sources of the running apps show.
pub struct System {
    snap: Snapshot,
    bound: Vec<Bound>,
    next: u64,
    forecasts: HashMap<String, Forecast>,
    /// By app and placement: no other app sees one.
    colors: HashMap<(String, String), (u8, u8, u8)>,
    places: Option<Places>,
    computer: Computer,
    sampler: mpsc::Sender<BTreeSet<Source>>,
    asked: BTreeSet<Source>,
}

/// The last forecasts by place, across restarts.
fn forecasts_path() -> PathBuf {
    crate::clipboard::data_dir().join("widgets-weather.json")
}

pub fn provider() -> MetNorway {
    MetNorway::new(env!("CARGO_PKG_VERSION"))
}

impl System {
    pub fn new(sampler: mpsc::Sender<BTreeSet<Source>>) -> System {
        let kept: HashMap<String, Cached> = std::fs::read_to_string(forecasts_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let forecasts = kept.into_iter().map(|(place, cached)| (place, Forecast { not_before: weather::not_before(&cached, 0), cached: Some(cached), ..Default::default() })).collect();
        System { snap: Snapshot::default(), bound: Vec::new(), next: 0, forecasts, colors: HashMap::new(), places: None, computer: Computer::default(), sampler, asked: BTreeSet::new() }
    }

    /// `app` follows `source`: its value now, then whenever it changes, until
    /// [`Self::unbind`].
    pub fn bind(&mut self, app: &str, source: &ParsedSource, emit: Emit) -> Option<u64> {
        let ask = Ask::of(source)?;
        if let Ask::Places(_) = ask {
            self.read_places();
        }
        let sent = self.value(app, &ask);
        emit(sent.clone());
        self.next += 1;
        self.bound.push(Bound { id: self.next, app: app.to_string(), ask, emit, sent });
        Some(self.next)
    }

    pub fn unbind(&mut self, id: u64) {
        self.bound.retain(|b| b.id != id);
    }

    fn value(&self, app: &str, ask: &Ask) -> Value {
        match ask {
            Ask::Reading { source, chosen, rows } => feed::reading(*source, chosen, *rows, &self.snap),
            Ask::Weather(place) => feed::weather(self.forecasts.get(place).and_then(|f| f.cached.as_ref()).map(|c| &c.weather)),
            Ask::Places(query) => self.places.iter().flat_map(|p| p.search(query, PLACE_RESULTS)).map(|p| json!({"id": p.key(), "label": p.label()})).collect(),
            Ask::Color(placement) => feed::color(self.colors.get(&(app.to_string(), placement.clone())).copied()),
            Ask::Agent => self.computer.agent_reading(),
            Ask::Devices => self.computer.devices_reading(),
            Ask::Arc => self.computer.arc_reading(),
        }
    }

    /// Does a widget on screen show the agent, the devices or the ARC?
    pub fn computer_shown(&self) -> bool {
        self.bound.iter().any(|b| matches!(b.ask, Ask::Agent | Ask::Devices | Ask::Arc))
    }

    pub fn computer(&self) -> &Computer {
        &self.computer
    }

    /// The agent and the devices as they are now; true = something moved.
    pub fn computer_is(&mut self, now: Computer) -> bool {
        let moved = self.computer != now;
        self.computer = now;
        self.emit();
        moved
    }

    /// The sources whose value moved get it.
    fn emit(&mut self) {
        for i in 0..self.bound.len() {
            let value = self.value(&self.bound[i].app, &self.bound[i].ask);
            let bound = &mut self.bound[i];
            if value != bound.sent {
                (bound.emit)(value.clone());
                bound.sent = value;
            }
        }
    }

    pub fn sampled(&mut self, snap: Snapshot) {
        self.snap = snap;
        self.snap.keep(&self.shown());
        self.emit();
    }

    /// The sources a widget shows.
    fn shown(&self) -> BTreeSet<Source> {
        self.bound.iter().filter_map(|b| if let Ask::Reading { source, .. } = b.ask { Some(source) } else { None }).collect()
    }

    /// Tells the sampler when what is asked for changed.
    pub fn follow(&mut self, locked: bool) {
        let shown = self.shown();
        self.snap.keep(&shown);
        let asked = if locked { BTreeSet::new() } else { shown };
        if asked != self.asked {
            let _ = self.sampler.send(asked.clone());
            self.asked = asked;
        }
    }

    /// The fetches to start now: each shown place's (its key), with its last forecast.
    pub fn weather_due(&mut self, now: u64) -> Vec<(String, Place, Option<Cached>)> {
        let keys: BTreeSet<String> = self.bound.iter().filter_map(|b| if let Ask::Weather(place) = &b.ask { Some(place.clone()) } else { None }).collect();
        keys.into_iter()
            .filter_map(|key| {
                let place = Place::of_key(&key)?;
                let forecast = self.forecasts.entry(key.clone()).or_default();
                let due = !forecast.fetching && now >= forecast.not_before;
                forecast.fetching |= due;
                due.then(|| (key, place, forecast.cached.clone()))
            })
            .collect()
    }

    /// A fetch came back.
    pub fn weather_done(&mut self, (key, result): Fetched, now: u64) {
        let forecast = self.forecasts.entry(key).or_default();
        forecast.fetching = false;
        forecast.offline = matches!(result, Err(WeatherError::Offline(_)));
        forecast.misses = if forecast.offline { forecast.misses + 1 } else { 0 };
        match result {
            Ok(cached) => {
                if cached.deprecated {
                    tracing::warn!("MET Norway marks this Locationforecast version deprecated (203)");
                }
                // Installs never ask on the same second: up to 10 minutes later.
                let jitter = now.wrapping_mul(2654435761) % 600_000;
                forecast.not_before = weather::not_before(&cached, jitter);
                forecast.cached = Some(cached);
                let kept: HashMap<&String, &Cached> = self.forecasts.iter().filter_map(|(place, f)| Some((place, f.cached.as_ref()?))).collect();
                if let Ok(text) = serde_json::to_string(&kept) {
                    let _ = std::fs::create_dir_all(crate::clipboard::data_dir());
                    let _ = std::fs::write(forecasts_path(), text);
                }
                self.emit();
            }
            Err(e) => {
                tracing::warn!("weather: {e}");
                forecast.not_before = match e {
                    WeatherError::RateLimited { retry_at } => retry_at,
                    WeatherError::Offline(_) => now + weather::retry_ms(forecast.misses),
                    _ => now + weather::MIN_REFETCH_MS,
                };
            }
        }
    }

    /// The network is back: a fetch that got no answer is due.
    pub fn network_back(&mut self) {
        for forecast in self.forecasts.values_mut().filter(|f| f.offline) {
            forecast.not_before = 0;
            forecast.misses = 0;
        }
    }

    pub fn picked(&mut self, app: String, placement: String, color: (u8, u8, u8)) {
        self.colors.insert((app, placement), color);
        self.emit();
    }

    /// The place list, read the first time someone searches it.
    fn read_places(&mut self) {
        if self.places.is_some() {
            return;
        }
        let path = std::env::var_os("EDE_PLACES_FILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(PLACES_FILE));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            tracing::warn!(path = %path.display(), "the place list: {e}");
            String::new()
        });
        self.places = Some(Places::parse(&text));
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
    let answer = call.send().map_err(|e| WeatherError::Offline(e.to_string()))?;
    let status = answer.status().as_u16();
    let headers = answer.headers().iter().map(|(n, v)| (n.as_str().to_string(), v.to_str().unwrap_or_default().to_string())).collect();
    let body = answer.text().map_err(|e| WeatherError::Offline(e.to_string()))?;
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

/// The DRM cards' readings (amdgpu, i915/xe) and NVIDIA's ([`Nvidia`]).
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

/// THE sampler, for the shell's life: `asked` says what to read, each
/// sample's readings go to `tx`. Asked for nothing it waits on the channel
/// alone (no wakeup at all).
pub fn sample(asked: mpsc::Receiver<BTreeSet<Source>>, tx: mpsc::Sender<Snapshot>) {
    if crate::demo_widgets() {
        return demo_sample(asked, tx);
    }
    std::thread::Builder::new()
        .name("ede-shell-widgets".into())
        .spawn(move || {
            let started = Instant::now();
            let now = || started.elapsed().as_millis() as u64;
            let mut nvidia = Nvidia::Unknown;
            let mut sampler = Sampler::default();
            let mut snap = Snapshot::default();
            let mut prev_stat: Option<cpu::CpuStat> = None;
            loop {
                let next = match sampler.next_due(now()) {
                    None => asked.recv().map(Some).map_err(|_| ()),
                    Some(at) => match asked.recv_timeout(Duration::from_millis(at.saturating_sub(now()))) {
                        Ok(needed) => Ok(Some(needed)),
                        Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
                        Err(mpsc::RecvTimeoutError::Disconnected) => Err(()),
                    },
                };
                let Ok(next) = next else { return };
                if let Some(needed) = next {
                    snap.keep(&needed);
                    if !needed.contains(&Source::Cpu) {
                        prev_stat = None;
                    }
                    sampler.needed = needed;
                }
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
                snap.record(&due);
                if tx.send(snap.clone()).is_err() {
                    return;
                }
            }
        })
        .expect("the widgets' sampler");
}

/// The goldens (`EDE_SHELL_DEMO_WIDGETS=1`): the same readings and
/// histories every capture, never the capturing machine's, sent once the
/// widgets show.
fn demo_sample(asked: mpsc::Receiver<BTreeSet<Source>>, tx: mpsc::Sender<Snapshot>) {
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
                snap.record(&Source::ALL);
            }
            // Sent whenever what is asked for changes, as the sampler would.
            while asked.recv().is_ok() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const VIENNA: &str = "Vienna|AT|Vienna|48.2085|16.3721";

    fn system() -> (System, mpsc::Receiver<BTreeSet<Source>>) {
        let (tx, rx) = mpsc::channel();
        let mut s = System::new(tx);
        s.forecasts.clear();
        (s, rx)
    }

    fn bind(s: &mut System, app: &str, source: &str) -> (u64, Arc<Mutex<Vec<Value>>>) {
        let got: Arc<Mutex<Vec<Value>>> = Arc::default();
        let into = got.clone();
        let id = s.bind(app, &eui_core::host::parse_source(source).unwrap(), Arc::new(move |v| into.lock().unwrap().push(v))).unwrap();
        (id, got)
    }

    #[test]
    fn only_what_a_widget_shows_is_read_and_a_steady_value_is_sent_once() {
        let (mut s, rx) = system();
        s.follow(false);
        assert!(rx.try_recv().is_err(), "nothing asked: nothing read");
        let (chip, got) = bind(&mut s, "sys", "system:memory");
        let (rows, _) = bind(&mut s, "sys", "system:cpu?rows=true");
        s.follow(false);
        assert_eq!(rx.try_recv().unwrap(), BTreeSet::from([Source::Cpu, Source::Mem]));
        let gib = 1u64 << 30;
        let mut snap = Snapshot { mem: Some(mem::MemInfo { total: 8 * gib, available: 4 * gib, used: 4 * gib, swap_total: 0, swap_free: 0 }), ..Default::default() };
        s.sampled(snap.clone());
        s.sampled(snap.clone());
        snap.mem.as_mut().unwrap().used += 1;
        s.sampled(snap);
        assert_eq!(got.lock().unwrap().iter().map(|v| v["value"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["–", "4.0 GB"]);
        // Shown again later, it starts without the old reading.
        let (again, _) = bind(&mut s, "sys", "system:memory");
        s.unbind(chip);
        s.unbind(again);
        s.follow(false);
        assert_eq!(rx.try_recv().unwrap(), BTreeSet::from([Source::Cpu]));
        let (chip, got) = bind(&mut s, "sys", "system:memory");
        assert_eq!(got.lock().unwrap()[0]["value"], "–");
        s.follow(false);
        assert_eq!(rx.try_recv().unwrap(), BTreeSet::from([Source::Cpu, Source::Mem]));
        s.unbind(rows);
        s.follow(false);
        assert_eq!(rx.try_recv().unwrap(), BTreeSet::from([Source::Mem]));
        s.follow(true);
        assert!(rx.try_recv().unwrap().is_empty(), "locked: nothing read");
        s.follow(false);
        s.unbind(chip);
        s.follow(false);
        assert!(rx.try_iter().last().unwrap().is_empty());
        assert!(s.bind("sys", &eui_core::host::parse_source("system:files").unwrap(), Arc::new(|_| ())).is_none());
    }

    #[test]
    fn the_weather_is_fetched_when_shown_and_soon_after_the_network_is_back() {
        let (mut s, _rx) = system();
        bind(&mut s, "w", "system:weather?place=");
        assert!(s.weather_due(0).is_empty(), "no place: nothing leaves the machine");
        let (id, _) = bind(&mut s, "w", &format!("system:weather?place={}", VIENNA.replace('|', "%7C")));
        assert_eq!(s.weather_due(1_000).len(), 1);
        assert!(s.weather_due(1_000).is_empty(), "one fetch at a time");
        s.weather_done((VIENNA.into(), Err(WeatherError::Offline("no route".into()))), 1_000);
        assert!(s.weather_due(1_000 + weather::retry_ms(1) - 1).is_empty());
        s.network_back();
        assert_eq!(s.weather_due(2_000).len(), 1, "the network is back");
        // Long offline, then back: a first fetch that fails waits 15 s, not
        // ten minutes, and the network may come back once more.
        for _ in 0..9 {
            s.weather_done((VIENNA.into(), Err(WeatherError::Offline("no route".into()))), 1_000);
        }
        s.network_back();
        s.network_back();
        assert_eq!(s.weather_due(1_000).len(), 1);
        s.weather_done((VIENNA.into(), Err(WeatherError::Offline("no name".into()))), 1_000);
        assert_eq!(s.weather_due(1_000 + weather::retry_ms(1)).len(), 1);
        s.weather_done((VIENNA.into(), Err(WeatherError::Offline("no name".into()))), 1_000);
        s.network_back();
        assert_eq!(s.weather_due(1_000).len(), 1, "back a second time");
        s.weather_done((VIENNA.into(), Err(WeatherError::RateLimited { retry_at: 9_000 })), 2_000);
        s.network_back();
        assert!(s.weather_due(8_999).is_empty(), "the service's word holds");
        s.unbind(id);
        assert!(s.weather_due(9_000).is_empty(), "no widget shows it");
    }

    #[test]
    fn a_colour_is_only_the_widgets_that_asked() {
        let (mut s, _rx) = system();
        let (_, own) = bind(&mut s, "colour", "system:color?placement=colour-1");
        let (_, second) = bind(&mut s, "colour", "system:color?placement=colour-2");
        let (_, other) = bind(&mut s, "spy", "system:color?placement=colour-1");
        s.picked("colour".into(), "colour-1".into(), (169, 181, 255));
        assert_eq!(own.lock().unwrap().last().unwrap()["value"], "#A9B5FF");
        assert_eq!((second.lock().unwrap().len(), other.lock().unwrap().len()), (1, 1));
    }

    #[test]
    fn the_machine_reads_without_panicking() {
        let _ = hwmon();
        let _ = gpus(&mut Nvidia::None);
        assert!(read("/proc/meminfo").and_then(|t| mem::parse_meminfo(&t)).is_some());
    }
}
