//! `conversation.attachment`: a scaled-down picture of a file the user attached to a message, for
//! a remote device. The device names a message and a position in its list, never a path: the app
//! finds the message under the same checks as `conversation.read`, and the path comes from the
//! list stored with it (`user-attachments`). A path written in the message text is not such a
//! list, because a device can type one.
//!
//! The file is judged on the opened handle: no link as the last component, a regular file, at
//! most [`MAX_FILE_BYTES`], still the size recorded when it was sent. Only png, jpeg, gif and
//! webp are decoded, by content, with a cap on pixels and memory, and what leaves is always a
//! new JPEG, so neither the original bytes nor their metadata (a photo's location) do.
//! No failure text names a path.
use super::policy::{Code, Failure};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};
use tokio::sync::{Semaphore, SemaphorePermit};

/// Longest side of a picture when the device does not ask for a smaller one, and the most it gets.
pub const MAX_SIDE: u32 = 1600;
/// Smallest longest side a device may ask for.
pub const MIN_SIDE: u32 = 64;
/// Largest JPEG sent. In base64 it is about 1.4 MB, well under the relay's 8 MiB reply limit.
pub const MAX_JPEG_BYTES: usize = 1024 * 1024;
/// Largest file read, the most a message may attach.
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
/// Largest picture decoded (a 50 megapixel photo fits).
const MAX_PIXELS: u64 = 50_000_000;
/// The same for a progressive JPEG, a GIF or an animated WebP, whose decoders keep more than one
/// copy of the picture.
const MAX_PIXELS_TWO_COPIES: u64 = 25_000_000;
/// Largest decoded picture, in bytes (and, for a GIF, half of it for each of its two copies).
const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;
/// Longest file name sent, in characters.
const MAX_NAME_CHARS: usize = 120;

/// Pictures read and decoded at the same time, for all devices together. The others wait; how
/// many can wait is bounded by the host's own read budget.
const PARALLEL: usize = 2;
static SLOTS: Semaphore = Semaphore::const_new(PARALLEL);

/// Waits for one of the [`PARALLEL`] places. Hold it while [`render`] runs.
pub async fn slot() -> Option<SemaphorePermit<'static>> {
    SLOTS.acquire().await.ok()
}

/// What a device asked for, apart from the conversation. Anything else it sent is ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The store page of an older turn (`p{cursor}t{row}`), else the loaded rows.
    pub page: Option<i64>,
    /// The message's first row, from `r{row}`.
    pub row: usize,
    pub index: usize,
    pub side: u32,
}

impl Ask {
    pub fn parse(params: &Value) -> Result<Self, Failure> {
        let invalid = || Failure::from("Invalid mobile parameters");
        let row = |id: &str, prefix: char| id.strip_prefix(prefix)?.parse::<usize>().ok();
        let turn = params["turnId"].as_str().ok_or_else(invalid)?;
        let (page, turn) = match turn.strip_prefix('p') {
            Some(rest) => {
                let at = rest.find('t').ok_or_else(invalid)?;
                (
                    Some(rest[..at].parse().map_err(|_| invalid())?),
                    &rest[at..],
                )
            }
            None => (None, turn),
        };
        let start = row(turn, 't').ok_or_else(invalid)?;
        let row = params["itemId"]
            .as_str()
            .and_then(|id| row(id, 'r'))
            .filter(|row| *row >= start)
            .ok_or_else(invalid)?;
        let index = params["index"]
            .as_u64()
            .and_then(|index| usize::try_from(index).ok())
            .ok_or_else(invalid)?;
        let side = match &params["maxSide"] {
            Value::Null => MAX_SIDE,
            side => side
                .as_u64()
                .ok_or_else(invalid)?
                .clamp(MIN_SIDE.into(), MAX_SIDE.into()) as u32,
        };
        Ok(Self {
            page,
            row,
            index,
            side,
        })
    }
}

/// The file name a device may see: the last component whatever separator wrote it, without the
/// prefix the app gives files a device sent, and without control or text-direction characters.
pub fn display_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let base = base
        .strip_prefix("mobile-")
        .and_then(|rest| rest.split_at_checked(32))
        .filter(|(id, _)| id.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|(_, rest)| rest.strip_prefix('-'))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(base);
    let hidden = |c: &char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let clean: String = base.chars().filter(|c| !hidden(c)).collect();
    let clean = clean.trim();
    if clean.is_empty() {
        return "Attachment".into();
    }
    if clean.chars().count() <= MAX_NAME_CHARS {
        return clean.to_owned();
    }
    let mut short: String = clean.chars().take(MAX_NAME_CHARS - 1).collect();
    short.push('\u{2026}');
    short
}

/// One entry of a user item's `files`.
pub fn entry(name: &str, picture: bool) -> Value {
    json!({"name": display_name(name), "kind": if picture { "image" } else { "file" }})
}

/// Whether [`render`] may answer for a stored attachment: a picture type it decodes, with its
/// pixels on this computer (not on a remote Host).
pub fn is_picture(path: Option<&Path>, mime: &str, data: Option<&str>) -> bool {
    use crate::remote::attachments::is_attachment_source as on_host;
    let typed = matches!(
        mime,
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp"
    ) || path.is_some_and(|path| crate::composer::image_mime(path).is_some());
    let here = match data {
        Some(data) => !on_host(data),
        None => path.is_some_and(Path::is_absolute),
    };
    typed && here
}

fn gone() -> Failure {
    Failure::coded(
        Code::NotFound.as_str(),
        "This attachment is no longer on the computer",
    )
}
fn changed() -> Failure {
    Failure::coded(
        Code::NotFound.as_str(),
        "This attachment changed after it was sent",
    )
}
/// The conversation has no such message, or the message no such attachment.
pub fn missing() -> Failure {
    Failure::coded(
        Code::NotFound.as_str(),
        "This message has no such attachment",
    )
}
fn not_a_picture() -> Failure {
    Failure::coded(
        Code::UnsupportedTarget.as_str(),
        "Only pictures can be opened here",
    )
}
fn unreadable() -> Failure {
    Failure::coded(
        Code::UnsupportedTarget.as_str(),
        "This picture could not be read",
    )
}
fn too_large() -> Failure {
    Failure::coded(Code::TooLarge.as_str(), "This picture is too large")
}

/// The path stored for attachment `index` of a message's `manifest`, never for a device.
pub fn stored_path(manifest: &str, index: usize) -> Option<PathBuf> {
    let files: Vec<Value> = serde_json::from_str(manifest).ok()?;
    files.get(index)?["path"].as_str().map(PathBuf::from)
}

/// The reply for attachment `index` of a message's stored `manifest`. Reads and decodes: call it
/// off the main thread, holding a [`slot`].
pub fn render(manifest: &str, index: usize, side: u32) -> Result<Value, Failure> {
    let files: Vec<Value> = serde_json::from_str(manifest).map_err(|_| missing())?;
    let file = files.get(index).ok_or_else(missing)?;
    let path = file["path"]
        .as_str()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    let data = file["data"].as_str().filter(|data| !data.is_empty());
    if !is_picture(
        path.as_deref(),
        file["mimeType"].as_str().unwrap_or_default(),
        data,
    ) {
        return Err(not_a_picture());
    }
    let bytes = match (data, &path) {
        (Some(data), _) => crate::composer::decode_image_data(data).map_err(|_| unreadable())?,
        (None, Some(path)) => read(path, file["size"].as_u64())?,
        (None, None) => return Err(gone()),
    };
    // The decoders are not ours: a bug in one, met by a crafted file, ends this call only.
    let (jpeg, width, height) =
        std::panic::catch_unwind(|| shrink(&bytes, side)).unwrap_or_else(|_| Err(unreadable()))?;
    let name = file["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| Some(path?.file_name()?.to_string_lossy().into_owned()))
        // The name the message was listed with.
        .unwrap_or_else(|| "Image".into());
    Ok(json!({
        "name": display_name(&name),
        "mime": "image/jpeg",
        "encoding": "base64",
        "width": width,
        "height": height,
        "data": STANDARD.encode(jpeg),
    }))
}

/// Opens without following a link in the last component and without blocking on a pipe.
#[cfg(unix)]
fn open(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
}
/// Opens a link itself, never its target: its handle is then not a regular file.
#[cfg(windows)]
fn open(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// The bytes of the file that was sent. Every check is on the opened handle, so a file swapped
/// in meanwhile changes nothing.
fn read(path: &Path, sent_size: Option<u64>) -> Result<Vec<u8>, Failure> {
    let file = open(path).map_err(|_| gone())?;
    let metadata = file.metadata().map_err(|_| gone())?;
    if !metadata.is_file() {
        return Err(gone());
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(too_large());
    }
    if sent_size.is_some_and(|size| size != metadata.len()) {
        return Err(changed());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(metadata.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| gone())?;
    if bytes.len() as u64 != metadata.len() {
        return Err(changed());
    }
    Ok(bytes)
}

fn decode_failure(error: ImageError) -> Failure {
    match error {
        ImageError::Limits(_) => too_large(),
        _ => unreadable(),
    }
}

/// `bytes` as an upright JPEG whose longest side is at most `side`, with its size in pixels.
fn shrink(bytes: &[u8], side: u32) -> Result<(Vec<u8>, u32, u32), Failure> {
    // By content: the name and the stored type are only labels.
    let format = image::guess_format(bytes).map_err(|_| unreadable())?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
    ) {
        return Err(not_a_picture());
    }
    let frames = match format {
        ImageFormat::WebP => webp_frames(bytes.get(12..).unwrap_or(&[])),
        _ => WebpFrames::default(),
    };
    if frames.broken {
        return Err(unreadable());
    }
    // The decoders do not hold all their working memory to a limit, so bound the pixels by format.
    let (max_pixels, max_bytes) = match format {
        ImageFormat::Gif => (MAX_PIXELS_TWO_COPIES, MAX_DECODED_BYTES / 2),
        ImageFormat::Jpeg if takes_two_copies(bytes) => (MAX_PIXELS_TWO_COPIES, MAX_DECODED_BYTES),
        ImageFormat::WebP if frames.animated => (MAX_PIXELS_TWO_COPIES, MAX_DECODED_BYTES),
        _ => (MAX_PIXELS, MAX_DECODED_BYTES),
    };
    if frames.pixels > max_pixels {
        return Err(too_large());
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(max_bytes);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(decode_failure)?;
    // The header's size, before any pixel is decoded.
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > max_pixels || decoder.total_bytes() > max_bytes {
        return Err(too_large());
    }
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).map_err(decode_failure)?;
    if width.max(height) > side {
        image = image.thumbnail(side, side);
    }
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    let mut image = flatten(image);
    // Noise compresses badly: lower the quality, then the size, until it fits.
    for quality in [82, 65, 45] {
        let jpeg = encode(&image, quality)?;
        if jpeg.len() <= MAX_JPEG_BYTES {
            return Ok((jpeg, image.width(), image.height()));
        }
    }
    image = image::imageops::thumbnail(
        &image,
        (image.width() / 2).max(1),
        (image.height() / 2).max(1),
    );
    let jpeg = encode(&image, 45)?;
    if jpeg.len() > MAX_JPEG_BYTES {
        return Err(too_large());
    }
    Ok((jpeg, image.width(), image.height()))
}

/// Whether a JPEG may need a second copy of the picture while it is decoded: progressive, or
/// split into scans. Only a file whose markers are all well known up to a first scan with every
/// component is not, so a header the decoder may read differently gets the stricter limit.
fn takes_two_copies(bytes: &[u8]) -> bool {
    let mut at = 2;
    let mut components = None;
    while let Some(&[0xff, kind, high, low, first]) = bytes.get(at..at + 5) {
        let length = usize::from(u16::from_be_bytes([high, low]));
        match kind {
            0xc0 | 0xc1 if components.is_none() => components = bytes.get(at + 9).copied(),
            0xda => return components != Some(first),
            0xc4 | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => {}
            _ => return true,
        }
        if length < 2 {
            return true;
        }
        at += 2 + length;
    }
    true
}

/// What the chunks of a WebP say about its frames.
#[derive(Default)]
struct WebpFrames {
    /// Pixels of the largest frame. The decoder allocates by the frame's own size before it
    /// compares it with the canvas, so the canvas alone proves nothing.
    pixels: u64,
    animated: bool,
    /// An animation frame that does not hold what it declares.
    broken: bool,
}

/// `chunks`: what follows `WEBP`.
fn webp_frames(chunks: &[u8]) -> WebpFrames {
    let mut found = WebpFrames::default();
    walk_webp(chunks, |name, body, _| {
        if name == b"ANMF" {
            found.animated = true;
            let (Some(head), Some(inner)) = (body.get(..16), body.get(16..)) else {
                found.broken = true;
                return;
            };
            let side = |at: usize| {
                u64::from(u32::from_le_bytes([
                    head[at],
                    head[at + 1],
                    head[at + 2],
                    0,
                ])) + 1
            };
            let declared = (side(6), side(9));
            // Exactly the picture, or its transparency and then the picture: the decoder does not
            // look at the name of what follows `ALPH`.
            let (mut alpha, mut picture) = (false, false);
            walk_webp(inner, |name, body, whole| {
                found.broken |= !whole;
                match name {
                    _ if picture => {}
                    b"ALPH" if !alpha => alpha = true,
                    b"VP8 " | b"VP8L" if name == b"VP8 " || !alpha => {
                        picture = true;
                        found.broken |= webp_frame_size(name, body) != Some(declared);
                    }
                    _ => found.broken = true,
                }
            });
            found.broken |= !picture;
            found.pixels = found.pixels.max(declared.0 * declared.1);
        } else if let Some((width, height)) = webp_frame_size(name, body) {
            found.pixels = found.pixels.max(width * height);
        }
    });
    found
}

/// Calls `each` with the name and body of every chunk, and whether the body is all there.
fn walk_webp(mut chunks: &[u8], mut each: impl FnMut(&[u8], &[u8], bool)) {
    while chunks.len() >= 8 {
        let (head, rest) = chunks.split_at(8);
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        each(
            &head[..4],
            &rest[..size.min(rest.len())],
            size <= rest.len(),
        );
        chunks = rest.get(size.saturating_add(size % 2)..).unwrap_or(&[]);
    }
}

/// Width and height a `VP8 ` or `VP8L` chunk declares for its picture.
fn webp_frame_size(name: &[u8], body: &[u8]) -> Option<(u64, u64)> {
    match (name, body) {
        (b"VP8 ", [_, _, _, _, _, _, w0, w1, h0, h1, ..]) => {
            let side = |low, high| u64::from(u16::from_le_bytes([low, high]) & 0x3fff);
            Some((side(*w0, *w1), side(*h0, *h1)))
        }
        (b"VP8L", [_, a, b, c, d, ..]) => {
            let bits = u64::from(u32::from_le_bytes([*a, *b, *c, *d]));
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        _ => None,
    }
}

/// JPEG has no transparency: see-through pixels are put on white.
fn flatten(image: DynamicImage) -> image::RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let image = image.into_rgba8();
    image::RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b, a] = image.get_pixel(x, y).0;
        let on_white =
            |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
        image::Rgb([on_white(r), on_white(g), on_white(b)])
    })
}

fn encode(image: &image::RgbImage, quality: u8) -> Result<Vec<u8>, Failure> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(image)
        .map_err(|_| unreadable())?;
    Ok(out)
}

#[cfg(test)]
#[path = "attachment_tests.rs"]
mod tests;
