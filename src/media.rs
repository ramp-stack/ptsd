#![allow(clippy::large_enum_variant)]
use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures::channel::oneshot;
use image::{ImageBuffer, Rgba, ColorType};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use ::media::Image;
use prism::Context;
use prism::air::{Contract, Metadata, Id, Name, Instance};
use prism::events::Event;
use serde::{Serialize, Serializer, Deserialize, Deserializer};

use std::sync::{Arc, Mutex, Weak};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;

use crate::task::Task;

type JpegData = (Arc<[u8]>, (u32, u32));

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrubPhase {Start, Move, End}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaybackAction {Toggle, Scrub(f32, ScrubPhase)}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaybackBadge {Loading, Unplayable, Play, None}

/// A shared, local review of one immutable media source. Approval is a contiguous
/// prefix of complete frames; a renderer must never play beyond that prefix.
#[derive(Clone, Debug)]
pub struct MediaProgress {
    state: Arc<Mutex<MediaProgressState>>,
    observed: u64,
}

#[derive(Clone, Debug, Default)]
pub struct MediaProgressSnapshot {
    pub source: Option<Arc<::media::Video>>,
    pub approved: Duration,
    pub complete: bool,
    pub flagged: bool,
    pub failed: bool,
}

#[derive(Debug, Default)]
struct MediaProgressState {
    snapshot: MediaProgressSnapshot,
    revision: u64,
    waiters: Vec<Weak<MediaProgressWaiter>>,
}
#[derive(Debug)]
struct MediaProgressWaiter(Mutex<Option<std::task::Waker>>);

/// The completed review cache may refer to progress without retaining decoded media.
#[derive(Clone, Debug)]
pub struct MediaProgressWeak(Weak<Mutex<MediaProgressState>>);
impl MediaProgressWeak {
    pub fn upgrade(&self) -> Option<MediaProgress> {
        self.0.upgrade().map(|state| MediaProgress {state, observed: 0})
    }
}

impl MediaProgress {
    pub fn new() -> Self {
        Self {state: Arc::new(Mutex::new(MediaProgressState::default())), observed: 0}
    }
    pub fn same(&self, other: &Self) -> bool {Arc::ptr_eq(&self.state, &other.state)}
    pub fn downgrade(&self) -> MediaProgressWeak {MediaProgressWeak(Arc::downgrade(&self.state))}
    pub fn snapshot(&self) -> MediaProgressSnapshot {self.state.lock().unwrap().snapshot.clone()}
    pub fn set_source(&self, source: Arc<::media::Video>) {
        self.update(move |state| {
            if state.source.is_some() || state.complete || state.failed {return false;}
            state.source = Some(source);
            true
        });
    }
    pub fn approve(&self, until: Duration) {
        self.update(|state| {
            let Some(source) = &state.source else {return false;};
            let until = until.min(source.duration());
            if state.complete || state.failed || until <= state.approved {return false;}
            state.approved = until;
            true
        });
    }
    pub fn finish(&self, flagged: bool) {
        self.update(|state| {
            // A positive finding always wins, including after a playback error.
            // An interrupted review cannot later become clear by accident.
            if state.flagged || (!flagged && (state.complete || state.failed)) {return false;}
            state.complete = true;
            state.flagged = flagged;
            state.failed = false;
            if !flagged && let Some(source) = &state.source {state.approved = source.duration();}
            true
        });
    }
    pub fn fail(&self) {
        self.update(|state| {
            if state.complete || state.failed {return false;}
            state.failed = true;
            true
        });
    }
    pub async fn next(&mut self) -> MediaProgressSnapshot {
        let waiter = Arc::new(MediaProgressWaiter(Mutex::new(None)));
        let mut registered = false;
        std::future::poll_fn(|cx| {
            let mut state = self.state.lock().unwrap();
            if self.observed != state.revision {
                self.observed = state.revision;
                return std::task::Poll::Ready(state.snapshot.clone());
            }
            *waiter.0.lock().unwrap() = Some(cx.waker().clone());
            if !registered {
                state.waiters.retain(|waiter| waiter.strong_count() > 0);
                state.waiters.push(Arc::downgrade(&waiter));
                registered = true;
            }
            std::task::Poll::Pending
        }).await
    }
    fn update(&self, change: impl FnOnce(&mut MediaProgressSnapshot) -> bool) {
        let waiters = {
            let mut state = self.state.lock().unwrap();
            if !change(&mut state.snapshot) {return;}
            state.revision = state.revision.wrapping_add(1);
            std::mem::take(&mut state.waiters)
        };
        for waiter in waiters.into_iter().filter_map(|waiter| waiter.upgrade()) {
            if let Some(waker) = waiter.0.lock().unwrap().take() {waker.wake();}
        }
    }
}
impl Default for MediaProgress {
    fn default() -> Self {Self::new()}
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Photo {
    #[serde(serialize_with = "Photo::save_jpeg", deserialize_with = "Photo::read_jpeg")]
    jpeg: JpegData,
    // Preserve transmitted metadata for existing serialized messages and AIR signatures.
    width: u32,
    height: u32,
}

impl Photo {
    pub fn from_image(image: &Image) -> Option<Self> {
        let jpeg = Self::encoded_jpeg(image, 1600, 82);
        let (width, height) = jpeg.1;
        Some(Self {jpeg, width, height})
    }

    pub fn encode(image: &Image, side: u32, quality: u8) -> Option<Self> {
        let jpeg = Self::encoded_jpeg(image, side, quality);
        let (width, height) = jpeg.1;
        Some(Self {jpeg, width, height})
    }

    fn encoded_jpeg(image: &Image, side: u32, quality: u8) -> JpegData {
        let (w, h) = image.dimensions;
        let pixels = image.as_ref();
        let scale = (side as f32 / w.max(h) as f32).min(1.0);
        let width = ((w as f32 * scale).round() as u32).max(1);
        let height = ((h as f32 * scale).round() as u32).max(1);
        let resized;
        let pixels = if (width, height) == (w, h) {
            pixels
        } else {
            let image = ImageBuffer::<Rgba<u8>, _>::from_raw(w, h, pixels).unwrap();
            resized = image::imageops::resize(&image, width, height, FilterType::Triangle);
            resized.as_raw()
        };
        let rgb: Vec<u8> = pixels.as_chunks::<4>().0.iter().flat_map(|pixel| {
            let alpha = pixel[3] as u32;
            [0, 1, 2].map(|i| ((pixel[i] as u32 * alpha + 255 * (255 - alpha)) / 255) as u8)
        }).collect();
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, quality)
            .encode(&rgb, width, height, ColorType::Rgb8).unwrap();
        (bytes.into(), (width, height))
    }

    pub fn image(&self) -> Image {Image::read(&*self.jpeg.0).unwrap()}
    pub fn size(&self) -> (u32, u32) {self.jpeg.1}
    pub fn jpeg(&self) -> &[u8] { &self.jpeg.0 }

    fn save_jpeg<S: Serializer>(jpeg: &JpegData, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&jpeg.0))
    }

    fn read_jpeg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<JpegData, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = STANDARD.decode(text).map_err(serde::de::Error::custom)?;
        let image = image::load_from_memory(&bytes).map_err(serde::de::Error::custom)?;
        Ok((bytes.into(), (image.width(), image.height())))
    }
}

impl Hash for Photo {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.jpeg.0.hash(state);
        self.width.hash(state);
        self.height.hash(state);
    }
}

impl std::fmt::Debug for Photo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Photo({}x{}, {} bytes)", self.width, self.height, self.jpeg.0.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Video {
    pub clip: Id,
    pub poster: Photo,
    pub duration_ms: u64,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Mp4(Arc<[u8]>);

impl Serialize for Mp4 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Mp4 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD.decode(text).map(|bytes| Self(bytes.into())).map_err(serde::de::Error::custom)
    }
}

impl Mp4 {
    pub fn new(mp4: Arc<[u8]>) -> Self { Mp4(mp4) }
    pub fn id(&self) -> Id { Id::hash(&self.0[..]) }
}

impl std::fmt::Debug for Mp4 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mp4({} bytes)", self.0.len())
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VideoClip {
    pub id: Id,
    mp4: Mp4,
}

impl std::fmt::Debug for VideoClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VideoClip({:?}, {:?})", self.id, self.mp4)
    }
}

impl Contract for VideoClip {
    type Init = Mp4;
    type Message = ();
    type Result = ();

    fn id() -> Id { Id::hash("VideoClip") }

    fn init(mp4: Mp4, _metadata: Metadata) -> Self { VideoClip { id: mp4.id(), mp4 } }

    fn apply(&mut self, _message: (), _metadata: Metadata) {}
}

impl VideoClip {
    pub fn listen(ctx: &mut Context) { let _ = ctx.air.instances::<VideoClip>().list(); }

    pub fn find(ctx: &mut Context, id: Id) -> Option<Arc<[u8]>> {
        ctx.air.instances::<VideoClip>().list().values().find_map(|clip| {
            let clip = clip.pending();
            (clip.id == id).then(|| clip.mp4.0.clone())
        })
    }
}

#[derive(Clone)]
pub struct NewVideo {
    pub mp4: Arc<[u8]>,
    pub poster: Photo,
    pub duration: Duration,
}

impl std::fmt::Debug for NewVideo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NewVideo({} bytes, {:?}, {:?})", self.mp4.len(), self.duration, self.poster)
    }
}

impl NewVideo {
    pub fn share(&self, ctx: &mut Context, members: &[Name]) -> Video {
        let mp4 = Mp4(self.mp4.clone());
        let clip = mp4.id();
        let instance = ctx.air.instances::<VideoClip>().create(mp4);
        let me = ctx.air.me();
        for member in members.iter().filter(|name| **name != me) {
            instance.share(*member);
        }
        Video { clip, poster: self.poster.clone(), duration_ms: self.duration.as_millis() as u64 }
    }
}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum StickerPackAction {Add(Sticker), Remove(Sticker)}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sticker {
    bytes: Arc<[u8]>,
    image: Image,
}

impl Hash for Sticker {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.bytes.hash(state);
        self.image.dimensions.hash(state);
        self.image.as_ref().hash(state);
    }
}

impl Serialize for Sticker {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(&self.bytes))
    }
}

impl<'de> Deserialize<'de> for Sticker {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        let bytes = STANDARD.decode(encoded).map_err(serde::de::Error::custom)?;
        let image = Image::read(bytes.as_slice()).ok()
            .ok_or_else(|| serde::de::Error::custom("Invalid sticker image"))?;
        Ok(Sticker {bytes: bytes.into(), image})
    }
}

impl Sticker {
    pub fn copy(&self, ctx: &Context) {
        ctx.hardware.set_clipboard_with_format(&prism::hardware::Data::Image(self.image()),
            "org.ramp-stack.sticker", self.bytes());
    }

    pub fn from_clipboard(ctx: &Context) -> Option<Vec<u8>> {
        ctx.hardware.clipboard_format("org.ramp-stack.sticker")
    }

    pub fn from_photo(photo: &Image) -> Option<Self> {
        let (w, h) = photo.dimensions;
        let pixels = photo.as_ref();
        let photo = ImageBuffer::<Rgba<u8>, _>::from_raw(w, h, pixels).unwrap();
        let side = w.min(h);
        let square = imageops::crop_imm(&photo, (w - side) / 2, (h - side) / 2, side, side);
        let size = side.min(320);
        let square = imageops::resize(&*square, size, size, imageops::FilterType::Triangle);
        let rgb: Vec<u8> = square.as_raw().as_chunks::<4>().0.iter().flat_map(|pixel| {
            let alpha = pixel[3] as u32;
            [0, 1, 2].map(|i| ((pixel[i] as u32 * alpha + 255 * (255 - alpha)) / 255) as u8)
        }).collect();
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 80)
            .encode(&rgb, size, size, ColorType::Rgb8).ok()?;
        let image = Image::read(jpeg.as_slice()).ok()?;
        Some(Sticker {bytes: jpeg.into(), image})
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        let image = Image::read(bytes.as_slice()).ok()?;
        Some(Sticker {bytes: bytes.into(), image})
    }

    pub fn image(&self) -> Image { self.image.clone() }
    pub fn bytes(&self) -> &[u8] { &self.bytes }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct StickerPack {
    pub owner: Name,
    pub stickers: Vec<Sticker>,
}

impl Contract for StickerPack {
    type Init = Name;
    type Message = StickerPackAction;
    type Result = ();

    fn id() -> Id {Id::hash("StickerPack")}

    fn init(owner: Self::Init, _metadata: Metadata) -> Self {StickerPack {owner, stickers: Vec::new()}}

    fn apply(&mut self, message: Self::Message, metadata: Metadata) -> Self::Result {
        if metadata.signer != self.owner { return; }

        match message {
            StickerPackAction::Add(sticker) => {
                self.stickers.retain(|s| *s != sticker);
                self.stickers.insert(0, sticker);
            },
            StickerPackAction::Remove(sticker) => self.stickers.retain(|s| *s != sticker),
        }
    }
}

impl StickerPack {
    pub fn mine(ctx: &mut Context) -> Instance<StickerPack> {
        let me = ctx.air.me();
        let existing = ctx.air.instances::<StickerPack>().list().into_values()
            .find(|pack| pack.pending().owner == me);
        existing.unwrap_or_else(|| ctx.air.instances::<StickerPack>().create(me))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Gif {
    pub id: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub preview: String,
}

impl Gif {
    /// Recognize direct GIF media and Giphy share URLs without treating ordinary links as downloads.
    pub fn pasted_url(text: &str) -> Option<String> {
        let text = text.trim();
        if text.chars().any(char::is_whitespace) {return None;}
        let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"))?;
        let (host, path) = rest.split_once('/')?;
        let path = path.split(['?', '#']).next()?;
        if path.to_ascii_lowercase().ends_with(".gif") {return Some(text.into());}
        if matches!(host.to_ascii_lowercase().as_str(), "giphy.com" | "www.giphy.com" | "i.giphy.com" | "media.giphy.com") {
            let id = if path.starts_with("media/") {path.split('/').nth(1)?}
                else {path.trim_end_matches('/').rsplit('/').next()?.rsplit('-').next()?};
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Some(format!("https://media.giphy.com/media/{id}/giphy.gif"));
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Eq, Hash)]
pub enum MessageContent {Text(String), Sticker(Sticker), Gif(Gif), Photo(Photo), Video(Video), System(SystemMessage)}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Eq, Hash)]
pub enum SystemMessage {MemberAdded(Name), MemberLeft(Name), Announcement {author: Name, text: String}}
impl SystemMessage {
    pub fn member(&self) -> Name {
        match self {
            SystemMessage::MemberAdded(name) | SystemMessage::MemberLeft(name) => *name,
            SystemMessage::Announcement {author, ..} => *author,
        }
    }
    pub fn text(&self, username: &str) -> String {
        match self {
            SystemMessage::MemberAdded(_) => format!("{username} was added"),
            SystemMessage::MemberLeft(_) => format!("{username} left"),
            SystemMessage::Announcement {text, ..} => text.clone(),
        }
    }
    pub fn text_for(&self, viewer: Name, username: &str) -> String {
        if self.member() != viewer {return self.text(username);}
        match self {
            SystemMessage::MemberAdded(_) => "You were added".into(),
            SystemMessage::MemberLeft(_) => "You left".into(),
            SystemMessage::Announcement {text, ..} => text.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum SendEvent {Sticker(Sticker), Gif(Gif), Photo(Photo), Video(NewVideo)}

/// A picked attachment is a local draft until the composer emits `SendEvent`.
#[derive(Debug, Clone)]
pub struct AttachmentEvent(pub SendEvent);

impl Event for AttachmentEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

impl Event for SendEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}


#[derive(Debug, Clone)]
pub struct GifBatch {
    pub gifs: Vec<Gif>,
    pub more: bool,
    pub next_offset: usize,
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GifError {NoApiKey, Unavailable,}

#[derive(Clone)]
pub struct Gifs(Arc<Mutex<GifCache>>);
impl Gifs {
    pub fn new(key: Option<String>) -> Self {
        Gifs(Arc::new(Mutex::new(GifCache {
            key, client: ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).build(),
            entries: BTreeMap::new(), recent: VecDeque::new(), bytes: 0,
            downloading: 0, waiting: Vec::new(),
        })))
    }

    pub fn get(ctx: &Context) -> Gifs {ctx.resource_or_default()}

    pub fn failed(&self, url: &str) {
        let mut cache = self.0.lock().unwrap();
        if let Some(CacheEntry::Ready(bytes)) = cache.entries.remove(url) {cache.bytes -= bytes.len();}
        cache.recent.retain(|entry| entry != url);
        cache.entries.insert(url.to_owned(), CacheEntry::Failed(Instant::now()));
    }

    pub fn set_api_key(&self, key: &str) {self.0.lock().unwrap().key = Some(key.to_owned());}

    /// Validate a pasted link using the same bounded download cache as GIF playback.
    pub fn resolve(&self, url: String) -> Task<Option<Gif>> {
        let gifs = self.clone();
        Task::spawn(move || {
            let bytes =
                futures::executor::block_on(GifLoad { url: url.clone(), gifs }.next()).ok()?;
            let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Gif).ok()?;
            let (width, height) = (image.width(), image.height());
            if width == 0 || height == 0 {return None;}
            Some(Gif { id: url.clone(), preview: url.clone(), url, width, height })
        })
    }

    /// Original media bytes, sharing the bounded download cache used by playback.
    pub async fn bytes(&self, gif: &Gif) -> Result<Arc<[u8]>, String> {
        GifLoad {url: gif.url.clone(), gifs: self.clone()}.next().await
            .map_err(|_| "This GIF could not be downloaded. Please try again.".to_string())
    }

    pub fn search(&self, query: Option<String>, offset: usize) -> Task<Result<GifBatch, GifError>> {
        let (key, client) = {
            let cache = self.0.lock().unwrap();
            (cache.key.clone(), cache.client.clone())
        };
        Task::spawn(move || {
            let key = key.filter(|key| !key.is_empty()).ok_or(GifError::NoApiKey)?;
            let endpoint = if query.is_some() { "search" } else { "trending" };
            let mut request = client
                .get(&format!("https://api.giphy.com/v1/gifs/{endpoint}"))
                .query("api_key", &key)
                .query("limit", "24")
                .query("offset", &offset.to_string())
                .query("rating", "g");
            if let Some(query) = &query {request = request.query("q", query);}
            let body: serde_json::Value = request.call().ok()
                .and_then(|response| response.into_json().ok())
                .ok_or(GifError::Unavailable)?;
            let data =
                body.get("data").and_then(|value| value.as_array()).ok_or(GifError::Unavailable)?;
            let total = body.get("pagination").and_then(|value| value.get("total_count"))
                .and_then(|value| value.as_u64());
            let mut batch = GifBatch {
                gifs: Vec::new(),
                failures: Vec::new(),
                next_offset: offset + data.len(),
                more: !data.is_empty() && total.is_none_or(|n| ((offset + data.len()) as u64) < n),
            };
            for (index, value) in data.iter().enumerate() {
                let parse = || {
                    let text =
                        |v: &serde_json::Value, key: &str| v.get(key)?.as_str().map(str::to_owned);
                    let number =
                        |v: &serde_json::Value, key: &str| v.get(key)?.as_str()?.parse().ok();
                    let images = value.get("images")?;
                    let full = images.get("fixed_width")?;
                    let small = images.get("fixed_width_small").unwrap_or(full);
                    Some(Gif {
                        id: text(value, "id")?,
                        url: text(full, "url")?,
                        width: number(full, "width")?,
                        height: number(full, "height")?,
                        preview: text(small, "url")?,
                    })
                };
                match parse() {
                    Some(gif) => batch.gifs.push(gif),
                    None => {
                        batch.failures.push(format!("GIF {} has invalid metadata", offset + index))
                    }
                }
            }
            Ok(batch)
        })
    }
}
impl Default for Gifs {
    fn default() -> Self {
        Gifs(Arc::new(Mutex::new(GifCache {
            key: option_env!("GIPHY_API_KEY").filter(|key| !key.trim().is_empty()).map(str::to_owned),
            client: ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).build(),
            entries: BTreeMap::new(),
            recent: VecDeque::new(),
            bytes: 0,
            downloading: 0,
            waiting: Vec::new(),
        })))
    }
}
impl std::fmt::Debug for Gifs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("Gifs")}
}

#[derive(Debug, Clone)]
pub struct GifLoad {
    url: String,
    gifs: Gifs,
}
impl GifLoad {
    pub fn new(gifs: Gifs, url: String) -> Self {GifLoad {url, gifs}}

    pub async fn next(&mut self) -> Result<Arc<[u8]>, Instant> {
        loop {
            let waiting = {
                let mut gifs = self.gifs.0.lock().unwrap();
                match gifs.entries.get(&self.url) {
                    Some(CacheEntry::Ready(bytes)) => {
                        let bytes = bytes.clone();
                        gifs.recent.retain(|url| url != &self.url);
                        gifs.recent.push_back(self.url.clone());
                        return Ok(bytes);
                    }
                    Some(CacheEntry::Failed(at)) if at.elapsed() < Duration::from_secs(30) => {
                        return Err(*at + Duration::from_secs(30));
                    }
                    _ => {}
                }
                if gifs.downloading < 4
                    && !matches!(gifs.entries.get(&self.url), Some(CacheEntry::Loading))
                {
                    gifs.downloading += 1;
                    gifs.entries.insert(self.url.clone(), CacheEntry::Loading);
                    let url = self.url.clone();
                    let owner = self.gifs.clone();
                    let client = gifs.client.clone();
                    std::thread::spawn(move || {
                        let bytes = client.get(&url).call().ok().and_then(|response| {
                            let mut bytes = Vec::new();
                            response.into_reader().take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes)
                                .ok()?;
                            (!bytes.is_empty() && bytes.len() <= 8 * 1024 * 1024).then_some(bytes)
                        });
                        let mut gifs = owner.0.lock().unwrap();
                        gifs.downloading -= 1;
                        match bytes {
                            Some(bytes) => {
                                gifs.bytes += bytes.len();
                                gifs.entries.insert(url.clone(), CacheEntry::Ready(bytes.into()));
                                gifs.recent.push_back(url.clone());
                            }
                            None => {
                                gifs.entries.insert(url.clone(), CacheEntry::Failed(Instant::now()));
                            }
                        }
                        if gifs.entries.len() > 512 {
                            let failed: Vec<_> = gifs.entries.iter()
                                .filter_map(|(key, entry)| {
                                    (key != &url && matches!(entry, CacheEntry::Failed(_)))
                                        .then_some(key.clone())
                                })
                                .take(gifs.entries.len() - 512)
                                .collect();
                            for url in failed {gifs.entries.remove(&url);}
                        }
                        while (gifs.bytes > 96 * 1024 * 1024 || gifs.entries.len() > 512)
                            && gifs.recent.len() > 1
                        {
                            let old = gifs.recent.pop_front().unwrap();
                            if let Some(CacheEntry::Ready(bytes)) = gifs.entries.remove(&old) {
                                gifs.bytes -= bytes.len();
                            }
                        }
                        let waiting = std::mem::take(&mut gifs.waiting);
                        drop(gifs);
                        for sender in waiting {let _ = sender.send(());}
                    });
                }
                let (sender, receiver) = oneshot::channel();
                gifs.waiting.retain(|sender| !sender.is_canceled());
                gifs.waiting.push(sender);
                receiver
            };
            waiting.await.unwrap();
        }
    }
}

enum CacheEntry {Loading, Ready(Arc<[u8]>), Failed(Instant),}

struct GifCache {
    key: Option<String>,
    client: ureq::Agent,
    downloading: usize,
    entries: BTreeMap<String, CacheEntry>,
    recent: VecDeque<String>,
    bytes: usize,
    waiting: Vec<oneshot::Sender<()>>,
}

