//! #FEED-429: the banner of a Windows host without a window of its own (the
//! background service, which runs the sessions since 0.14.222): a small
//! layered window, drawn here with GDI after the desktop app's bar
//! (`ui::computer_indicator`, `computer-use-banner.json` `layout`), at the
//! bottom centre of the display the run works on, in that display's scale.
//! Top-most, never activated, click-through, in no taskbar.
//!
//! It is confirmed per display ([`Banner::visible_on`]): only a banner on
//! the display a call works on lets the call through. Whatever Windows
//! refuses is logged with its own error, and [`blocked`] tells the device
//! check: the same window, drawn fully transparent.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, SetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Dwm::{DwmFlush, DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Graphics::Gdi::{
    AddFontMemResourceEx, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GdiFlush, GetMonitorInfoW,
    MonitorFromRect, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CALCRECT, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HBITMAP,
    HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONULL, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowRect, IsIconic, IsWindowVisible, PeekMessageW, RegisterClassExW,
    SetWindowPos, ShowWindow, UpdateLayeredWindow, HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::backend::{self, Target};
use crate::core::Banner;

/// How often the window is looked at while the banner is up (a call waits
/// 5 s for it, [`crate::core::BANNER_WAIT`]).
const TICK: Duration = Duration::from_millis(250);

/// How long a failed look of [`blocked`] stands.
const RETRY: Duration = Duration::from_secs(30);

/// The window floats this far above the display's visible bottom, and
/// leaves as much on both sides.
const AIR: f32 = 16.;

type Color = [f32; 3];

/// `$color.popover`, `foreground`, `mutedForeground` of the dark theme the
/// desktop app's bar is drawn in.
const POPOVER: Color = [37., 37., 37.];
const FOREGROUND: Color = [250., 250., 250.];
const MUTED: Color = [161., 161., 161.];
const WHITE: Color = [255., 255., 255.];
/// The strong stroke (the bar) and the hairline (the key).
const STROKE_STRONG: f32 = 0.12;
const HAIRLINE: f32 = 0.10;

/// `what` failed, and what Windows says about it.
fn os_error(what: &str) -> String {
    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        // GDI calls often fail without saying why.
        Some(0) | None => format!("{what} failed (Windows gives no error code)"),
        Some(_) => format!("{what} failed: {err}"),
    }
}

/// A call's own error, never one left by an earlier call.
fn clear_error() {
    // SAFETY: sets this thread's last-error value, nothing else.
    unsafe { SetLastError(0) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Every rect here in physical pixels, whatever the process is set to.
struct DpiAware(DPI_AWARENESS_CONTEXT);

impl DpiAware {
    fn enter() -> DpiAware {
        // SAFETY: no pointers; null = refused, and nothing to put back.
        DpiAware(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for DpiAware {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the context this thread had before.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

/// What the bar says.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bar {
    label: String,
    holds: bool,
}

/// Where it goes: the display's rect, what the taskbar leaves of it, and
/// its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    work: (i32, i32, i32, i32),
    dpi: u32,
}

impl Place {
    /// The place on the 0-based display `index` (`None` = the primary).
    fn of(index: Option<usize>) -> Result<Place, String> {
        let displays = backend::open(Target::Person, None)?.displays()?;
        let display = match index {
            Some(index) => displays.get(index),
            None => displays.iter().find(|display| display.primary).or(displays.first()),
        }
        .ok_or_else(|| format!("display {} is not there", index.unwrap_or_default() + 1))?;
        let rect = RECT {
            left: display.x,
            top: display.y,
            right: display.x + display.width as i32,
            bottom: display.y + display.height as i32,
        };
        clear_error();
        // SAFETY: `rect` is a live RECT.
        let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) };
        if monitor.is_null() {
            return Err(os_error("MonitorFromRect"));
        }
        // SAFETY: MONITORINFO is plain data.
        let mut info: MONITORINFO = unsafe { zeroed() };
        info.cbSize = size_of::<MONITORINFO>() as u32;
        // SAFETY: `info` is a live MONITORINFO whose cbSize says so.
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return Err(os_error("GetMonitorInfoW"));
        }
        let (mut dpi, mut dpi_y) = (96, 96);
        // SAFETY: two live u32s. A display that does not say is at 100 %.
        if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) } != 0 || dpi == 0 {
            dpi = 96;
        }
        let work = info.rcWork;
        Ok(Place { work: (work.left, work.top, work.right, work.bottom), dpi })
    }
}

/// A 32-bit top-down bitmap selected into a DC of its own.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *mut u8,
    len: usize,
}

impl Dib {
    fn new(width: i32, height: i32) -> Result<Dib, String> {
        clear_error();
        // SAFETY: a null DC = one for the screen.
        let dc = unsafe { CreateCompatibleDC(null_mut()) };
        if dc.is_null() {
            return Err(os_error("CreateCompatibleDC"));
        }
        // SAFETY: BITMAPINFO is plain data.
        let mut info: BITMAPINFO = unsafe { zeroed() };
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..info.bmiHeader
        };
        let mut bits: *mut c_void = null_mut();
        // SAFETY: `info` describes the bitmap; `bits` receives its pixels,
        // owned by the bitmap.
        let bitmap = unsafe { CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
        if bitmap.is_null() || bits.is_null() {
            let err = os_error("CreateDIBSection");
            // SAFETY: the DC created above.
            unsafe { DeleteDC(dc) };
            return Err(err);
        }
        // SAFETY: both handles are live.
        let before = unsafe { SelectObject(dc, bitmap) };
        Ok(Dib { dc, bitmap, before, bits: bits.cast(), len: width as usize * height as usize * 4 })
    }

    /// Its pixels, B G R A.
    fn pixels(&mut self) -> &mut [u8] {
        // SAFETY: GDI's batch lands before the bits are touched; they are
        // `len` bytes and live as long as the bitmap.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.len)
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: made in `new`, let go once, the bitmap after it is
        // selected out.
        unsafe {
            SelectObject(self.dc, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// The app's own faces, known to this process alone.
fn load_faces() {
    static FACES: [&[u8]; 2] =
        [include_bytes!("../../../../assets/fonts/Inter-Regular.ttf"), include_bytes!("../../../../assets/fonts/Inter-SemiBold.ttf")];
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for face in FACES {
            let count = 0u32;
            clear_error();
            // SAFETY: `face` is static and its length passed alongside. A
            // refused one leaves GDI's own substitute.
            if unsafe { AddFontMemResourceEx(face.as_ptr().cast(), face.len() as u32, null(), &count) }.is_null() {
                log::warn!("[computer] the banner's font: {}", os_error("AddFontMemResourceEx"));
            }
        }
    });
}

#[derive(Clone, Copy)]
struct Face {
    size: f32,
    semibold: bool,
}

const SMALL: Face = Face { size: 14., semibold: false };
const VALUE: Face = Face { size: 14., semibold: true };
const KEY: Face = Face { size: 12., semibold: false };

struct Font(HGDIOBJ);

impl Font {
    fn new(face: Face, scale: f32) -> Result<Font, String> {
        load_faces();
        let (name, weight) = if face.semibold { ("Inter SemiBold", 600) } else { ("Inter", 400) };
        let name = wide(name);
        let height = -(face.size * scale).round() as i32;
        clear_error();
        // SAFETY: `name` is a live NUL-ended string.
        let font = unsafe {
            CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, u32::from(DEFAULT_CHARSET), 0, 0, u32::from(ANTIALIASED_QUALITY), 0, name.as_ptr())
        };
        if font.is_null() {
            return Err(os_error("CreateFontW"));
        }
        Ok(Font(font))
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: made in `new`, selected into no DC any more.
        unsafe { DeleteObject(self.0) };
    }
}

/// `text` in `rect` of `dc`; with `measure`, `rect` becomes its size.
fn text_out(dc: HDC, text: &str, face: Face, scale: f32, rect: &mut RECT, measure: bool) -> Result<(), String> {
    let font = Font::new(face, scale)?;
    let units = wide(text);
    let how = DT_SINGLELINE | DT_NOPREFIX | if measure { DT_CALCRECT } else { DT_VCENTER | DT_END_ELLIPSIS };
    clear_error();
    // SAFETY: the DC, the font and the NUL-ended text are live; DrawTextW
    // writes nothing into the text without DT_MODIFYSTRING.
    let drawn = unsafe {
        let before = SelectObject(dc, font.0);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, 0x00ff_ffff);
        let drawn = DrawTextW(dc, units.as_ptr(), -1, rect, how);
        SelectObject(dc, before);
        drawn
    };
    if drawn == 0 {
        return Err(os_error("DrawTextW"));
    }
    Ok(())
}

fn text_width(dc: HDC, text: &str, face: Face, scale: f32) -> Result<f32, String> {
    if text.is_empty() {
        return Ok(0.);
    }
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    text_out(dc, text, face, scale, &mut rect, true)?;
    Ok((rect.right - rect.left) as f32)
}

/// The bar's pixels, premultiplied.
struct Canvas {
    width: i32,
    height: i32,
    /// B G R A.
    pixels: Vec<u8>,
}

/// A box in physical pixels.
#[derive(Clone, Copy)]
struct Shape {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
}

impl Shape {
    /// How far the middle of pixel (`x`, `y`) is outside the edge.
    fn distance(&self, x: i32, y: i32) -> f32 {
        let radius = self.radius.min(self.width / 2.).min(self.height / 2.);
        let dx = (x as f32 + 0.5 - self.x - self.width / 2.).abs() - self.width / 2. + radius;
        let dy = (y as f32 + 0.5 - self.y - self.height / 2.).abs() - self.height / 2. + radius;
        dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - radius
    }
}

impl Canvas {
    fn new(width: i32, height: i32) -> Canvas {
        Canvas { width, height, pixels: vec![0; width as usize * height as usize * 4] }
    }

    fn blend(&mut self, x: i32, y: i32, color: Color, alpha: f32) {
        if alpha <= 0. || x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let source = [color[2], color[1], color[0], 255.];
        for (below, source) in self.pixels[at..at + 4].iter_mut().zip(source) {
            *below = (source * alpha + f32::from(*below) * (1. - alpha)).round().clamp(0., 255.) as u8;
        }
    }

    fn each(&mut self, shape: Shape, color: Color, alpha: impl Fn(f32) -> f32) {
        for y in shape.y.floor() as i32 - 1..=(shape.y + shape.height).ceil() as i32 {
            for x in shape.x.floor() as i32 - 1..=(shape.x + shape.width).ceil() as i32 {
                self.blend(x, y, color, alpha(shape.distance(x, y)));
            }
        }
    }

    fn fill(&mut self, shape: Shape, color: Color) {
        self.each(shape, color, |distance| (0.5 - distance).clamp(0., 1.));
    }

    /// A `width` wide line inside the edge.
    fn stroke(&mut self, shape: Shape, width: f32, color: Color, alpha: f32) {
        self.each(shape, color, |distance| ((0.5 - distance).clamp(0., 1.) - (0.5 - distance - width).clamp(0., 1.)) * alpha);
    }

    fn text(&mut self, text: &str, face: Face, scale: f32, x: f32, width: f32, color: Color) -> Result<(), String> {
        let (left, wide) = (x.round() as i32, width.ceil() as i32);
        if text.is_empty() || wide <= 0 {
            return Ok(());
        }
        let mut mask = Dib::new(wide, self.height)?;
        mask.pixels().fill(0);
        let mut rect = RECT { left: 0, top: 0, right: wide, bottom: self.height };
        text_out(mask.dc, text, face, scale, &mut rect, false)?;
        for (at, pixel) in mask.pixels().chunks_exact(4).enumerate() {
            let at = at as i32;
            self.blend(left + at % wide, at / wide, color, f32::from(pixel[0].max(pixel[1]).max(pixel[2])) / 255.);
        }
        Ok(())
    }

    /// The glyph `computer` (`nav-computer`) in a `size` box.
    fn glyph(&mut self, x: f32, y: f32, size: f32, color: Color) {
        let unit = size / 24.;
        // A stroke runs along the middle of its path: 1 unit to each side.
        for (left, top, width, height) in [(5., 2., 14., 8.), (2., 14., 20., 8.)] {
            let shape = Shape {
                x: x + (left - 1.) * unit,
                y: y + (top - 1.) * unit,
                width: (width + 2.) * unit,
                height: (height + 2.) * unit,
                radius: 3. * unit,
            };
            self.stroke(shape, 2. * unit, color, 1.);
        }
        for (left, width) in [(6., 2.), (12., 6.)] {
            let shape = Shape { x: x + (left - 1.) * unit, y: y + 17. * unit, width: (width + 2.) * unit, height: 2. * unit, radius: unit };
            self.fill(shape, color);
        }
    }
}

/// The bar at `scale`, at most `room` wide (a longer label ellipsizes): the
/// boxes of `ui::computer_indicator` at a rem of 16.
fn draw(bar: &Bar, scale: f32, room: f32) -> Result<Canvas, String> {
    let (title, key, abort) = (super::copy("title"), super::copy("key"), super::copy("abort"));
    let px = |value: f32| value * scale;
    let stroke = px(1.).round().max(1.);
    let (side, gap, item_side, item_gap) = (px(10.) + stroke, px(4.), px(8.), px(6.));
    let measure = Dib::new(1, 1)?;
    let title_width = text_width(measure.dc, &title, SMALL, scale)?;
    let title_item = item_side + px(16.) + item_gap + title_width + item_side;
    let (key_width, abort_width) = (text_width(measure.dc, &key, KEY, scale)?, text_width(measure.dc, &abort, SMALL, scale)?);
    let chip = key_width + 2. * (px(6.) + stroke);
    let key_item = if bar.holds { gap + item_side + chip + item_gap + abort_width + item_side } else { 0. };
    let fixed = 2. * side + title_item + key_item;
    let label_width = match bar.label.as_str() {
        "" => 0.,
        label => text_width(measure.dc, label, VALUE, scale)?.min(room - fixed - gap - 2. * px(4.)).max(0.),
    };
    let label_item = if label_width > 0. { gap + label_width + 2. * px(4.) } else { 0. };

    let (width, height) = ((fixed + label_item).ceil(), (px(48.) + 2. * stroke).ceil());
    let mut canvas = Canvas::new(width as i32, height as i32);
    let capsule = Shape { x: 0., y: 0., width, height, radius: px(24.) };
    canvas.fill(capsule, POPOVER);
    canvas.stroke(capsule, stroke, WHITE, STROKE_STRONG);
    let mut x = side + item_side;
    canvas.glyph(x, (height - px(16.)) / 2., px(16.), MUTED);
    x += px(16.) + item_gap;
    canvas.text(&title, SMALL, scale, x, title_width, MUTED)?;
    x += title_width + item_side;
    if label_width > 0. {
        x += gap + px(4.);
        canvas.text(&bar.label, VALUE, scale, x, label_width, FOREGROUND)?;
        x += label_width + px(4.);
    }
    if bar.holds {
        x += gap + item_side;
        let chip_height = px(20.).round();
        let shape = Shape { x: x.round(), y: ((height - chip_height) / 2.).round(), width: chip.round(), height: chip_height, radius: px(6.) };
        canvas.stroke(shape, stroke, WHITE, HAIRLINE);
        canvas.text(&key, KEY, scale, x + stroke + px(6.), key_width, FOREGROUND)?;
        x += chip + item_gap;
        canvas.text(&abort, SMALL, scale, x, abort_width, MUTED)?;
    }
    Ok(canvas)
}

/// The banner's window; it lives on the thread that made it.
struct Window {
    hwnd: HWND,
    /// 255 = the banner, 0 = [`blocked`]'s look, which nobody sees.
    alpha: u8,
    drawn: Option<(Bar, Place)>,
}

impl Window {
    fn open(alpha: u8) -> Result<Window, String> {
        let class = wide("ExponentialComputerUseBanner");
        // SAFETY: null = this program's own module.
        let module = unsafe { GetModuleHandleW(null()) };
        // SAFETY: WNDCLASSEXW is plain data.
        let mut info: WNDCLASSEXW = unsafe { zeroed() };
        info.cbSize = size_of::<WNDCLASSEXW>() as u32;
        info.lpfnWndProc = Some(DefWindowProcW);
        info.hInstance = module;
        info.lpszClassName = class.as_ptr();
        // SAFETY: `info` and the name it points to are live for the call.
        if unsafe { RegisterClassExW(&info) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS } {
            return Err(os_error("RegisterClassExW"));
        }
        let title = wide(&super::copy("title"));
        clear_error();
        // SAFETY: the class is registered, both strings are live.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                module,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(os_error("CreateWindowExW"));
        }
        Ok(Window { hwnd, alpha, drawn: None })
    }

    /// Put `bar` on `display`: drawn again only when it, the display or its
    /// scale changed. Then whether it IS on screen.
    fn put(&mut self, bar: &Bar, display: Option<usize>) -> Result<(), String> {
        self.pump();
        let place = Place::of(display)?;
        if !self.drawn.as_ref().is_some_and(|drawn| *drawn == (bar.clone(), place)) {
            self.paint(bar, place)?;
            self.drawn = Some((bar.clone(), place));
        }
        clear_error();
        // SAFETY: our live window. Over what went top-most since.
        if unsafe { SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) } == 0 {
            return Err(os_error("SetWindowPos"));
        }
        self.on_screen(place)
    }

    fn paint(&self, bar: &Bar, place: Place) -> Result<(), String> {
        let scale = place.dpi as f32 / 96.;
        let (left, _, right, bottom) = place.work;
        let canvas = draw(bar, scale, (right - left) as f32 - 2. * AIR * scale)?;
        let mut dib = Dib::new(canvas.width, canvas.height)?;
        dib.pixels().copy_from_slice(&canvas.pixels);
        let at = POINT { x: left + (right - left - canvas.width) / 2, y: bottom - canvas.height - (AIR * scale).round() as i32 };
        let size = SIZE { cx: canvas.width, cy: canvas.height };
        let from = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: self.alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        clear_error();
        // SAFETY: our live window and DC; every pointer is a live local.
        if unsafe { UpdateLayeredWindow(self.hwnd, null_mut(), &at, &size, dib.dc, &from, 0, &blend, ULW_ALPHA) } == 0 {
            return Err(os_error("UpdateLayeredWindow"));
        }
        // SAFETY: our live window; then the frame that shows it (a desktop
        // without composition has none to wait for).
        unsafe {
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            DwmFlush();
        }
        Ok(())
    }

    fn on_screen(&self, place: Place) -> Result<(), String> {
        // SAFETY: our live window.
        if unsafe { IsWindowVisible(self.hwnd) == 0 || IsIconic(self.hwnd) != 0 } {
            return Err("Windows keeps the banner's window hidden".to_string());
        }
        let mut cloaked = 0u32;
        // SAFETY: `cloaked` is a live u32, its size passed alongside.
        let read = unsafe {
            DwmGetWindowAttribute(self.hwnd, DWMWA_CLOAKED as u32, (&mut cloaked as *mut u32).cast(), size_of::<u32>() as u32)
        };
        if read == 0 && cloaked != 0 {
            return Err(format!("Windows keeps the banner's window cloaked ({cloaked})"));
        }
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        clear_error();
        // SAFETY: `rect` is a live RECT.
        if unsafe { GetWindowRect(self.hwnd, &mut rect) } == 0 {
            return Err(os_error("GetWindowRect"));
        }
        let (left, top, right, bottom) = place.work;
        if rect.right <= rect.left || rect.left < left || rect.top < top || rect.right > right || rect.bottom > bottom {
            return Err(format!(
                "Windows put the banner at {},{} to {},{}, outside the display's {left},{top} to {right},{bottom}",
                rect.left, rect.top, rect.right, rect.bottom
            ));
        }
        Ok(())
    }

    /// Its messages: a window that never reads them counts as hung.
    fn pump(&self) {
        // SAFETY: MSG is plain data; the calls fill and read the live one.
        unsafe {
            let mut message: MSG = zeroed();
            while PeekMessageW(&mut message, self.hwnd, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: our window, on its own thread, once.
        unsafe { DestroyWindow(self.hwnd) };
    }
}

/// The banner's thread: what the host told last, on screen until it goes.
pub(super) fn run(told: &Receiver<Option<Banner>>) {
    let _aware = DpiAware::enter();
    let mut banner: Option<Banner> = None;
    let mut window: Option<Window> = None;
    // The failure in the log already.
    let mut logged: Option<String> = None;
    loop {
        let next = if banner.is_some() {
            told.recv_timeout(TICK)
        } else {
            told.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match next {
            Ok(next) => banner = told.try_iter().last().unwrap_or(next),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let Some(banner) = &banner else {
            window = None;
            logged = None;
            continue;
        };
        // Read before the window is placed: a run that moves on meanwhile
        // waits for the next tick.
        let display = crate::work_screen::banner_index(Target::Person);
        let bar = Bar { label: banner.label.clone(), holds: banner.holds };
        match show(&mut window, &bar, display) {
            Ok(()) => {
                banner.visible_on(display);
                if logged.take().is_some() {
                    log::info!("[computer] the banner's window works again");
                }
                note(Ok(()));
            }
            Err(reason) => {
                banner.visible(false);
                // Made anew on the next tick.
                window = None;
                if logged.as_ref() != Some(&reason) {
                    log::warn!("[computer] no banner on display {}: {reason}", display.map_or("primary".to_string(), |index| (index + 1).to_string()));
                    logged = Some(reason.clone());
                }
                note(Err(reason));
            }
        }
    }
}

fn show(window: &mut Option<Window>, bar: &Bar, display: Option<usize>) -> Result<(), String> {
    if window.is_none() {
        *window = Some(Window::open(255)?);
    }
    window.as_mut().map_or(Ok(()), |window| window.put(bar, display))
}

/// How the banner went last, or how [`blocked`]'s look did.
static LAST: Mutex<Option<(Instant, Result<(), String>)>> = Mutex::new(None);

fn note(result: Result<(), String>) {
    *LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((Instant::now(), result));
}

/// Why no banner can be shown here now; `None` = it can. The first question
/// tries it, with a window nobody sees; after a failure again every
/// [`RETRY`].
pub(super) fn blocked() -> Option<String> {
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, result)) = last.as_ref() {
        if result.is_ok() || at.elapsed() < RETRY {
            return result.clone().err();
        }
    }
    let _aware = DpiAware::enter();
    let result = Window::open(0).and_then(|mut window| window.put(&Bar { label: String::new(), holds: false }, None));
    if let Err(reason) = &result {
        log::warn!("[computer] no banner can be shown on this computer: {reason}");
    }
    *last = Some((Instant::now(), result.clone()));
    result.err()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(label: &str, holds: bool) -> Bar {
        Bar { label: label.to_string(), holds }
    }

    /// The pixels of `window` on the real screen, as a run's screenshot
    /// reads them.
    fn on_the_screen(window: &Window) -> image::RgbaImage {
        let backend = backend::open(Target::Person, None).unwrap();
        let display = backend.displays().unwrap().into_iter().find(|display| display.primary).unwrap();
        let shot = backend.screenshot(&display).unwrap();
        let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: `rect` is a live RECT.
        assert_ne!(unsafe { GetWindowRect(window.hwnd, &mut rect) }, 0);
        let screen = image::RgbaImage::from_raw(shot.width, shot.height, shot.rgba).unwrap();
        let (x, y) = ((rect.left - display.x) as u32, (rect.top - display.y) as u32);
        image::imageops::crop_imm(&screen, x, y, (rect.right - rect.left) as u32, (rect.bottom - rect.top) as u32).to_image()
    }

    fn count(picture: &image::RgbaImage, matches: impl Fn([u8; 4]) -> bool) -> usize {
        picture.pixels().filter(|pixel| matches(pixel.0)).count()
    }

    fn is_popover(pixel: [u8; 4]) -> bool {
        pixel[..3].iter().all(|part| part.abs_diff(37) <= 2)
    }

    /// #FEED-429: the banner is really on the screen: its ground and its
    /// words are in the picture a run takes, and gone with the window. The
    /// device check's look draws nothing.
    /// `EXP_BANNER_SHOT=<dir>` keeps the pictures.
    #[test]
    fn the_banner_is_on_the_real_screen() {
        let _aware = DpiAware::enter();
        for (name, bar) in [("look", bar("FEED-429", false)), ("hold", bar("FEED-429", true)), ("bare", bar("", false))] {
            let mut window = Window::open(255).unwrap();
            window.put(&bar, None).unwrap();
            // Again: nothing changed, still there.
            window.put(&bar, None).unwrap();
            let picture = on_the_screen(&window);
            if let Some(dir) = std::env::var_os("EXP_BANNER_SHOT") {
                picture.save(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
            }
            let all = (picture.width() * picture.height()) as usize;
            assert!(count(&picture, is_popover) > all / 2, "{name}: the bar's ground is not on the screen");
            assert!(count(&picture, |pixel| pixel[0] > 120 && pixel[1] > 120 && pixel[2] > 120) > 100, "{name}: no words on the bar");
        }
        let mut unseen = Window::open(0).unwrap();
        unseen.put(&bar("FEED-429", true), None).unwrap();
        let picture = on_the_screen(&unseen);
        assert!(count(&picture, is_popover) < (picture.width() * picture.height()) as usize / 2, "the device check's window shows");
    }

    /// A long label ellipsizes inside the room; the hold adds its way out;
    /// a larger scale is a larger bar.
    #[test]
    fn the_bar_fits_its_room_and_scale() {
        let short = draw(&bar("EXP-1", false), 1., 1000.).unwrap();
        assert_eq!(short.height, 50);
        assert!(draw(&bar("EXP-1", true), 1., 1000.).unwrap().width > short.width);
        let long = "Razer Synapse: Basilisk V3 Pro mappings (retry)".repeat(6);
        assert!(draw(&bar(&long, true), 1., 992.).unwrap().width <= 992);
        let scaled = draw(&bar("EXP-1", false), 1.25, 1000.).unwrap();
        assert!(scaled.height > short.height && scaled.width > short.width);
    }

    /// A display that is not there fails with its reason, and only that one:
    /// the primary still works in the same window.
    #[test]
    fn a_display_that_is_gone_says_so() {
        let _aware = DpiAware::enter();
        let mut window = Window::open(0).unwrap();
        assert_eq!(window.put(&bar("EXP-1", false), Some(98)), Err("display 99 is not there".to_string()));
        assert_eq!(window.put(&bar("EXP-1", false), None), Ok(()));
    }

    /// What Windows says is in the reason, code included.
    #[test]
    fn a_failure_names_the_windows_error() {
        let mut gone = Window::open(0).unwrap();
        // SAFETY: our window; `gone` keeps its dead handle.
        unsafe { DestroyWindow(gone.hwnd) };
        let reason = gone.put(&bar("", false), None).unwrap_err();
        assert!(reason.contains(" failed: ") && reason.contains("(os error "), "{reason}");
    }

    #[test]
    fn the_device_check_finds_the_banner_possible() {
        assert_eq!(blocked(), None);
    }
}
