//! NEW-58: the Linux capturer (screen-memory.json CAPTURE).
//!
//! - The xdg ScreenCast portal + PipeWire (`portal`): ONE portal session for
//!   every monitor, `persist_mode` 2, the restore token in a file under
//!   `state_dir` so the portal asks once.
//! - X11 without a portal (missing or declined): the root window read per
//!   RandR monitor, like the epilot crate's screenshots: only the asked
//!   (work) displays, each at most once per `capture.intervalMs` (a focus
//!   change within it waits for the tick), the common 32-bit BGRX image lent
//!   as BGRA without a conversion.
//! - Wayland without a portal: `Err`, nothing else can read the screen.
//!   eDE is the one Wayland session screen memory captures on: its control
//!   socket has the window list PAUSE and MASK need, its portal the streams.
//!
//! Display numbers are the epilot crate's (`epilot::displays`, the RandR
//! monitors' order; eDE's control socket). On any other Wayland the epilot crate has no displays, so
//! the portal's streams are numbered by position (left to right).
//!
//! #EXP-2064: a portal stream that names its output (eDE's stream `id`,
//! `output:NAME`, the display's id) is that display's whatever the rects
//! say; the others go by the portal's position and size. When the display
//! set changes (a monitor plugged or unplugged, a new mode) the session's
//! rects are stale: [`Shared`] closes it and opens a new one with the
//! saved restore token, off the capture thread (on eDE that is the chooser
//! with the last pick; GNOME and KDE restore their own way).

#[cfg(feature = "portal")]
mod portal;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use super::{Capturer, Frame, Want};

/// How long a read of the display set is reused (it opens an X connection).
const DISPLAYS_TTL: Duration = Duration::from_secs(5);
/// The least time between two root reads of one display: the fixture's
/// `capture.intervalMs` less a tick's jitter.
const READ_GAP: Duration = Duration::from_millis(900);

pub(super) fn open(state_dir: &Path) -> Result<Box<dyn Capturer>, String> {
    #[cfg(feature = "portal")]
    let portal_reason = match portal::Portal::open(state_dir) {
        Ok(portal) => return Ok(Box::new(portal)),
        // The person said no: that is an answer, never a reason to read the
        // X root behind their back.
        Err(reason) if reason == portal::DECLINED => return Err("Screen sharing was declined.".to_string()),
        Err(reason) => reason,
    };
    #[cfg(not(feature = "portal"))]
    let portal_reason = {
        let _ = state_dir;
        "this build has no ScreenCast portal".to_string()
    };
    if wayland() {
        return Err(format!("Screen memory needs the ScreenCast portal on Wayland: {portal_reason}"));
    }
    if std::env::var_os("DISPLAY").is_none() {
        return Err(format!("No screen to capture: {portal_reason}, and DISPLAY is not set."));
    }
    log::info!("[screen] no ScreenCast portal ({portal_reason}); reading the X root window");
    Ok(Box::new(RootReader::connect()?))
}

fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland")
}

/// `epilot::displays()`, re-read at most every [`DISPLAYS_TTL`] and
/// whenever the display epoch moved (#FEED-164: the window list saw a
/// hot-plug first); a re-read that finds another set bumps the epoch.
#[derive(Default)]
struct DisplayCache {
    read_at: Option<Instant>,
    epoch: u64,
    displays: Vec<epilot::Display>,
}

impl DisplayCache {
    fn get(&mut self) -> &[epilot::Display] {
        let epoch = epilot::visible::display_epoch();
        if self.read_at.is_none_or(|at| at.elapsed() >= DISPLAYS_TTL) || epoch != self.epoch {
            let displays = epilot::displays();
            if self.read_at.is_some() && epoch == self.epoch && displays != self.displays {
                epilot::visible::displays_changed();
            }
            self.displays = displays;
            self.read_at = Some(Instant::now());
            self.epoch = epilot::visible::display_epoch();
        }
        &self.displays
    }
}

/// A display's number and rect: (number, x, y, width, height).
type Rect = (u32, i32, i32, u32, u32);

/// X11 without a portal: `GetImage` on the root, one rect per display.
struct RootReader {
    conn: RustConnection,
    screen: usize,
    root: xproto::Window,
    displays: DisplayCache,
    /// When each display was last read (the [`READ_GAP`] throttle).
    read_at: HashMap<u32, Instant>,
}

impl RootReader {
    fn connect() -> Result<RootReader, String> {
        let (conn, screen) = x11rb::connect(None).map_err(|error| format!("X connection: {error}"))?;
        let root = conn.setup().roots[screen].root;
        Ok(RootReader { conn, screen, root, displays: DisplayCache::default(), read_at: HashMap::new() })
    }

    /// The display rects (number, x, y, width, height); the whole root as
    /// display 1 when the epilot crate reports none.
    fn rects(&mut self) -> Result<Vec<Rect>, String> {
        let rects: Vec<_> = self
            .displays
            .get()
            .iter()
            .map(|display| (display.number, display.x, display.y, display.width, display.height))
            .collect();
        if !rects.is_empty() {
            return Ok(rects);
        }
        let geometry = self
            .conn
            .get_geometry(self.root)
            .map_err(|error| format!("root geometry: {error}"))?
            .reply()
            .map_err(|error| format!("root geometry: {error}"))?;
        Ok(vec![(1, 0, 0, u32::from(geometry.width), u32::from(geometry.height))])
    }

    fn read(&self, (number, x, y, width, height): Rect) -> Result<Frame, String> {
        let shot = self
            .conn
            .get_image(xproto::ImageFormat::Z_PIXMAP, self.root, x as i16, y as i16, width as u16, height as u16, !0)
            .map_err(|error| format!("screen capture: {error}"))?
            .reply()
            .map_err(|error| format!("screen capture: {error}"))?;
        let setup = self.conn.setup();
        let bits = setup
            .pixmap_formats
            .iter()
            .find(|format| format.depth == shot.depth)
            .map(|format| format.bits_per_pixel)
            .ok_or_else(|| format!("No pixmap format for depth {}.", shot.depth))?;
        let visual = setup.roots[self.screen]
            .allowed_depths
            .iter()
            .flat_map(|depth| depth.visuals.iter())
            .find(|visual| visual.visual_id == shot.visual)
            .ok_or("The root visual is unknown.")?;
        let little = setup.image_byte_order == xproto::ImageOrder::LSB_FIRST;
        let count = (width as usize) * (height as usize);
        // The common screen (32-bit BGRX, little-endian): lent as it came.
        if bits == 32 && little && (visual.red_mask, visual.green_mask, visual.blue_mask) == (0xff0000, 0xff00, 0xff) && shot.data.len() >= count * 4 {
            return Ok(Frame::lent(number, width, height, width as usize * 4, true, Box::new(shot.data)).stamped(super::wall_ms()));
        }
        let rgba = x_pixels_to_rgba(
            &shot.data,
            usize::from(bits / 8),
            little,
            (visual.red_mask, visual.green_mask, visual.blue_mask),
            count,
        )?;
        Ok(Frame::rgba(number, width, height, rgba).stamped(super::wall_ms()))
    }

    /// Whether `number` may be read now ([`READ_GAP`]); marks it read.
    fn due(&mut self, number: u32) -> bool {
        let now = Instant::now();
        if self.read_at.get(&number).is_some_and(|at| now.duration_since(*at) < READ_GAP) {
            return false;
        }
        self.read_at.insert(number, now);
        true
    }
}

/// Reads live: STALE's `since` is the engine's to keep (it asks for no
/// frame of a display before its `since`).
impl Capturer for RootReader {
    fn grab_all(&mut self, wanted: &[Want]) -> Result<Vec<Frame>, String> {
        let rects: Vec<Rect> = self.rects()?.into_iter().filter(|rect| wanted.iter().any(|want| want.display == rect.0)).collect();
        let rects: Vec<Rect> = rects.into_iter().filter(|rect| self.due(rect.0)).collect();
        let mut frames = Vec::with_capacity(rects.len());
        let mut failure = None;
        for rect in rects {
            match self.read(rect) {
                Ok(frame) => frames.push(frame),
                Err(reason) => {
                    log::debug!("[screen] display {} not read: {reason}", rect.0);
                    failure = Some(reason);
                }
            }
        }
        match failure {
            Some(reason) if frames.is_empty() => Err(reason),
            _ => Ok(frames),
        }
    }

    fn grab(&mut self, wanted: Want) -> Result<Option<Frame>, String> {
        match self.rects()?.into_iter().find(|rect| rect.0 == wanted.display) {
            Some(rect) if self.due(rect.0) => self.read(rect).map(Some),
            _ => Ok(None),
        }
    }

    /// A live read anyway (a resume owes one frame).
    fn fresh(&mut self, display: u32) -> Result<Option<Frame>, String> {
        match self.rects()?.into_iter().find(|rect| rect.0 == display) {
            Some(rect) => {
                self.read_at.insert(display, Instant::now());
                self.read(rect).map(Some)
            }
            None => Ok(None),
        }
    }
}

/// A Z-pixmap of `count` pixels → RGBA8 (the epilot crate's conversion:
/// a straight copy for the common 32-bit BGRX little-endian screen, the
/// visual's masks otherwise).
fn x_pixels_to_rgba(data: &[u8], bytes: usize, little: bool, masks: (u32, u32, u32), count: usize) -> Result<Vec<u8>, String> {
    if bytes != 4 && bytes != 3 {
        return Err(format!("Unsupported screen format: {} bits per pixel.", bytes * 8));
    }
    if data.len() < count * bytes {
        return Err("The screen capture came back short.".to_string());
    }
    let mut rgba = vec![255u8; count * 4];
    if bytes == 4 && little && masks == (0xff0000, 0xff00, 0xff) {
        for (out, pixel) in rgba.chunks_exact_mut(4).zip(data.chunks_exact(4)) {
            out[0] = pixel[2];
            out[1] = pixel[1];
            out[2] = pixel[0];
        }
        return Ok(rgba);
    }
    let channel = |pixel: u32, mask: u32| -> u8 {
        if mask == 0 {
            return 0;
        }
        let shift = mask.trailing_zeros();
        let width = (mask >> shift).count_ones();
        let value = (pixel & mask) >> shift;
        (if width >= 8 { value >> (width - 8) } else { value << (8 - width) }) as u8
    };
    for (out, pixel) in rgba.chunks_exact_mut(4).zip(data.chunks_exact(bytes)) {
        let value = match (bytes, little) {
            (4, true) => u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]),
            (4, false) => u32::from_be_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]),
            (_, true) => u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]),
            (_, false) => u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]),
        };
        out[0] = channel(value, masks.0);
        out[1] = channel(value, masks.1);
        out[2] = channel(value, masks.2);
    }
    Ok(rgba)
}

/// A portal stream as the portal describes it (compositor coordinates).
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct StreamRect {
    /// The portal's stream id; eDE's names the output (`output:NAME`).
    id: Option<String>,
    position: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
}

/// The display number of each portal stream. With the epilot crate's
/// displays (X11, eDE): first the display whose id the stream names
/// (#EXP-2064: eDE's `output:NAME`, so two displays of one size that swap
/// places keep their numbers), then the display the stream's rect overlaps
/// most (an exact rect wins), each display once; a stream left over takes
/// the next free display in position order, then numbers past the last
/// display. Without them (pure Wayland): 1.. by position, left to right
/// then top to bottom, position-less streams last in the portal's order.
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
fn number_streams(streams: &[StreamRect], displays: &[epilot::Display]) -> Vec<u32> {
    let mut numbers: Vec<Option<u32>> = vec![None; streams.len()];
    let mut taken = vec![false; displays.len()];
    for (stream_index, stream) in streams.iter().enumerate() {
        let Some(id) = stream.id.as_deref() else { continue };
        if let Some(display_index) = displays.iter().position(|display| display.id == id) {
            if !taken[display_index] {
                numbers[stream_index] = Some(displays[display_index].number);
                taken[display_index] = true;
            }
        }
    }
    let mut pairs = Vec::new();
    for (stream_index, stream) in streams.iter().enumerate() {
        let (Some((x, y)), Some((width, height))) = (stream.position, stream.size) else {
            continue;
        };
        if numbers[stream_index].is_some() {
            continue;
        }
        for (display_index, display) in displays.iter().enumerate() {
            let left = x.max(display.x) as i64;
            let top = y.max(display.y) as i64;
            let right = (x as i64 + width as i64).min(display.x as i64 + display.width as i64);
            let bottom = (y as i64 + height as i64).min(display.y as i64 + display.height as i64);
            let overlap = (right - left).max(0) * (bottom - top).max(0);
            if overlap == 0 {
                continue;
            }
            let exact = (x, y, width as i64, height as i64) == (display.x, display.y, display.width as i64, display.height as i64);
            pairs.push((exact, overlap, stream_index, display_index));
        }
    }
    // Best first: exact rects, then the largest overlap; ties by order.
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    for (_, _, stream_index, display_index) in pairs {
        if numbers[stream_index].is_none() && !taken[display_index] {
            numbers[stream_index] = Some(displays[display_index].number);
            taken[display_index] = true;
        }
    }
    let mut left_over: Vec<usize> = (0..streams.len()).filter(|&index| numbers[index].is_none()).collect();
    left_over.sort_by_key(|&index| match streams[index].position {
        Some((x, y)) => (0, x, y),
        None => (1, 0, 0),
    });
    let mut free = displays.iter().zip(&taken).filter(|(_, taken)| !**taken).map(|(display, _)| display.number);
    let mut next = displays.iter().map(|display| display.number).max().unwrap_or(0);
    for index in left_over {
        numbers[index] = Some(free.next().unwrap_or_else(|| {
            next += 1;
            next
        }));
    }
    numbers.into_iter().map(|number| number.unwrap_or(0)).collect()
}

/// Whether a `width` x `height` frame can be display `number`'s: it has
/// that display's pixel size (`sizes`: each display the streams were
/// numbered against). #EXP-1908: the streams keep the rects of session
/// start, so after a layout change a stream may carry another display's
/// number; its frames are then not that display's size and are refused
/// (they would be labelled and masked by the wrong display's windows). A
/// number past the displays (pure Wayland) has no size to differ from.
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
fn frame_fits(sizes: &[(u32, (u32, u32))], number: u32, width: u32, height: u32) -> bool {
    sizes.iter().find(|(display, _)| *display == number).is_none_or(|(_, size)| *size == (width, height))
}

/// One stream's answer to a grab ([`Streams::ask`]).
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
struct Answer {
    ended: bool,
    seq: u64,
    /// STAMP: when the held buffer arrived (Unix ms).
    at: i64,
    image: Option<(u32, u32, Vec<u8>)>,
}

/// What a grab asks of one stream: its index, the seq last handed out
/// (`u64::MAX` = only whether it ended) and STALE's `since`.
type Ask = (usize, u64, Option<Instant>);

/// The streams of one ScreenCast session (the portal's, on PipeWire);
/// dropping them closes the session.
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
trait Streams: Send {
    /// Each stream as the portal described it at the session's start.
    fn rects(&self) -> &[StreamRect];
    /// The held frame of each asked stream newer than its seq, one
    /// [`Answer`] per ask.
    fn ask(&mut self, asks: Vec<Ask>) -> Result<Vec<Answer>, String>;
}

/// Opens a new session (the portal with the saved restore token).
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
type Open<S> = Arc<dyn Fn() -> Result<S, String> + Send + Sync>;

#[cfg_attr(not(feature = "portal"), allow(dead_code))]
enum Sharing<S> {
    Live(S),
    /// #EXP-2064: the display set changed; the new session comes here.
    Reopening(mpsc::Receiver<Result<S, String>>),
    /// The session that could not open again, and why.
    Gone(String),
}

/// #EXP-2064: the portal capturer's numbering and its session over the
/// display set: the streams numbered against the displays they were
/// shared under; when that set changes the session closes and a new one
/// opens (the saved restore token) on a thread of its own, so a chooser
/// the person has not answered yet holds up no tick and no stop. Grabs
/// meanwhile have nothing; a session that did not open again (declined,
/// failed) answers its reason from then on.
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
struct Shared<S> {
    session: Sharing<S>,
    open: Open<S>,
    numbers: Vec<u32>,
    /// The pixel size of each display the streams were numbered against.
    sizes: Vec<(u32, (u32, u32))>,
    mapped_from: Option<Vec<epilot::Display>>,
    /// Per stream: the seq `grab_all` last handed out.
    seen: Vec<u64>,
    /// Since when every stream reads ended or the session does not answer.
    silent: Option<Instant>,
    /// How long that may last: [`ENDED_AFTER`].
    ended_after: Duration,
}

/// EDE-69: how long a dead session may wait for a changed display set, which
/// opens a new one (eDE ends the whole session with an unplugged output, and
/// the displays are read anew every [`DISPLAYS_TTL`]). Past it the sharing
/// ended for good: somebody stopped it from the desktop's indicator, and it
/// is not for this process to start it again behind their back.
#[cfg_attr(not(feature = "portal"), allow(dead_code))]
const ENDED_AFTER: Duration = Duration::from_secs(10);

#[cfg_attr(not(feature = "portal"), allow(dead_code))]
const ENDED: &str = crate::ENDED;

#[cfg_attr(not(feature = "portal"), allow(dead_code))]
impl<S: Streams + 'static> Shared<S> {
    fn new(streams: S, open: Open<S>) -> Shared<S> {
        let count = streams.rects().len();
        Shared { session: Sharing::Live(streams), open, numbers: Vec::new(), sizes: Vec::new(), mapped_from: None, seen: vec![0; count], silent: None, ended_after: ENDED_AFTER }
    }

    /// Before every grab, with the displays now: takes a session that
    /// opened again, reopens on a changed display set, numbers the
    /// streams. `Ok(false)` = no session yet (reopening).
    fn refresh(&mut self, displays: &[epilot::Display]) -> Result<bool, String> {
        if let Sharing::Reopening(done) = &self.session {
            self.session = match done.try_recv() {
                Ok(Ok(streams)) => {
                    log::info!("[screen] ScreenCast portal reopened: {} monitor stream(s)", streams.rects().len());
                    self.seen = vec![0; streams.rects().len()];
                    self.mapped_from = None;
                    Sharing::Live(streams)
                }
                Ok(Err(reason)) => {
                    log::warn!("[screen] the ScreenCast session did not open again: {reason}");
                    Sharing::Gone(reason)
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(mpsc::TryRecvError::Disconnected) => Sharing::Gone("The screen sharing session did not open again.".to_string()),
            };
        }
        let streams = match &self.session {
            Sharing::Live(streams) => streams,
            Sharing::Reopening(_) => return Ok(false),
            Sharing::Gone(reason) => return Err(reason.clone()),
        };
        match self.mapped_from.as_deref() {
            Some(from) if from == displays => {}
            Some(_) => {
                self.reopen();
                return Ok(false);
            }
            None => {
                self.numbers = number_streams(streams.rects(), displays);
                self.sizes = displays.iter().map(|display| (display.number, epilot::pixel_size(display))).collect();
                self.mapped_from = Some(displays.to_vec());
            }
        }
        Ok(true)
    }

    /// The sharing ended for good ([`ENDED_AFTER`]), or did not open again.
    fn ended(&self) -> bool {
        matches!(self.session, Sharing::Gone(_))
    }

    /// The session gave nothing and cannot on its own: closed for good once
    /// that lasted [`Shared::ended_after`].
    fn dead(&mut self, reason: String) -> String {
        if self.silent.get_or_insert_with(Instant::now).elapsed() >= self.ended_after {
            self.session = Sharing::Gone(reason.clone());
        }
        reason
    }

    /// The old session closes first (its rects are of the old set), then
    /// a new one opens on a thread of its own.
    fn reopen(&mut self) {
        log::info!("[screen] the displays changed: reopening the ScreenCast session");
        self.session = Sharing::Gone(String::new());
        self.silent = None;
        let (done, opened) = mpsc::channel();
        let open = self.open.clone();
        let spawned = std::thread::Builder::new().name("screen-portal-reopen".to_string()).spawn(move || {
            let _ = done.send(open());
        });
        self.session = match spawned {
            Ok(_) => Sharing::Reopening(opened),
            Err(error) => Sharing::Gone(format!("The screen sharing session did not open again: {error}")),
        };
    }

    fn streams(&mut self) -> &mut S {
        match &mut self.session {
            Sharing::Live(streams) => streams,
            _ => unreachable!("refresh said the session is live"),
        }
    }

    fn grab_all(&mut self, wanted: &[Want], displays: &[epilot::Display]) -> Result<Vec<Frame>, String> {
        if !self.refresh(displays)? {
            return Ok(Vec::new());
        }
        // Every stream is asked (an all-ended answer is the session's end);
        // only the wanted ones are converted.
        let asks = (0..self.seen.len())
            .map(|index| match wanted.iter().find(|want| self.numbers.get(index) == Some(&want.display)) {
                Some(want) => (index, self.seen[index], want.since),
                None => (index, u64::MAX, None),
            })
            .collect();
        let answers = match self.streams().ask(asks) {
            Ok(answers) if answers.iter().all(|answer| answer.ended) => return Err(self.dead(ENDED.to_string())),
            Ok(answers) => answers,
            Err(reason) => return Err(self.dead(reason)),
        };
        self.silent = None;
        let mut frames = Vec::new();
        for (index, answer) in answers.into_iter().enumerate() {
            let Some((width, height, rgba)) = answer.image else { continue };
            self.seen[index] = answer.seq;
            if !frame_fits(&self.sizes, self.numbers[index], width, height) {
                log::debug!("[screen] a {width}x{height} frame is not display {}'s: dropped", self.numbers[index]);
                continue;
            }
            frames.push(Frame::rgba(self.numbers[index], width, height, rgba).stamped(answer.at));
        }
        Ok(frames)
    }

    fn grab(&mut self, wanted: Want, displays: &[epilot::Display]) -> Result<Option<Frame>, String> {
        if !self.refresh(displays)? {
            return Ok(None);
        }
        let Some(index) = self.numbers.iter().position(|&number| number == wanted.display) else {
            return Ok(None);
        };
        let mut answers = self.streams().ask(vec![(index, 0, wanted.since)])?;
        let Some(answer) = answers.pop() else { return Ok(None) };
        let Some((width, height, rgba)) = answer.image else {
            return if answer.ended { Err(ENDED.to_string()) } else { Ok(None) };
        };
        self.seen[index] = answer.seq;
        if !frame_fits(&self.sizes, wanted.display, width, height) {
            return Ok(None);
        }
        Ok(Some(Frame::rgba(wanted.display, width, height, rgba).stamped(answer.at)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(number: u32, x: i32, y: i32, width: u32, height: u32) -> epilot::Display {
        epilot::Display { id: format!("output:{number}"), number, x, y, width, height, primary: number == 1 }
    }

    fn stream(x: i32, y: i32, width: i32, height: i32) -> StreamRect {
        StreamRect { id: None, position: Some((x, y)), size: Some((width, height)) }
    }

    #[test]
    fn streams_take_the_number_of_the_randr_monitor_they_cover() {
        // RandR lists the right monitor first; the portal the left one.
        let displays = [display(1, 1920, 0, 2560, 1440), display(2, 0, 0, 1920, 1080)];
        let streams = [stream(0, 0, 1920, 1080), stream(1920, 0, 2560, 1440)];
        assert_eq!(number_streams(&streams, &displays), vec![2, 1]);
    }

    #[test]
    fn a_scaled_stream_maps_by_overlap_and_a_stranger_takes_the_free_number() {
        let displays = [display(1, 0, 0, 3840, 2160), display(2, 3840, 0, 1920, 1080)];
        // A logical (scaled) rect for display 1, none for display 2.
        let streams = [StreamRect { id: None, position: None, size: None }, stream(0, 0, 1920, 1080)];
        assert_eq!(number_streams(&streams, &displays), vec![2, 1]);
        // More streams than displays: numbers past the last one.
        let streams = [stream(0, 0, 3840, 2160), stream(9000, 0, 10, 10), stream(3840, 0, 1920, 1080)];
        let three = [display(1, 0, 0, 3840, 2160)];
        assert_eq!(number_streams(&streams, &three), vec![1, 3, 2]);
    }

    /// #EXP-1908: one session shares the laptop panel; docking moves it.
    #[test]
    fn a_stream_numbered_by_its_rect_of_session_start_is_refused_after_the_layout_moved() {
        let streams = [stream(0, 0, 1920, 1080)];
        // The external monitor takes (0,0), the panel moves to its right.
        let displays = [display(1, 0, 0, 2560, 1440), display(2, 2560, 0, 1920, 1080)];
        let numbers = number_streams(&streams, &displays);
        assert_eq!(numbers, vec![1], "the rect of session start lies on the external monitor now");
        let sizes: Vec<(u32, (u32, u32))> = displays.iter().map(|display| (display.number, (display.width, display.height))).collect();
        assert!(!frame_fits(&sizes, numbers[0], 1920, 1080), "the panel's frame under the external monitor's number");
        assert!(frame_fits(&sizes, 2, 1920, 1080));
        assert!(frame_fits(&[], 1, 1920, 1080), "no displays (pure Wayland): nothing to differ from");
    }

    #[test]
    fn without_displays_streams_number_by_position() {
        let streams = [stream(1920, 0, 1920, 1080), StreamRect { id: None, position: None, size: None }, stream(0, 0, 1920, 1080)];
        assert_eq!(number_streams(&streams, &[]), vec![2, 3, 1]);
    }

    fn named(id: &str, number: u32, x: i32, y: i32, width: u32, height: u32) -> epilot::Display {
        epilot::Display { id: id.to_string(), number, x, y, width, height, primary: number == 1 }
    }

    fn named_stream(id: &str, x: i32, y: i32, width: i32, height: i32) -> StreamRect {
        StreamRect { id: Some(id.to_string()), ..stream(x, y, width, height) }
    }

    /// #EXP-2064: two displays of one size swap places; eDE's streams name
    /// their outputs, so each keeps its number though its rect (of the
    /// session's start) now lies on the other display.
    #[test]
    fn streams_that_name_their_output_keep_its_number_whatever_the_rects_say() {
        let streams = [named_stream("output:A", 0, 0, 1920, 1080), named_stream("output:B", 1920, 0, 1920, 1080)];
        let before = [named("output:A", 1, 0, 0, 1920, 1080), named("output:B", 2, 1920, 0, 1920, 1080)];
        assert_eq!(number_streams(&streams, &before), vec![1, 2]);
        let swapped = [named("output:A", 1, 1920, 0, 1920, 1080), named("output:B", 2, 0, 0, 1920, 1080)];
        assert_eq!(number_streams(&streams, &swapped), vec![1, 2], "by name, not by the stale rects");
        let by_rect: Vec<StreamRect> = streams.iter().map(|s| StreamRect { id: None, ..s.clone() }).collect();
        assert_eq!(number_streams(&by_rect, &swapped), vec![2, 1], "without names the rects decide (the session reopens for that)");
        // A name nobody has (another desktop's opaque id) falls back to the rect.
        let opaque = [named_stream("0", 1920, 0, 1920, 1080)];
        assert_eq!(number_streams(&opaque, &before), vec![2]);
    }

    /// A portal session's streams for the tests: each stream delivers a new
    /// frame of its size on every ask; dropping it counts a close.
    struct Fake {
        rects: Vec<StreamRect>,
        seq: u64,
        closed: Arc<std::sync::atomic::AtomicUsize>,
        /// Somebody stopped the sharing: every stream reads ended.
        stopped: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Streams for Fake {
        fn rects(&self) -> &[StreamRect] {
            &self.rects
        }

        fn ask(&mut self, asks: Vec<Ask>) -> Result<Vec<Answer>, String> {
            self.seq += 1;
            if self.stopped.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(asks.iter().map(|_| Answer { ended: true, seq: 0, at: 0, image: None }).collect());
            }
            Ok(asks
                .into_iter()
                .map(|(index, seen, _)| {
                    let size = self.rects[index].size.unwrap();
                    let image = (seen < self.seq).then(|| (size.0 as u32, size.1 as u32, vec![0; (size.0 * size.1 * 4) as usize]));
                    Answer { ended: false, seq: self.seq, at: 0, image }
                })
                .collect())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.closed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// The portal for the tests: what it shares now (eDE: every output by
    /// name), how often it opened, and a gate standing for the chooser
    /// (each open waits for one `answer`).
    struct Portal {
        shares: std::sync::Mutex<Vec<StreamRect>>,
        opened: std::sync::atomic::AtomicUsize,
        closed: Arc<std::sync::atomic::AtomicUsize>,
        chooser: std::sync::Mutex<mpsc::Receiver<Result<(), String>>>,
    }

    impl Portal {
        fn open(&self) -> Result<Fake, String> {
            self.opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.chooser.lock().unwrap().recv().map_err(|_| "no answer".to_string())??;
            Ok(Fake { rects: self.shares.lock().unwrap().clone(), seq: 0, closed: self.closed.clone(), stopped: Default::default() })
        }
    }

    fn wants(displays: &[u32]) -> Vec<Want> {
        displays.iter().map(|&display| Want { display, since: None }).collect()
    }

    /// The frames' (display, width, height).
    fn grabbed(shared: &mut Shared<Fake>, wanted: &[u32], displays: &[epilot::Display]) -> Result<Vec<(u32, u32, u32)>, String> {
        let mut frames: Vec<(u32, u32, u32)> = shared.grab_all(&wants(wanted), displays)?.into_iter().map(|f| (f.display, f.width, f.height)).collect();
        frames.sort();
        Ok(frames)
    }

    /// Grabs until the reopened session is in (the thread that opens it).
    fn reopened(shared: &mut Shared<Fake>, wanted: &[u32], displays: &[epilot::Display]) -> Result<Vec<(u32, u32, u32)>, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let frames = grabbed(shared, wanted, displays)?;
            if !frames.is_empty() {
                return Ok(frames);
            }
            assert!(Instant::now() < deadline, "the session never opened again");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// #EXP-2064 on eDE's terms: two outputs, one unplugged and plugged
    /// back. Each change closes the session and opens a new one (the
    /// chooser; grabs have nothing while it is up), and frames come back
    /// for every output with its own number and size.
    #[test]
    fn a_changed_display_set_reopens_the_session_and_frames_resume_with_the_right_numbers() {
        use std::sync::atomic::Ordering::SeqCst;
        let a = named("output:A", 1, 0, 0, 1920, 1080);
        let b = named("output:B", 2, 1920, 0, 1280, 720);
        let both = vec![named_stream("output:A", 0, 0, 1920, 1080), named_stream("output:B", 1920, 0, 1280, 720)];
        let (answer, chooser) = mpsc::channel();
        let portal = Arc::new(Portal { shares: std::sync::Mutex::new(both.clone()), opened: Default::default(), closed: Default::default(), chooser: std::sync::Mutex::new(chooser) });
        answer.send(Ok(())).unwrap();
        let first = portal.open().unwrap();
        let open: Open<Fake> = {
            let portal = portal.clone();
            Arc::new(move || portal.open())
        };
        let mut shared = Shared::new(first, open);
        assert_eq!(grabbed(&mut shared, &[1, 2], &[a.clone(), b.clone()]), Ok(vec![(1, 1920, 1080), (2, 1280, 720)]));

        // B is unplugged: the session closes, a new one opens (the chooser
        // up: nothing meanwhile, and no tick waits for it).
        *portal.shares.lock().unwrap() = vec![named_stream("output:A", 0, 0, 1920, 1080)];
        let started = Instant::now();
        assert_eq!(grabbed(&mut shared, &[1], &[a.clone()]), Ok(vec![]));
        assert!(started.elapsed() < Duration::from_secs(1), "the reopen held up the tick");
        assert_eq!(portal.closed.load(SeqCst), 1, "the old session closed");
        assert_eq!(grabbed(&mut shared, &[1], &[a.clone()]), Ok(vec![]), "the chooser is still up");
        answer.send(Ok(())).unwrap();
        assert_eq!(reopened(&mut shared, &[1], &[a.clone()]), Ok(vec![(1, 1920, 1080)]));
        assert_eq!(portal.opened.load(SeqCst), 2);

        // B is back, now LEFT of A and the portal lists it first: by name.
        let b_left = named("output:B", 2, 0, 0, 1280, 720);
        let a_right = named("output:A", 1, 1280, 0, 1920, 1080);
        *portal.shares.lock().unwrap() = vec![named_stream("output:B", 0, 0, 1280, 720), named_stream("output:A", 1280, 0, 1920, 1080)];
        assert_eq!(grabbed(&mut shared, &[1, 2], &[a_right.clone(), b_left.clone()]), Ok(vec![]));
        answer.send(Ok(())).unwrap();
        let displays = [a_right.clone(), b_left.clone()];
        assert_eq!(reopened(&mut shared, &[1, 2], &displays), Ok(vec![(1, 1920, 1080), (2, 1280, 720)]));
        assert_eq!((portal.opened.load(SeqCst), portal.closed.load(SeqCst)), (3, 2));
        // An unchanged set opens nothing.
        assert_eq!(grabbed(&mut shared, &[1, 2], &displays), Ok(vec![(1, 1920, 1080), (2, 1280, 720)]));
        assert_eq!(portal.opened.load(SeqCst), 3);

        // A new mode on A, and the person declines the chooser: the grabs
        // say so from then on (as a share stopped from the indicator).
        let a_big = named("output:A", 1, 1280, 0, 2560, 1440);
        answer.send(Err("screen sharing was declined".to_string())).unwrap();
        let displays = [a_big, b_left];
        let deadline = Instant::now() + Duration::from_secs(10);
        let declined = loop {
            match grabbed(&mut shared, &[1, 2], &displays) {
                Ok(frames) => assert!(frames.is_empty(), "frames without a session: {frames:?}"),
                Err(reason) => break reason,
            }
            assert!(Instant::now() < deadline, "the declined reopen never answered");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(declined, "screen sharing was declined");
        assert!(shared.ended(), "a declined reopen is the end");
        assert_eq!(shared.grab(Want { display: 1, since: None }, &displays).map(|f| f.is_some()), Err(declined));
    }

    /// EDE-69: a session that ended (Stop sharing in the desktop's own
    /// indicator). A changed display set within the grace opens a new one;
    /// without one the capture ended for good, and nothing opens it again.
    #[test]
    fn a_session_stopped_from_outside_ends_the_capture_unless_the_displays_changed() {
        use std::sync::atomic::Ordering::SeqCst;
        let a = named("output:A", 1, 0, 0, 1920, 1080);
        let b = named("output:B", 2, 1920, 0, 1280, 720);
        let closed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let share = {
            let (closed, stopped) = (closed.clone(), stopped.clone());
            move || Fake { rects: vec![named_stream("output:A", 0, 0, 1920, 1080)], seq: 0, closed: closed.clone(), stopped: stopped.clone() }
        };
        let open: Open<Fake> = {
            let (opened, share) = (opened.clone(), share.clone());
            Arc::new(move || {
                opened.fetch_add(1, SeqCst);
                Ok(share())
            })
        };
        let mut shared = Shared::new(share(), open);
        let both = [a.clone(), b];
        assert_eq!(grabbed(&mut shared, &[1], &both), Ok(vec![(1, 1920, 1080)]));
        // Unplugged: eDE ends the session before the displays are read anew.
        stopped.store(true, SeqCst);
        assert_eq!(grabbed(&mut shared, &[1], &both), Err(ENDED.to_string()));
        assert!(!shared.ended(), "within the grace");
        stopped.store(false, SeqCst);
        assert_eq!(reopened(&mut shared, &[1], &[a.clone()]), Ok(vec![(1, 1920, 1080)]));
        assert_eq!(opened.load(SeqCst), 1);
        // Stopped by the person: the displays are the same.
        shared.ended_after = Duration::ZERO;
        stopped.store(true, SeqCst);
        assert_eq!(grabbed(&mut shared, &[1], &[a.clone()]), Err(ENDED.to_string()));
        assert!(shared.ended());
        assert_eq!(closed.load(SeqCst), 2, "the dead session is closed");
        stopped.store(false, SeqCst);
        assert_eq!(grabbed(&mut shared, &[1], &[a]), Err(ENDED.to_string()));
        assert_eq!(opened.load(SeqCst), 1, "it was started again behind the person's back");
    }

    /// A stop while the chooser of a reopen is up does not wait for it; the
    /// session it opens later closes at once.
    #[test]
    fn a_stop_during_a_reopen_does_not_wait_for_the_chooser() {
        use std::sync::atomic::Ordering::SeqCst;
        let a = named("output:A", 1, 0, 0, 1920, 1080);
        let (answer, chooser) = mpsc::channel();
        let portal = Arc::new(Portal { shares: std::sync::Mutex::new(vec![named_stream("output:A", 0, 0, 1920, 1080)]), opened: Default::default(), closed: Default::default(), chooser: std::sync::Mutex::new(chooser) });
        answer.send(Ok(())).unwrap();
        let first = portal.open().unwrap();
        let open: Open<Fake> = {
            let portal = portal.clone();
            Arc::new(move || portal.open())
        };
        let mut shared = Shared::new(first, open);
        assert_eq!(grabbed(&mut shared, &[1], &[a.clone()]), Ok(vec![(1, 1920, 1080)]));
        let moved = named("output:A", 1, 0, 0, 1600, 900);
        assert_eq!(grabbed(&mut shared, &[1], &[moved]), Ok(vec![]));
        let started = Instant::now();
        drop(shared);
        assert!(started.elapsed() < Duration::from_millis(500), "the stop waited for the chooser");
        assert_eq!(portal.closed.load(SeqCst), 1);
        answer.send(Ok(())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while portal.closed.load(SeqCst) < 2 {
            assert!(Instant::now() < deadline, "the late session was never closed");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn x_pixels_convert_bgrx_and_565() {
        let bgrx = [10, 20, 30, 0, 1, 2, 3, 0];
        assert_eq!(x_pixels_to_rgba(&bgrx, 4, true, (0xff0000, 0xff00, 0xff), 2).unwrap(), vec![30, 20, 10, 255, 3, 2, 1, 255]);
        // 565 is not 3 or 4 bytes: refused.
        assert!(x_pixels_to_rgba(&[0, 0], 2, true, (0xf800, 0x7e0, 0x1f), 1).is_err());
        assert!(x_pixels_to_rgba(&bgrx, 4, true, (0xff0000, 0xff00, 0xff), 3).is_err());
    }
}
