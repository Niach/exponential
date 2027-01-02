//! VAPP-91: the media loader. `Image`, `Avatar` and `Video` posters load
//! through the host's [`crate::host::HostPlugin::media_request`]: the
//! absolute url plus the headers its media rules add (auth for
//! `/api/attachments`, …), fetched by this crate — gpui's own `img(url)`
//! goes through the app's `http_client`, which is a `NullHttpClient` unless
//! the app installs one, and it cannot carry per-request headers.
//!
//! VAPP-103: every src passes the media policy (`catalog/host.json` media:
//! schemes, hosts, VAPP-107's private-host rule with its `allow_private`
//! opt-ins; no local file unless the host lists `file`), and so does
//! every redirect hop (the HOST's policy, never an https→http downgrade,
//! the hop's headers = the rules matching the NEW url). Every image load
//! keeps the media limits: connect and each read within
//! `MEDIA_TIMEOUT_MS`, the body (Content-Length up front, then as it
//! streams) within `MEDIA_MAX_BYTES`, width × height × frames within
//! `MEDIA_MAX_PIXELS` BEFORE any decode (an SVG at gpui's 2× raster, an
//! unreadable raster refused). Video / AudioPlayer hand-offs stream to a
//! file with no byte cap (`catalog/host.json`: the byte limits are images').
//!
//! VAPP-271: an `app-file:<fileId>` src (`catalog/host.json` media.appFile)
//! is no URL: it reads the host's [`crate::host::HostPlugin::app_files`]
//! (off the main thread, under the same image limits and the same asset
//! cache); a host without app files, a bad id or a missing file loads
//! nothing (the fallback paints).

use std::sync::Arc;

use eui_core::host::{app_file_id, media_image_within_limits, APP_FILE_SCHEME, media_request, media_within_limits, MediaOptions, MediaRequest, MEDIA_MAX_BYTES, MEDIA_MAX_PIXELS};
#[cfg(feature = "net")]
use eui_core::host::MEDIA_TIMEOUT_MS;
use gpui::{App, Asset, Image, ImageCacheError, ImageFormat, ImageSource, RenderImage, SharedString, Window};

use crate::host::{AppFiles, HostPlugin};

/// One media load: the url, the headers (sorted, so the asset key is
/// stable) and the host's media policy as JSON (every redirect hop passes
/// it; empty = the default policy).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct MediaKey {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub policy: String,
    /// VAPP-271: the host's app files an `app-file:` `url` reads from.
    pub app_file: Option<AppFileSource>,
}

/// VAPP-271: the app files a [`MediaKey`] reads. It takes no part in the
/// key's equality or hash: an app file is keyed by its `app-file:<fileId>`
/// url alone (a file id is unique in its store), so a host that answers a
/// fresh reader per frame still hits gpui's asset cache.
#[derive(Clone)]
pub struct AppFileSource(pub Arc<dyn AppFiles>);

impl std::fmt::Debug for AppFileSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppFileSource")
    }
}

impl PartialEq for AppFileSource {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for AppFileSource {}

impl std::hash::Hash for AppFileSource {
    fn hash<H: std::hash::Hasher>(&self, _state: &mut H) {}
}

impl MediaKey {
    /// The key for a request the host's `options` allowed.
    pub fn new(r: &MediaRequest, options: &MediaOptions) -> Self {
        MediaKey { url: r.url.clone(), headers: r.headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), policy: serde_json::to_string(options).unwrap_or_default(), app_file: None }
    }

    /// VAPP-271: the key for an `app-file:<fileId>` src read from `files`
    /// (`None` = not one, or a bad id).
    pub fn app_file(src: &str, files: Arc<dyn AppFiles>) -> Option<Self> {
        let id = app_file_id(src)?;
        Some(MediaKey { url: format!("app-file:{id}"), headers: Vec::new(), policy: String::new(), app_file: Some(AppFileSource(files)) })
    }

    /// The key for a `src` the host reads itself
    /// ([`HostPlugin::media_files`]).
    pub fn host_file(src: &str, files: Arc<dyn AppFiles>) -> Self {
        MediaKey { url: src.to_string(), headers: Vec::new(), policy: HOST_FILE.into(), app_file: Some(AppFileSource(files)) }
    }

    /// The host's media policy this load runs under.
    pub fn options(&self) -> MediaOptions {
        serde_json::from_str(&self.policy).unwrap_or_default()
    }
}

/// The policy of a [`MediaKey::host_file`]: no url is fetched for it, and its
/// key never equals the one of the same `src` loaded over the network.
const HOST_FILE: &str = "host-file";

/// The gpui asset that fetches + decodes a [`MediaKey`] (cached by gpui's
/// asset system per key).
pub enum MediaLoader {}

/// The format of an image by its magic bytes; `None` = not one gpui decodes
/// (SVG is sniffed by an `<svg` / `<?xml` prefix).
pub fn sniff_format(bytes: &[u8]) -> Option<ImageFormat> {
    let starts = |m: &[u8]| bytes.starts_with(m);
    if starts(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if starts(b"\xff\xd8\xff") {
        Some(ImageFormat::Jpeg)
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Some(ImageFormat::Gif)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else if starts(b"BM") {
        Some(ImageFormat::Bmp)
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).to_lowercase();
        let head = head.trim_start();
        (head.starts_with("<svg") || head.starts_with("<?xml")).then_some(ImageFormat::Svg)
    }
}

/// The bytes of a [`MediaKey`] under the media limits (the policy already
/// passed: [`image_source`] builds keys only from allowed requests).
pub fn fetch(key: &MediaKey) -> Result<Vec<u8>, String> {
    let bytes = if let Some(files) = &key.app_file {
        // Any other src is one the host's `media_files` reads.
        let id = match key.url.strip_prefix(APP_FILE_SCHEME).is_some_and(|rest| rest.starts_with(':')) {
            true => app_file_id(&key.url).ok_or_else(|| format!("{}: not an app file", truncate(&key.url)))?,
            false => &key.url,
        };
        let bytes = files.0.read(id).ok_or_else(|| format!("{}: no such app file", truncate(&key.url)))?;
        media_within_limits(bytes.len() as u64, None)?;
        bytes
    } else if key.url.starts_with("data:") {
        let bytes = crate::paint::natives::data_bytes(&key.url).ok_or_else(|| format!("{}: not a data image", truncate(&key.url)))?;
        media_within_limits(bytes.len() as u64, None)?;
        bytes
    } else if key.url.starts_with("file:") {
        read_file(&key.url)?
    } else {
        fetch_http(key)?
    };
    if sniff_format(&bytes) == Some(ImageFormat::Svg) {
        media_within_limits(bytes.len() as u64, None)?;
        let size = crate::picture::svg_size(&bytes, MEDIA_MAX_PIXELS).ok_or("media: image dimensions unreadable")?;
        media_within_limits(bytes.len() as u64, Some(size))?;
    } else {
        media_image_within_limits(&bytes)?;
    }
    Ok(bytes)
}

fn truncate(url: &str) -> &str {
    &url[..url.char_indices().nth(64).map_or(url.len(), |(i, _)| i)]
}

/// A `file:` url the host's media schemes allowed.
fn read_file(url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let path = url::Url::parse(url).ok().and_then(|u| u.to_file_path().ok()).ok_or_else(|| format!("{url}: not a file path"))?;
    let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    media_within_limits(len, None)?;
    let mut out = Vec::new();
    file.take(MEDIA_MAX_BYTES + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

fn fetch_http(key: &MediaKey) -> Result<Vec<u8>, String> {
    let (res, _url) = send(key)?;
    if let Some(len) = res.content_length() {
        media_within_limits(len, None)?;
    }
    read_capped(res)
}

/// The response's body within `MEDIA_MAX_BYTES` (one byte over = refused).
#[cfg(feature = "net")]
fn read_capped(res: reqwest::blocking::Response) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut out = Vec::new();
    res.take(MEDIA_MAX_BYTES + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(not(feature = "net"))]
fn read_capped(_res: Response) -> Result<Vec<u8>, String> {
    Err("http(s) media needs the `net` feature".into())
}

#[cfg(not(feature = "net"))]
struct Response;

#[cfg(not(feature = "net"))]
impl Response {
    fn content_length(&self) -> Option<u64> {
        None
    }
}

/// The next hop of a redirect from `from` to `location` under the host's
/// media `options`: `None` = refused (the policy denies the new url, or it
/// downgrades https to http); else the new url and ITS headers (the rules
/// matching it: a header the old url's rule added never follows to a host
/// it does not cover).
pub fn redirect_hop(from: &str, location: &str, options: &MediaOptions) -> Option<MediaRequest> {
    let next = url::Url::parse(from).ok()?.join(location).ok()?;
    if from.starts_with("https:") && next.scheme() != "https" {
        return None;
    }
    let base = MediaOptions { base_url: None, ..options.clone() };
    media_request(next.as_str(), &base)
}

/// Send a policed GET: redirects followed BY HAND (at most 5), each hop
/// through [`redirect_hop`]; connect and every read within
/// `MEDIA_TIMEOUT_MS` (an idle bound, never the whole body). The final
/// response (2xx) and its url.
#[cfg(feature = "net")]
fn send(key: &MediaKey) -> Result<(reqwest::blocking::Response, String), String> {
    use std::time::Duration;
    let client = crate::transport::http_client()
        .connect_timeout(Duration::from_millis(MEDIA_TIMEOUT_MS))
        .timeout(Duration::from_millis(MEDIA_TIMEOUT_MS))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let options = key.options();
    let mut url = key.url.clone();
    let mut headers = key.headers.clone();
    for _ in 0..=5 {
        let mut req = client.get(&url);
        for (k, v) in &headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let res = req.send().map_err(|e| e.to_string())?;
        let status = res.status();
        if status.is_redirection() {
            let location = res.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).ok_or_else(|| format!("HTTP {} without a Location for {url}", status.as_u16()))?;
            let hop = redirect_hop(&url, location, &options).ok_or_else(|| format!("{url}: a redirect the media policy refuses"))?;
            url = hop.url;
            headers = hop.headers.into_iter().collect();
            continue;
        }
        if !status.is_success() {
            return Err(format!("HTTP {} for {url}", status.as_u16()));
        }
        return Ok((res, url));
    }
    Err(format!("{}: too many redirects", key.url))
}

/// #FEED-323: one byte range of a policed media request (the inline
/// AudioPlayer's reader): `range` = the 206's start and total, `None` = the
/// server answered the whole item (200).
#[cfg(feature = "audio")]
pub struct RangeFetch {
    pub content_type: Option<String>,
    pub range: Option<(u64, Option<u64>)>,
    pub body: Vec<u8>,
}

/// GET `start..=end` of `key` (its headers plus `Range`), redirects
/// re-policed per hop ([`send`]).
#[cfg(feature = "audio")]
pub fn fetch_range(key: &MediaKey, start: u64, end: u64) -> Result<RangeFetch, String> {
    use std::io::Read;
    let mut ranged = key.clone();
    ranged.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("range"));
    ranged.headers.push(("Range".into(), format!("bytes={start}-{end}")));
    let (mut res, _) = send(&ranged)?;
    let content_type = content_type(&res);
    let range = (res.status().as_u16() == 206).then(|| {
        let header = res.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v| v.to_str().ok()).unwrap_or("");
        // `bytes a-b/total` (total `*` = unknown).
        let spec = header.trim().strip_prefix("bytes").unwrap_or("").trim();
        let (span, total) = spec.split_once('/').unwrap_or((spec, "*"));
        let from = span.split('-').next().and_then(|a| a.trim().parse().ok()).unwrap_or(start);
        (from, total.trim().parse().ok())
    });
    let mut body = Vec::new();
    res.read_to_end(&mut body).map_err(|e| e.to_string())?;
    Ok(RangeFetch { content_type, range, body })
}

#[cfg(not(feature = "net"))]
fn send(key: &MediaKey) -> Result<(Response, String), String> {
    Err(format!("{}: http(s) media needs the `net` feature", key.url))
}

/// The `Content-Type` of a response (lowercase, no parameters).
#[cfg(feature = "net")]
fn content_type(res: &reqwest::blocking::Response) -> Option<String> {
    res.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
}

impl Asset for MediaLoader {
    type Source = MediaKey;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(source: Self::Source, cx: &mut App) -> impl std::future::Future<Output = Self::Output> + Send + 'static {
        let svg = cx.svg_renderer();
        async move {
            let err = |e: String| ImageCacheError::Asset(SharedString::from(e));
            let bytes = fetch(&source).map_err(err)?;
            let format = sniff_format(&bytes).ok_or_else(|| err(format!("{}: not an image", source.url)))?;
            // `fetch` read an SVG's size already.
            let bytes = if format == ImageFormat::Svg { Some(bytes) } else { crate::picture::for_gpui(format, bytes, MEDIA_MAX_PIXELS) };
            let bytes = bytes.ok_or_else(|| err(format!("{}: too large or unreadable", truncate(&source.url))))?;
            Image::from_bytes(format, bytes).to_image_data(svg).map_err(|e| err(e.to_string()))
        }
    }
}

thread_local! {
    /// #VAPP-258: the size each block image src decoded at (the media cache
    /// the markdown measurer and painter ask for a size the host does not
    /// know, so measure = paint after the load).
    static LOADED_SIZES: std::cell::RefCell<std::collections::HashMap<String, (f32, f32)>> = Default::default();
}

/// The size `src` decoded at, if a block image of it loaded before.
pub fn loaded_size(src: &str) -> Option<(f32, f32)> {
    LOADED_SIZES.with(|m| m.borrow().get(src).copied())
}

/// Remember the size `src` decoded at (non-positive or non-finite =
/// ignored; bounded). `true` = new to the cache (a re-measure is due).
pub fn remember_size(src: &str, size: (f32, f32)) -> bool {
    let (w, h) = size;
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return false;
    }
    LOADED_SIZES.with(|m| {
        let mut m = m.borrow_mut();
        if m.get(src) == Some(&size) {
            return false;
        }
        if m.len() >= 512 && !m.contains_key(src) {
            m.clear();
        }
        m.insert(src.to_string(), size);
        true
    })
}

/// The source `img()` paints for a media `src` (`None` = nothing to load):
/// the host's media request (policy + header rules), re-checked against its
/// media schemes and hosts (a custom hook cannot widen them), fetched and
/// decoded by [`MediaLoader`] under the media limits.
pub fn image_source(host: &dyn HostPlugin, src: &str) -> Option<ImageSource> {
    image_key(host, src).map(key_source)
}

/// The source `img()` paints for a [`MediaKey`] (gpui's asset cache).
pub fn key_source(key: MediaKey) -> ImageSource {
    ImageSource::Custom(Arc::new(move |window: &mut Window, cx: &mut App| window.use_asset::<MediaLoader>(&key, cx)))
}

/// A `data:` url (any case).
pub fn is_data_url(src: &str) -> bool {
    src.len() >= 5 && src.as_bytes()[..5].eq_ignore_ascii_case(b"data:")
}

// #EXP-2024 (6a): gpui's asset cache keeps every load by its key for the
// app's life, and the sprite atlas every picture painted. A `data:` url is
// its own key, so a live picture fed as one `data:` url a frame (the
// switcher's and the taskbar previews' thumbnails, a pinned space view)
// added an entry and a tile per frame and never let one go. An Image now
// releases the `data:` picture it no longer wants or shows: its asset and
// its atlas tile go once no Image of any view holds it. An http(s) or
// app-file picture stays cached (it is the same picture the next time).

/// A `data:` picture Images hold: its key (to remove the asset), how many
/// holds (an Image's wanted src and its shown picture each count) and the
/// decoded picture (its atlas tile drops with it).
struct DataHold {
    key: MediaKey,
    holds: usize,
    image: Option<Arc<RenderImage>>,
}

thread_local! {
    /// Every held `data:` picture, by its key's hash (gpui paints on one
    /// thread; the hash spares a second copy of a megabyte url).
    static DATA_HOLDS: std::cell::RefCell<std::collections::HashMap<u64, DataHold>> = Default::default();
    /// Pictures no Image holds any more, released at the next paint (a
    /// dropped view has no `App` to release them with).
    static LET_GO: std::cell::RefCell<Vec<DataHold>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn data_id(key: &MediaKey) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    h.finish()
}

fn take_hold(id: u64, key: &MediaKey) {
    DATA_HOLDS.with(|m| m.borrow_mut().entry(id).or_insert_with(|| DataHold { key: key.clone(), holds: 0, image: None }).holds += 1);
}

fn give_hold(id: u64) {
    DATA_HOLDS.with(|m| {
        let mut m = m.borrow_mut();
        let Some(hold) = m.get_mut(&id) else { return };
        hold.holds = hold.holds.saturating_sub(1);
        if hold.holds == 0 {
            if let Some(hold) = m.remove(&id) {
                LET_GO.with(|l| l.borrow_mut().push(hold));
            }
        }
    });
}

fn remember_picture(id: u64, image: &Arc<RenderImage>) {
    DATA_HOLDS.with(|m| {
        if let Some(hold) = m.borrow_mut().get_mut(&id) {
            hold.image = Some(image.clone());
        }
    });
}

/// Release every `data:` picture no Image holds any more: its asset leaves
/// gpui's cache and its tile every window's sprite atlas.
pub fn release_let_go(window: &mut Window, cx: &mut App) {
    let gone = LET_GO.with(|l| std::mem::take(&mut *l.borrow_mut()));
    for hold in gone {
        cx.remove_asset::<MediaLoader>(&hold.key);
        if let Some(image) = hold.image {
            cx.drop_image(image, Some(window));
        }
    }
}

/// How many `data:` pictures Images hold now (tests, diagnostics).
pub fn held_data_pictures() -> usize {
    DATA_HOLDS.with(|m| m.borrow().len())
}

/// One Image's pictures: the `data:` asset its src asks for now and the
/// decoded picture on screen (with the `data:` asset it came from).
#[derive(Default)]
struct HeldImage {
    wants: Option<u64>,
    shows: Option<(Arc<RenderImage>, Option<u64>)>,
}

impl HeldImage {
    fn let_go(self) {
        if let Some(id) = self.wants {
            give_hold(id);
        }
        if let Some(id) = self.shows.and_then(|(_, id)| id) {
            give_hold(id);
        }
    }
}

/// A view's Images' last decoded pictures, by painted id: a new `src`
/// keeps the last picture on screen until its own decode lands, as a
/// browser's `<img>` does (#EDE-65: live thumbnails blanked at every
/// refresh); a `data:` picture an Image no longer wants or shows is let
/// go (#EXP-2024, [`release_let_go`]).
#[derive(Default)]
pub struct HeldImages {
    by_id: std::collections::HashMap<SharedString, HeldImage>,
}

impl HeldImages {
    /// Image `id` paints `key` whose decode is `decoded` (`Some(Err)` = it
    /// failed; `None` = still loading). Answers the held picture to paint
    /// while it loads (`None` = paint `key`'s own, or the placeholder).
    pub fn paint(&mut self, id: &SharedString, key: &MediaKey, decoded: Option<Result<Arc<RenderImage>, ()>>) -> Option<Arc<RenderImage>> {
        let entry = self.by_id.entry(id.clone()).or_default();
        let wants = is_data_url(&key.url).then(|| data_id(key));
        if wants != entry.wants {
            if let Some(id) = wants {
                take_hold(id, key);
            }
            if let Some(old) = std::mem::replace(&mut entry.wants, wants) {
                give_hold(old);
            }
        }
        match decoded {
            Some(Ok(image)) => {
                if let Some(id) = wants {
                    remember_picture(id, &image);
                }
                let same = entry.shows.as_ref().is_some_and(|(_, shown)| *shown == wants);
                if !same {
                    if let Some(id) = wants {
                        take_hold(id, key);
                    }
                }
                if let Some((_, Some(old))) = std::mem::replace(&mut entry.shows, Some((image, wants))) {
                    if !same {
                        give_hold(old);
                    }
                }
                None
            }
            Some(Err(())) => {
                if let Some((_, Some(old))) = entry.shows.take() {
                    give_hold(old);
                }
                None
            }
            None => entry.shows.as_ref().map(|(image, _)| image.clone()),
        }
    }

    /// Image `id` has nothing to load (no src, or one the policy refuses).
    pub fn forget(&mut self, id: &str) {
        if let Some(held) = self.by_id.remove(id) {
            held.let_go();
        }
    }

    /// Keep the Images `keep` answers true for (a node still in the tree).
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        let gone: Vec<SharedString> = self.by_id.keys().filter(|id| !keep(id.as_ref())).cloned().collect();
        for id in gone {
            self.forget(&id);
        }
    }

    /// How many Images hold a picture (tests).
    pub fn len(&self) -> usize {
        self.by_id.values().filter(|h| h.shows.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Drop for HeldImages {
    fn drop(&mut self) {
        for (_, held) in self.by_id.drain() {
            held.let_go();
        }
    }
}

/// The [`MediaLoader`] key for an image `src` (`None` = nothing loads): an
/// `app-file:` src reads the host's app files (VAPP-271: resolved before
/// the media policy; no app files or a bad id = `None`), anything else the
/// host's policed media request.
pub fn image_key(host: &dyn HostPlugin, src: &str) -> Option<MediaKey> {
    if src.strip_prefix(APP_FILE_SCHEME).is_some_and(|rest| rest.starts_with(':')) {
        if !host.media_allowed(src) {
            return None;
        }
        return MediaKey::app_file(src, host.app_files()?);
    }
    if let Some(files) = host.media_files(src) {
        return Some(MediaKey::host_file(src, files));
    }
    let req = allowed_request(host, src)?;
    Some(MediaKey::new(&req, &host.media_options()))
}

/// #EXP-1947 (`fixtures/image-actions.json` copy rule): the src a copy
/// fetches: the thumbnail width parameter `w` dropped from the query (the
/// ORIGINAL picture, never a thumbnail), any other parameter and the
/// fragment kept; a `data:` url as it is.
pub fn original_src(src: &str) -> String {
    if is_data_url(src) {
        return src.to_string();
    }
    let (head, fragment) = src.split_at(src.find('#').unwrap_or(src.len()));
    let Some(q) = head.find('?') else { return src.to_string() };
    let kept: Vec<&str> = head[q + 1..].split('&').filter(|p| !p.is_empty() && *p != "w" && !p.starts_with("w=")).collect();
    let mut out = head[..q].to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    out.push_str(fragment);
    out
}

/// The host's request for `src` when the media policy allows it.
pub fn allowed_request(host: &dyn HostPlugin, src: &str) -> Option<MediaRequest> {
    if src.is_empty() {
        return None;
    }
    let req = host.media_request(src)?;
    let options = host.media_options();
    let recheck = MediaOptions { schemes: options.schemes, hosts: options.hosts, allow_private: options.allow_private, ..Default::default() };
    media_request(&req.url, &recheck).map(|_| req)
}

// VAPP-103: Video / AudioPlayer playback. gpui has no audio or video
// pipeline (and none is in the lockfile), so a press hands the policed
// source to the system player: the honest desktop equivalent of the
// platform player the other renderers open inline.

/// How a policed Video / AudioPlayer src reaches the system player (Swift's
/// `MediaLoader.Playback`: stream unless the request carries headers or is
/// a `data:` url).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handoff {
    /// An http(s) url without headers: opened through
    /// [`HostPlugin::open_url`] (the URL policy, then the opener).
    Open(String),
    /// A `file:` src the host's media schemes list, with an audio/video
    /// extension: its path, opened through [`HostPlugin::open_media_file`]
    /// only when it is a regular file (never a directory or a bundle).
    File(std::path::PathBuf),
    /// Headers (auth) or a `data:` url: fetched under the media limits into
    /// a temporary file ([`fetch_to_file`]) that
    /// [`HostPlugin::open_media_file`] opens.
    Fetch(MediaKey),
}

/// The hand-off for a media `src`; `None` = no src or the media policy
/// DENIES it (nothing loads, the play control stays inert).
pub fn handoff(host: &dyn HostPlugin, src: &str) -> Option<Handoff> {
    let req = allowed_request(host, src)?;
    let scheme = req.url.split(':').next().unwrap_or("").to_ascii_lowercase();
    let key = || MediaKey::new(&req, &host.media_options());
    match scheme.as_str() {
        "file" => url::Url::parse(&req.url).ok()?.to_file_path().ok().filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(media_extension)).map(Handoff::File),
        "data" => Some(Handoff::Fetch(key())),
        "http" | "https" if req.headers.is_empty() => Some(Handoff::Open(req.url.clone())),
        "http" | "https" => Some(Handoff::Fetch(key())),
        _ => None,
    }
}

/// VAPP-103 rfix: the extensions a hand-off file may carry (the system
/// opener picks the app by it: never `.exe`, `.command` or `.app`).
const MEDIA_EXTENSIONS: &[&str] = &["mp4", "m4v", "mov", "webm", "ogv", "mp3", "m4a", "aac", "wav", "ogg", "oga", "opus", "flac"];

/// An audio/video extension (any case) of [`MEDIA_EXTENSIONS`].
pub fn media_extension(ext: &str) -> bool {
    MEDIA_EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext))
}

/// A `data:` url's MIME type and bytes (any type; the byte cap applies).
fn data_payload(url: &str) -> Result<(Vec<u8>, Option<String>), String> {
    let rest = url.strip_prefix("data:").ok_or("not a data url")?;
    let (meta, data) = rest.split_once(',').ok_or("data url without a comma")?;
    if meta.ends_with(";base64") && (data.len() as u64 / 4) * 3 > MEDIA_MAX_BYTES {
        return Err(format!("data url over {MEDIA_MAX_BYTES} bytes"));
    }
    let mime = meta.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let bytes = if meta.ends_with(";base64") { crate::paint::natives::base64_decode(data).ok_or("bad base64")? } else { crate::paint::natives::percent_decode(data) };
    Ok((bytes, (!mime.is_empty()).then_some(mime)))
}

/// The file extension the system opener needs: a known audio/video MIME
/// type's, else the url path's when it is an audio/video one
/// ([`MEDIA_EXTENSIONS`]), else `fallback` (itself one, else `mp4`).
fn extension(mime: Option<&str>, url: &str, fallback: &str) -> String {
    let by_mime = match mime.unwrap_or("") {
        "video/mp4" => Some("mp4"),
        "video/quicktime" => Some("mov"),
        "video/webm" => Some("webm"),
        "video/ogg" => Some("ogv"),
        "audio/mpeg" | "audio/mp3" => Some("mp3"),
        "audio/mp4" | "audio/x-m4a" | "audio/aac" => Some("m4a"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some("wav"),
        "audio/ogg" => Some("ogg"),
        "audio/webm" => Some("webm"),
        "audio/flac" | "audio/x-flac" => Some("flac"),
        _ => None,
    };
    if let Some(ext) = by_mime {
        return ext.to_string();
    }
    if !url.starts_with("data:") {
        let path = url.split(['?', '#']).next().unwrap_or("");
        let last = path.rsplit('/').next().unwrap_or("");
        if let Some((_, ext)) = last.rsplit_once('.') {
            if media_extension(ext) {
                return ext.to_ascii_lowercase();
            }
        }
    }
    if media_extension(fallback) { fallback.to_ascii_lowercase() } else { "mp4".to_string() }
}

/// Fetch a policed request into a fresh temporary file named with the
/// media's extension (`fallback` when neither the type nor the url names an
/// audio/video one). A `data:` url decodes within `MEDIA_MAX_BYTES`; an
/// http(s) body STREAMS to the file in chunks with no byte cap (the byte
/// limits are images'), every hop policed, connect and each read within
/// `MEDIA_TIMEOUT_MS`.
pub fn fetch_to_file(key: &MediaKey, fallback: &str) -> Result<std::path::PathBuf, String> {
    if key.url.starts_with("data:") {
        let (bytes, mime) = data_payload(&key.url)?;
        media_within_limits(bytes.len() as u64, None)?;
        let path = temp_media_path(mime.as_deref(), &key.url, fallback)?;
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
        return Ok(path);
    }
    stream_to_file(key, fallback)
}

/// A fresh path in the media temp dir with the media's extension.
fn temp_media_path(mime: Option<&str>, url: &str, fallback: &str) -> Result<std::path::PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join("exponential-ui-media");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let name = format!("{}-{nanos}-{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed), extension(mime, url, fallback));
    Ok(dir.join(name))
}

#[cfg(feature = "net")]
fn stream_to_file(key: &MediaKey, fallback: &str) -> Result<std::path::PathBuf, String> {
    use std::io::{Read, Write};
    let (mut res, url) = send(key)?;
    let path = temp_media_path(content_type(&res).as_deref(), &url, fallback)?;
    let result = (|| {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = res.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        file.flush().map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => Ok(path),
        Err(e) => {
            std::fs::remove_file(&path).ok();
            Err(e)
        }
    }
}

#[cfg(not(feature = "net"))]
fn stream_to_file(key: &MediaKey, _fallback: &str) -> Result<std::path::PathBuf, String> {
    Err(format!("{}: http(s) media needs the `net` feature", key.url))
}

/// #FEED-323: where an inline AudioPlayer reads a policed `src` (`None` =
/// denied, or a `data:` url that does not decode): http(s) in ranges with
/// the request's headers, `data:` from its bytes, a host-allowed `file:`.
#[cfg(feature = "audio")]
pub fn audio_source(host: &dyn HostPlugin, src: &str) -> Option<crate::audio::Source> {
    use crate::audio::Source;
    if let Some(files) = host.media_files(src) {
        return Some(Source::Host(AppFileSource(files), src.to_string()));
    }
    match handoff(host, src)? {
        Handoff::Open(url) => {
            let req = allowed_request(host, &url)?;
            Some(Source::Http(MediaKey::new(&req, &host.media_options())))
        }
        Handoff::Fetch(key) if key.url.starts_with("data:") => {
            let (bytes, mime) = data_payload(&key.url).map_err(|e| tracing::warn!("AudioPlayer: {e}")).ok()?;
            Some(Source::Bytes(Arc::new(bytes), mime))
        }
        Handoff::Fetch(key) => Some(Source::Http(key)),
        Handoff::File(path) => std::fs::metadata(&path).is_ok_and(|m| m.is_file()).then_some(Source::File(path)),
    }
}

/// A Video / AudioPlayer press: hand `src` to the system player through
/// [`handoff`] (a denied src does nothing). A fetch runs on the background
/// executor; its file then goes to [`HostPlugin::open_media_file`].
/// `fallback` = the extension when the media names none (`mp4`, `m4a`).
pub fn play(host: std::rc::Rc<dyn HostPlugin>, src: &str, fallback: &'static str, cx: &mut App) {
    // What the host reads itself never becomes a temporary file.
    if host.media_files(src).is_some() {
        return;
    }
    match handoff(host.as_ref(), src) {
        None => {}
        Some(Handoff::Open(url)) => host.open_url(&url, cx),
        // A regular file only (a directory or a bundle is never opened).
        Some(Handoff::File(path)) => {
            if std::fs::metadata(&path).is_ok_and(|m| m.is_file()) {
                host.open_media_file(&path, cx)
            }
        }
        Some(Handoff::Fetch(key)) => {
            let fetch = cx.background_executor().spawn(async move { fetch_to_file(&key, fallback) });
            cx.spawn(async move |cx| {
                if let Ok(path) = fetch.await {
                    let _ = cx.update(|cx| host.open_media_file(&path, cx));
                }
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(shade: u8) -> Arc<RenderImage> {
        Arc::new(RenderImage::new([image::Frame::new(image::RgbaImage::from_pixel(2, 2, image::Rgba([shade, 0, 0, 255])))]))
    }

    fn data(n: u32) -> MediaKey {
        MediaKey { url: format!("data:image/bmp;base64,{n}"), ..Default::default() }
    }

    fn let_go() -> Vec<String> {
        LET_GO.with(|l| l.borrow_mut().drain(..).map(|h| h.key.url).collect())
    }

    /// #EDE-65: a changed `src` keeps the last picture until its own lands.
    /// #EXP-2024 (6a): the `data:` picture it moves off is let go.
    #[test]
    fn an_image_holds_its_last_picture_while_the_next_loads_then_lets_it_go() {
        let (id, mut held) = (SharedString::from("thumb"), HeldImages::default());
        assert!(held.paint(&id, &data(1), None).is_none(), "nothing yet: the placeholder");
        let first = picture(1);
        assert!(held.paint(&id, &data(1), Some(Ok(first.clone()))).is_none(), "decoded: paint it");
        assert!(held.paint(&id, &data(1), Some(Ok(first.clone()))).is_none(), "painted again: nothing moves");
        assert_eq!(held_data_pictures(), 1);
        assert!(Arc::ptr_eq(&held.paint(&id, &data(2), None).unwrap(), &first), "the next one loading: the first stays");
        assert_eq!((held_data_pictures(), let_go().len()), (2, 0), "the shown one and the wanted one");
        let second = picture(2);
        assert!(held.paint(&id, &data(2), Some(Ok(second.clone()))).is_none());
        assert!(Arc::ptr_eq(&held.paint(&id, &data(2), None).unwrap(), &second));
        assert_eq!((held_data_pictures(), let_go()), (1, vec![data(1).url]), "the first is let go, once");
        // A src that moves on before its decode lands: the never-shown one goes too.
        assert!(Arc::ptr_eq(&held.paint(&id, &data(3), None).unwrap(), &second));
        assert!(Arc::ptr_eq(&held.paint(&id, &data(4), None).unwrap(), &second));
        assert_eq!(let_go(), vec![data(3).url]);
        assert!(held.paint(&id, &data(4), Some(Err(()))).is_none() && held.is_empty(), "a failed one drops the held picture");
        assert_eq!(let_go(), vec![data(2).url]);
        held.forget(&id);
        assert_eq!((held_data_pictures(), let_go()), (0, vec![data(4).url]));
    }

    /// #EXP-2024 (6a): one `data:` picture two Images show stays until both
    /// let go; an http picture is never counted (it stays cached); a dropped
    /// view lets go of everything it held.
    #[test]
    fn a_shared_data_picture_stays_until_its_last_image_lets_go() {
        let (a, b) = (SharedString::from("a"), SharedString::from("b"));
        let mut one = HeldImages::default();
        let mut two = HeldImages::default();
        let shared = picture(7);
        one.paint(&a, &data(7), Some(Ok(shared.clone())));
        two.paint(&b, &data(7), Some(Ok(shared.clone())));
        assert_eq!(held_data_pictures(), 1);
        one.forget(&a);
        assert!(let_go().is_empty(), "the other view still shows it");
        drop(two);
        assert_eq!(let_go(), vec![data(7).url], "the dropped view's picture goes at the next paint");
        let http = MediaKey { url: "https://example.com/a.png".into(), ..Default::default() };
        let mut three = HeldImages::default();
        three.paint(&a, &http, Some(Ok(picture(1))));
        three.paint(&a, &data(8), Some(Ok(picture(2))));
        three.paint(&a, &http, Some(Ok(picture(1))));
        assert_eq!(let_go(), vec![data(8).url], "only the data: picture is released");
        three.retain(|_| false);
        assert!(three.is_empty() && let_go().is_empty() && held_data_pictures() == 0);
    }

    #[test]
    fn formats_sniff_from_magic_bytes() {
        assert_eq!(sniff_format(b"\x89PNG\r\n\x1a\nrest"), Some(ImageFormat::Png));
        assert_eq!(sniff_format(b"\xff\xd8\xff\xe0"), Some(ImageFormat::Jpeg));
        assert_eq!(sniff_format(b"RIFF\0\0\0\0WEBPVP8 "), Some(ImageFormat::Webp));
        assert_eq!(sniff_format(b"  <svg xmlns=\"\"/>"), Some(ImageFormat::Svg));
        assert_eq!(sniff_format(b"{\"json\": true}"), None);
    }

    struct Plain;
    impl HostPlugin for Plain {}
    struct Files;
    impl HostPlugin for Files {
        fn media_options(&self) -> MediaOptions {
            MediaOptions { schemes: Some(vec!["file".into()]), ..Default::default() }
        }
    }
    struct Widening;
    impl HostPlugin for Widening {
        fn media_request(&self, _src: &str) -> Option<MediaRequest> {
            Some(MediaRequest { url: "file:///etc/passwd".into(), headers: Default::default() })
        }
    }

    /// A src the host reads itself: its bytes come from the host alone, its
    /// key is not the one of the same src over the network, and it is never
    /// handed to another program.
    #[test]
    fn a_src_the_host_reads_never_touches_the_network() {
        struct Encrypted;
        impl HostPlugin for Encrypted {
            fn media_files(&self, src: &str) -> Option<Arc<dyn AppFiles>> {
                let src = src.strip_prefix("/api/attachments/")?.to_string();
                Some(Arc::new(move |read: &str| (read == "/api/attachments/a-1" && src == "a-1").then(|| b"\x89PNG".to_vec())))
            }
        }
        let key = image_key(&Encrypted, "/api/attachments/a-1").unwrap();
        assert_eq!(fetch(&key).unwrap(), b"\x89PNG");
        assert_ne!(key, MediaKey { url: key.url.clone(), ..Default::default() });
        assert!(fetch(&image_key(&Encrypted, "/api/attachments/a-2").unwrap()).is_err());
        assert!(image_key(&Encrypted, "file:///etc/passwd").is_none(), "any other src passes the policy");
        #[cfg(feature = "audio")]
        assert!(matches!(audio_source(&Encrypted, "/api/attachments/a-1"), Some(crate::audio::Source::Host(..))));
    }

    #[test]
    fn every_src_passes_the_media_policy() {
        assert!(allowed_request(&Plain, "file:///etc/passwd").is_none());
        assert!(allowed_request(&Plain, "/etc/passwd").is_none());
        assert!(allowed_request(&Plain, "javascript:alert(1)").is_none());
        assert!(allowed_request(&Plain, "https://exponential.at/a.png").is_some());
        assert!(allowed_request(&Plain, "data:image/png;base64,iVBORw0KGgo=").is_some());
        assert!(allowed_request(&Files, "file:///tmp/a.png").is_some());
        assert!(allowed_request(&Widening, "https://x.test/a.png").is_none());
    }

    /// VAPP-271: a host whose app files hold one tiny PNG (`blob-1`).
    const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";
    struct Blobs;
    impl HostPlugin for Blobs {
        fn app_files(&self) -> Option<Arc<dyn AppFiles>> {
            Some(Arc::new(|id: &str| (id == "blob-1").then(|| TINY_PNG.to_vec())))
        }
    }

    #[test]
    fn an_app_file_src_reads_the_hosts_app_files_under_the_image_limits() {
        let key = image_key(&Blobs, "app-file:blob-1").expect("an app file loads");
        assert_eq!(key.url, "app-file:blob-1");
        let bytes = fetch(&key).unwrap();
        assert_eq!(sniff_format(&bytes), Some(ImageFormat::Png));
        assert!(image_source(&Blobs, "app-file:blob-1").is_some());
        // The same src = the same asset key (gpui's cache), whatever reader answers.
        assert_eq!(image_key(&Blobs, "app-file:blob-1"), Some(key));
        // A missing file fails the load: the fallback paints.
        let missing = image_key(&Blobs, "app-file:gone").unwrap();
        assert!(fetch(&missing).unwrap_err().contains("no such app file"));
        // Over the pixel cap = refused before decoding, like any image.
        struct Huge;
        impl HostPlugin for Huge {
            fn app_files(&self) -> Option<Arc<dyn AppFiles>> {
                Some(Arc::new(|_: &str| {
                    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
                    png.extend_from_slice(&40_000u32.to_be_bytes());
                    png.extend_from_slice(&30_000u32.to_be_bytes());
                    Some(png)
                }))
            }
        }
        assert!(fetch(&image_key(&Huge, "app-file:a").unwrap()).unwrap_err().contains("40000×30000"));
    }

    #[test]
    fn an_app_file_src_without_app_files_or_with_a_bad_id_loads_nothing() {
        assert!(image_key(&Plain, "app-file:blob-1").is_none(), "no app files = unresolved");
        assert!(image_source(&Plain, "app-file:blob-1").is_none());
        for bad in ["app-file:", "app-file:a/b", "app-file:a?x=1", "App-File:a"] {
            assert!(image_key(&Blobs, bad).is_none(), "{bad}");
        }
        struct Denying;
        impl HostPlugin for Denying {
            fn media_allowed(&self, _src: &str) -> bool {
                false
            }
            fn app_files(&self) -> Option<Arc<dyn AppFiles>> {
                Blobs.app_files()
            }
        }
        assert!(image_key(&Denying, "app-file:blob-1").is_none(), "the host's deny-only narrowing holds");
    }

    #[test]
    fn a_header_over_the_pixel_cap_is_refused_before_decoding() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&40_000u32.to_be_bytes());
        png.extend_from_slice(&30_000u32.to_be_bytes());
        let b64 = crate::paint::natives::base64_encode(&png);
        let err = fetch(&MediaKey { url: format!("data:image/png;base64,{b64}"), headers: vec![], ..Default::default() }).unwrap_err();
        assert!(err.contains("40000×30000"), "{err}");
    }

    #[test]
    fn a_file_over_the_byte_cap_is_refused_unread() {
        let dir = std::env::temp_dir().join(format!("xui-media-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.bin");
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(MEDIA_MAX_BYTES + 1).unwrap();
        let url = url::Url::from_file_path(&path).unwrap().to_string();
        let err = fetch(&MediaKey { url, headers: vec![], ..Default::default() }).unwrap_err();
        assert!(err.contains("bytes"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    // VAPP-103: Video / AudioPlayer hand-off.

    struct Signing;
    impl HostPlugin for Signing {
        fn media_options(&self) -> MediaOptions {
            let headers = [("Authorization".to_string(), "Bearer t0k".to_string())].into_iter().collect();
            MediaOptions { rules: Some(vec![eui_core::host::MediaRule { prefix: "https://files.example/".into(), headers }]), ..Default::default() }
        }
    }

    /// Records what reaches the system player.
    #[derive(Default, Clone)]
    struct Opener(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
    impl HostPlugin for Opener {
        fn open_url(&self, url: &str, _cx: &mut App) {
            self.0.borrow_mut().push(format!("url {url}"));
        }
        fn open_media_file(&self, path: &std::path::Path, _cx: &mut App) {
            self.0.borrow_mut().push(format!("file {}", path.display()));
        }
    }

    #[test]
    fn a_src_streams_unless_it_carries_headers_or_data() {
        assert_eq!(handoff(&Plain, "https://cdn.example/a.mp4"), Some(Handoff::Open("https://cdn.example/a.mp4".into())));
        let Some(Handoff::Fetch(key)) = handoff(&Signing, "https://files.example/a.mp4") else { panic!("a signed src fetches") };
        assert_eq!(key.headers, vec![("Authorization".to_string(), "Bearer t0k".to_string())]);
        assert!(matches!(handoff(&Plain, "data:audio/wav;base64,UklGRg=="), Some(Handoff::Fetch(_))));
        assert_eq!(handoff(&Files, "file:///tmp/a.mp3"), Some(Handoff::File("/tmp/a.mp3".into())));
        // Denied: nothing loads, nothing opens.
        for src in ["", "file:///tmp/a.mp3", "/a.mp4", "javascript:alert(1)", "ftp://x.example/a.mp4"] {
            assert_eq!(handoff(&Plain, src), None, "{src}");
        }
        assert_eq!(handoff(&Widening, "https://x.test/a.mp4"), None);
    }

    #[test]
    fn a_fetched_src_lands_in_a_file_named_for_its_type() {
        let path = fetch_to_file(&MediaKey { url: "data:audio/wav;base64,UklGRg==".into(), headers: vec![], ..Default::default() }, "m4a").unwrap();
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("wav"));
        assert_eq!(std::fs::read(&path).unwrap(), b"RIFF");
        std::fs::remove_file(&path).ok();
        assert_eq!(extension(None, "https://x.example/clip.MOV?sig=1", "mp4"), "mov");
        assert_eq!(extension(Some("application/octet-stream"), "https://x.example/api/attachments/7", "m4a"), "m4a");
        // Over the byte cap: refused before decoding, no file.
        let big = format!("data:video/mp4;base64,{}", "A".repeat((MEDIA_MAX_BYTES / 3 * 4 + 8) as usize));
        assert!(fetch_to_file(&MediaKey { url: big, headers: vec![], ..Default::default() }, "mp4").unwrap_err().contains("bytes"));
    }

    /// VAPP-103 rfix: a hand-off file carries an audio/video extension only
    /// (the system opener picks the app by it), a `file:` src too, and a
    /// directory or bundle is never opened.
    #[test]
    fn hand_off_files_carry_media_extensions_only() {
        assert_eq!(extension(None, "https://x.example/evil.exe", "mp4"), "mp4");
        assert_eq!(extension(None, "https://x.example/run.command?x=1", "m4a"), "m4a");
        assert_eq!(extension(None, "https://x.example/Tool.app", "app"), "mp4", "a fallback outside the list is mp4");
        assert_eq!(extension(Some("application/x-msdownload"), "https://x.example/a.exe", "mp4"), "mp4");
        assert_eq!(extension(Some("audio/flac"), "https://x.example/a.exe", "mp4"), "flac");
        for src in ["file:///tmp/evil.exe", "file:///tmp/run.command", "file:///Applications/Tool.app", "file:///tmp/noext"] {
            assert_eq!(handoff(&Files, src), None, "{src}");
        }
        assert_eq!(handoff(&Files, "file:///tmp/A.MP4"), Some(Handoff::File("/tmp/A.MP4".into())));
    }

    #[gpui::test]
    fn a_directory_named_like_media_is_never_opened(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("xui-bundle-{}.mp4", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        struct FilesOpener(Opener);
        impl HostPlugin for FilesOpener {
            fn media_options(&self) -> MediaOptions {
                Files.media_options()
            }
            fn open_media_file(&self, path: &std::path::Path, cx: &mut App) {
                self.0.open_media_file(path, cx)
            }
        }
        let opener = Opener::default();
        let host: std::rc::Rc<dyn HostPlugin> = std::rc::Rc::new(FilesOpener(opener.clone()));
        let file = std::env::temp_dir().join(format!("xui-clip-{}.mp4", std::process::id()));
        std::fs::write(&file, b"clip").unwrap();
        let (dir_url, file_url) = (url::Url::from_directory_path(&dir).unwrap().to_string(), url::Url::from_file_path(&file).unwrap().to_string());
        cx.update(|cx| {
            play(host.clone(), dir_url.trim_end_matches('/'), "mp4", cx);
            play(host.clone(), &file_url, "mp4", cx);
        });
        assert_eq!(opener.0.borrow().clone(), vec![format!("file {}", file.display())]);
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_file(&file).ok();
    }

    /// Redirects re-check the HOST's policy, never downgrade, and carry only
    /// the headers the rules give the NEW url.
    #[test]
    fn redirect_hops_pass_the_hosts_policy() {
        let rules = vec![eui_core::host::MediaRule { prefix: "https://files.example/".into(), headers: [("x-api-key".to_string(), "k".to_string())].into_iter().collect() }];
        let options = MediaOptions { hosts: Some(vec!["files.example".into(), "*.cdn.example".into()]), rules: Some(rules), ..Default::default() };
        let same = redirect_hop("https://files.example/a", "/b", &options).unwrap();
        assert_eq!((same.url.as_str(), same.headers.get("x-api-key").map(String::as_str)), ("https://files.example/b", Some("k")));
        let cdn = redirect_hop("https://files.example/a", "https://eu.cdn.example/a", &options).unwrap();
        assert!(cdn.headers.is_empty(), "the rule header stays with its prefix: {:?}", cdn.headers);
        assert!(redirect_hop("https://files.example/a", "https://evil.example/a", &options).is_none(), "the hosts allowlist holds on every hop");
        assert!(redirect_hop("https://files.example/a", "http://files.example/a", &options).is_none(), "no https→http downgrade");
        assert!(redirect_hop("https://files.example/a", "file:///etc/passwd", &options).is_none());
    }

    /// An SVG's size meets the pixel cap at gpui's 2× raster; animated
    /// frames multiply; an unreadable raster is refused.
    #[test]
    fn svg_and_animated_images_meet_the_pixel_cap() {
        let data = |mime: &str, body: &[u8]| MediaKey { url: format!("data:{mime};base64,{}", crate::paint::natives::base64_encode(body)), ..Default::default() };
        assert!(fetch(&data("image/svg+xml", br#"<svg xmlns="http://www.w3.org/2000/svg" width="20000" height="20000"/>"#)).unwrap_err().contains("pixels"));
        assert!(fetch(&data("image/svg+xml", br#"<?xml version="1.0"?><!-- <svg width="1" height="1"> --><svg xmlns="http://www.w3.org/2000/svg" width="5000" height="5000"/>"#)).unwrap_err().contains("10000×10000"), "2x raster");
        assert!(fetch(&data("image/svg+xml", br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"/>"#)).is_ok());
        assert!(fetch(&data("image/png", b"\x89PNG\r\n\x1a\n\0\0")).unwrap_err().contains("unreadable"));
    }

    /// A tiny HTTP server: `routes` = (path, status, extra headers, body).
    #[cfg(feature = "net")]
    fn serve(routes: Vec<(&'static str, u16, Vec<(&'static str, String)>, Vec<u8>)>) -> String {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).ok();
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                }
                let mut stream = stream;
                match routes.iter().find(|r| r.0 == path) {
                    Some((_, status, headers, body)) => {
                        let mut head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                        for (k, v) in headers {
                            head.push_str(&format!("{k}: {v}\r\n"));
                        }
                        head.push_str("\r\n");
                        stream.write_all(head.as_bytes()).ok();
                        stream.write_all(body).ok();
                    }
                    None => {
                        stream.write_all(b"HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok();
                    }
                }
            }
        });
        base
    }

    /// VAPP-103 rfix: a Video / AudioPlayer fetch streams past the 20 MB
    /// image cap into its file; a redirect to a host the policy refuses
    /// fails the load.
    #[cfg(feature = "net")]
    #[test]
    fn a_media_hand_off_streams_past_the_image_byte_cap() {
        let big = vec![7u8; (MEDIA_MAX_BYTES + 1024) as usize];
        let base = serve(vec![
            ("/clip", 200, vec![("Content-Type", "video/mp4".to_string())], big.clone()),
            ("/moved", 302, vec![("Location", "http://localhost:1/clip".to_string())], vec![]),
        ]);
        // VAPP-107: the loopback test server is a private host; `hosts` alone does not opt it in.
        let options = MediaOptions { hosts: Some(vec!["127.0.0.1".into()]), allow_private: Some(vec!["127.0.0.1".into()]), ..Default::default() };
        let key = |path: &str| MediaKey::new(&media_request(&format!("{base}{path}"), &options).unwrap(), &options);
        let path = fetch_to_file(&key("/clip"), "mp4").unwrap();
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("mp4"));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), big.len() as u64);
        std::fs::remove_file(&path).ok();
        assert!(fetch(&key("/clip")).unwrap_err().contains("bytes"), "an image keeps the byte cap");
        assert!(fetch_to_file(&key("/moved"), "mp4").unwrap_err().contains("redirect"), "localhost is not in the hosts list");
    }

    #[gpui::test]
    fn a_press_hands_only_a_policed_src_to_the_system_player(cx: &mut gpui::TestAppContext) {
        let opener = Opener::default();
        let host: std::rc::Rc<dyn HostPlugin> = std::rc::Rc::new(opener.clone());
        cx.update(|cx| {
            play(host.clone(), "https://cdn.example/a.mp4", "mp4", cx);
            play(host.clone(), "javascript:alert(1)", "mp4", cx);
            play(host.clone(), "file:///etc/passwd", "mp4", cx);
            play(host.clone(), "data:audio/wav;base64,UklGRg==", "m4a", cx);
        });
        cx.run_until_parked();
        let log = opener.0.borrow().clone();
        assert_eq!(log.len(), 2, "{log:?}");
        assert_eq!(log[0], "url https://cdn.example/a.mp4");
        assert!(log[1].starts_with("file ") && log[1].ends_with(".wav"), "{log:?}");
        std::fs::remove_file(log[1].trim_start_matches("file ")).ok();
    }

    /// #VAPP-258: the decoded-size cache a markdown re-measure asks.
    #[test]
    fn loaded_sizes_are_remembered_once() {
        let src = "https://x.example/vapp258-loaded.png";
        assert_eq!(loaded_size(src), None);
        assert!(!remember_size(src, (0.0, 10.0)), "an invalid size is ignored");
        assert!(remember_size(src, (400.0, 100.0)));
        assert!(!remember_size(src, (400.0, 100.0)), "the same size again: no re-measure");
        assert_eq!(loaded_size(src), Some((400.0, 100.0)));
    }
}
