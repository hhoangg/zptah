use super::*;
use gpui::{AnyElement, ImageSource};
use std::path::PathBuf;

#[derive(Clone)]
pub struct Attachment {
    name: SharedString,
    path: Option<PathBuf>,
    mime: SharedString,
    image: bool,
    data: Option<Arc<str>>,
}

impl Attachment {
    fn from_value(mut value: serde_json::Value) -> Self {
        let path = value["path"]
            .as_str()
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        let name = value["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .or_else(|| path.as_ref()?.file_name()?.to_str().map(str::to_owned))
            .unwrap_or_else(|| "Image".into());
        let mime = value["mimeType"].as_str().unwrap_or("").to_owned();
        let image = value["kind"] == "image"
            || mime.starts_with("image/")
            || path
                .as_ref()
                .is_some_and(|path| monocode_core::composer::image_mime(path).is_some());
        let data = match value["data"].take() {
            serde_json::Value::String(data) if !data.is_empty() => Some(Arc::from(data)),
            _ => path
                .as_ref()
                .and_then(|path| path.to_str())
                .filter(|path| monocode_core::remote::attachments::is_attachment_source(path))
                .map(Arc::from),
        };
        Self {
            name: name.into(),
            path,
            mime: mime.into(),
            image,
            data,
        }
    }

    /// Name and kind for a paired device, never the path. `stored`: the file comes from the
    /// message's own attachment list; one read out of old message text is never a picture the
    /// device may ask for, because a device can write such text.
    pub fn for_device(&self, stored: bool) -> serde_json::Value {
        use monocode_core::mobile::attachment;
        let picture = stored
            && attachment::is_picture(self.path.as_deref(), &self.mime, self.data.as_deref());
        attachment::entry(&self.name, picture)
    }

    /// Everything a chip's size depends on. Embedded image data is skipped:
    /// it can be large, and chips have a fixed size.
    pub(super) fn hash_layout(&self, state: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        (&self.name, &self.path, &self.mime, self.image).hash(state);
    }

    pub(super) fn from_paths(paths: &[PathBuf]) -> Arc<[Self]> {
        let value = monocode_core::transcript::attachments::from_paths(paths);
        value
            .as_array()
            .into_iter()
            .flatten()
            .cloned()
            .map(Self::from_value)
            .collect()
    }
}

pub fn message(rows: &[Row], end: usize, text: &str) -> (Option<String>, Arc<[Attachment]>) {
    if let Some(manifest) = rows
        .get(end)
        .filter(|row| row.role == monocode_core::transcript::attachments::ROLE)
    {
        let files: Vec<serde_json::Value> =
            serde_json::from_str(&manifest.text).unwrap_or_default();
        return (
            None,
            files.into_iter().map(Attachment::from_value).collect(),
        );
    }
    let (body, paths) = monocode_core::transcript::attachments::legacy_tail(text);
    (
        (!paths.is_empty()).then(|| body.to_owned()),
        Attachment::from_paths(&paths),
    )
}

/// Where a chip's pixels come from: the transcript's embedded copy, or a file.
#[derive(Clone)]
pub(crate) enum Origin {
    Embedded(Arc<str>),
    Path(PathBuf),
}

impl Origin {
    fn of(file: &Attachment) -> Option<Self> {
        file.data
            .clone()
            .map(Self::Embedded)
            .or_else(|| file.path.clone().map(Self::Path))
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Embedded(a), Self::Embedded(b)) => {
                Arc::ptr_eq(a, b)
                    || (monocode_core::remote::attachments::is_attachment_source(b) && a == b)
            }
            (Self::Path(a), Self::Path(b)) => a == b,
            _ => false,
        }
    }

    fn read(&self) -> Result<Vec<u8>, String> {
        match self {
            Self::Embedded(data) => monocode_core::composer::decode_image_data(data),
            Self::Path(path) => std::fs::read(path).map_err(|error| error.to_string()),
        }
    }
}

/// A chip covers 36px at up to 3x, so it keeps a sprite this tall, never the
/// full image. Opening the lightbox decodes the original separately.
const THUMBNAIL_SIDE: u32 = 108;
/// The longer side of a photo shown whole outside the transcript.
const PHOTO_PIXELS: u32 = 480;
/// A Mono chat's sent photo fits a 240px square, kept at 2x.
pub(crate) const PHOTO_SIDE: f32 = 240.;
/// The shortest side a whole photo is drawn with. A very wide or tall image
/// is cropped to a readable tile instead of shrinking to a sliver.
const PHOTO_MIN_SIDE: f32 = 72.;

/// Images are decoded off-thread when their chip is first built. Releasing the
/// entity frees the GPU sprite too; GPUI keeps atlas entries until told.
pub(crate) struct Photo {
    origin: Origin,
    bytes: usize,
    mime: SharedString,
    source: Option<ImageSource>,
    /// Shown whole at its own shape, like a photo in a messaging app, rather
    /// than cropped into a square chip.
    whole: bool,
    /// The decoded sprite's pixel size, which gives a whole photo its shape.
    shape: Option<(u32, u32)>,
}

impl Photo {
    pub(crate) fn new(origin: Origin, mime: SharedString, cx: &mut Context<Self>) -> Self {
        Self::build(origin, mime, None, cx)
    }

    /// Shown whole at its own shape, its sprite keeping the image's aspect.
    pub(crate) fn whole(origin: Origin, mime: SharedString, cx: &mut Context<Self>) -> Self {
        Self::build(origin, mime, Some(false), cx)
    }

    /// A transcript photo: its sprite is cropped to the frame `photo_size`
    /// gives it, which is all the transcript draws.
    fn framed(origin: Origin, mime: SharedString, cx: &mut Context<Self>) -> Self {
        Self::build(origin, mime, Some(true), cx)
    }

    /// `whole` is `None` for a chip, else whether the sprite is frame-cropped.
    fn build(
        origin: Origin,
        mime: SharedString,
        whole: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Self {
        let format = match mime.as_ref() {
            "image/jpeg" | "image/jpg" => gpui::ImageFormat::Jpeg,
            "image/gif" => gpui::ImageFormat::Gif,
            "image/webp" => gpui::ImageFormat::Webp,
            "image/svg+xml" => gpui::ImageFormat::Svg,
            "image/bmp" => gpui::ImageFormat::Bmp,
            "image/tiff" => gpui::ImageFormat::Tiff,
            _ => gpui::ImageFormat::Png,
        };
        let read = origin.clone();
        let work = cx.background_executor().spawn(async move {
            let bytes = read.read()?;
            let decoded = if whole == Some(true) {
                // The sprite covers the photo's frame at 2x and is cropped to
                // its shape; the shape reported is the original's.
                monocode_core::composer::cover_bgra(&bytes, |w, h| {
                    let (width, height) = photo_size(Some((w, h)));
                    ((width * 2.) as u32, (height * 2.) as u32)
                })
            } else if whole == Some(false) {
                monocode_core::composer::fit_bgra(&bytes, PHOTO_PIXELS).map(|pixels| {
                    let shape = pixels.dimensions();
                    (pixels, shape)
                })
            } else {
                monocode_core::composer::thumbnail_bgra(&bytes, THUMBNAIL_SIDE).map(|pixels| {
                    let shape = pixels.dimensions();
                    (pixels, shape)
                })
            };
            Ok::<_, String>(match decoded {
                Ok((pixels, shape)) => Ok((
                    shape,
                    Arc::new(gpui::RenderImage::new(vec![image::Frame::new(pixels)])),
                )),
                // SVG and formats the decoder lacks still go through GPUI.
                Err(_) => Err(Arc::new(gpui::Image::from_bytes(format, bytes))),
            })
        });
        cx.spawn(async move |this, cx| {
            let (shape, source) = match work.await {
                Ok(Ok((shape, sprite))) => (Some(shape), Some(ImageSource::Render(sprite))),
                Ok(Err(encoded)) => (None, Some(ImageSource::from(encoded))),
                Err(_) => (None, None),
            };
            let _ = this.update(cx, |this, cx| {
                this.shape = shape;
                this.source = source;
                cx.notify();
            });
        })
        .detach();
        cx.on_release(|this, cx| {
            if let Some(source) = this.source.take() {
                source.evict(cx);
            }
        })
        .detach();
        Self {
            bytes: match &origin {
                Origin::Embedded(data) => {
                    monocode_core::remote::attachments::attachment_source_size(data)
                        .unwrap_or(data.len())
                }
                Origin::Path(_) => 0,
            },
            origin,
            mime,
            source: None,
            whole: whole.is_some(),
            shape: None,
        }
    }

    /// The decoded sprite, once the background decode finished.
    pub(crate) fn source(&self) -> Option<ImageSource> {
        self.source.clone()
    }

    /// The decoded sprite's pixel size, once known.
    pub(crate) fn shape(&self) -> Option<(u32, u32)> {
        self.shape
    }

    pub(crate) fn matches(&self, origin: &Origin, mime: &SharedString) -> bool {
        self.origin.same(origin) && &self.mime == mime
    }
}

/// A whole photo's size: its own shape inside the photo square, with the short
/// side kept at `PHOTO_MIN_SIDE` (the photo is then cover-cropped). Formats
/// decoded by GPUI, such as SVG, fill the square.
fn photo_size(shape: Option<(u32, u32)>) -> (f32, f32) {
    match shape {
        Some((w, h)) if w > 0 && h > 0 => {
            let scale = PHOTO_SIDE / w.max(h) as f32;
            (
                (w as f32 * scale).round().max(PHOTO_MIN_SIDE),
                (h as f32 * scale).round().max(PHOTO_MIN_SIDE),
            )
        }
        _ => (PHOTO_SIDE, PHOTO_SIDE),
    }
}

impl Render for Photo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if self.whole {
            // AttachmentChip's `photo`: max-h-60 max-w-60 rounded-2xl.
            let (width, height) = photo_size(self.shape);
            let frame = div()
                .w(px(width))
                .h(px(height))
                .flex_shrink_0()
                .rounded(px(16.))
                .overflow_hidden();
            return match &self.source {
                Some(source) => frame
                    .child(
                        gpui::img(source.clone())
                            .size_full()
                            .rounded(px(16.))
                            .object_fit(gpui::ObjectFit::Cover),
                    )
                    .into_any_element(),
                // Until it decodes, a quiet square holds the photo's place.
                None => frame.bg(content(0.06)).into_any_element(),
            };
        }
        if let Some(source) = &self.source {
            attachment_thumbnail(source.clone())
        } else {
            div()
                .size(px(36.))
                .flex_shrink_0()
                .rounded_lg()
                .bg(content(0.04))
                .flex()
                .items_center()
                .justify_center()
                .child(icon("file", 14.))
                .into_any_element()
        }
    }
}

impl TranscriptView {
    pub(super) fn attachment_row(
        &mut self,
        files: &[Attachment],
        key: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap_1p5()
            .children(files.iter().enumerate().map(|(ix, file)| {
                if file.image {
                    self.image_tile(file, key, ix, None, cx)
                        .size(px(36.))
                        .into_any_element()
                } else {
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .px_1()
                        .py_1()
                        .rounded_md()
                        .bg(content(0.06))
                        .child(crate::file_icons::file_type_icon(
                            &file.name, false, false, 16.,
                        ))
                        .child(
                            div()
                                .max_w(px(140.))
                                .truncate()
                                .text_size(px(11.))
                                .child(file.name.clone()),
                        )
                        .into_any_element()
                }
            }))
            .into_any_element()
    }

    /// A Mono chat's sent images, shown whole above the bubble like photos
    /// in a messaging app.
    pub(super) fn photo_row(
        &mut self,
        files: &[Attachment],
        key: &str,
        message_start: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .max_w_full()
            .flex()
            .flex_wrap()
            .justify_end()
            // Each tile's wrapper keeps its own size, not the tallest one's.
            .items_end()
            .gap_1p5()
            .children(files.iter().enumerate().map(|(ix, file)| {
                self.image_tile(file, &format!("photo-{key}"), ix, Some(message_start), cx)
                    .rounded(px(16.))
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// An image that opens full screen. Its decoded sprite is cached by `key`
    /// and position, within a bound on how many and how large.
    fn image_tile(
        &mut self,
        file: &Attachment,
        key: &str,
        ix: usize,
        whole_in: Option<usize>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let whole = whole_in.is_some();
        let photo = if let Some(origin) = Origin::of(file) {
            let key = format!("{key}-{ix}");
            let cached = self
                .attachment_images
                .get(&key)
                .filter(|photo| photo.read(cx).matches(&origin, &file.mime))
                .cloned();
            let photo = cached.unwrap_or_else(|| {
                let mime = file.mime.clone();
                let photo = cx.new(|cx| {
                    if whole {
                        Photo::framed(origin, mime, cx)
                    } else {
                        Photo::new(origin, mime, cx)
                    }
                });
                if let Some(message_start) = whole_in {
                    // A whole photo changes size when it decodes, from the
                    // placeholder square to its own shape. The list keeps the
                    // height it measured for rows out of view, so measure
                    // the message's first row again.
                    cx.observe(&photo, move |this, _, _| {
                        let first = this
                            .messages
                            .iter()
                            .find(|message| message.start == message_start)
                            .map(|message| message.display_start);
                        if let Some(ix) = first.filter(|ix| *ix < this.rows.len()) {
                            this.list.remeasure_items(ix..ix + 1);
                        }
                    })
                    .detach();
                }
                self.attachment_images.insert(key.clone(), photo.clone());
                // Bound decoded image ownership while scrolling long histories.
                while self.attachment_images.len() > 32
                    || self
                        .attachment_images
                        .values()
                        .map(|photo| photo.read(cx).bytes)
                        .sum::<usize>()
                        > 64 * 1024 * 1024
                {
                    let Some(old) = self
                        .attachment_images
                        .keys()
                        .find(|old| **old != key)
                        .cloned()
                    else {
                        break;
                    };
                    self.attachment_images.remove(&old);
                }
                photo
            });
            photo.into_any_element()
        } else {
            icon("file", 16.).into_any_element()
        };
        let source = file
            .data
            .as_ref()
            .map(|data| crate::image_lightbox::Source::Embedded {
                data: data.clone(),
                mime: file.mime.clone(),
            })
            .or_else(|| file.path.clone().map(crate::image_lightbox::Source::Path));
        let alt = file.name.clone();
        div()
            .id(SharedString::from(format!("attachment-{key}-{ix}")))
            .flex_shrink_0()
            .role(Role::Button)
            .focusable()
            .debug_selector(move || format!("transcript-image-{ix}"))
            .aria_label(format!("Open {} full screen", file.name))
            .when_some(source, |d, source| {
                d.cursor(gpui::CursorStyle::PointingHand)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        window.dispatch_action(
                            Box::new(crate::image_lightbox::Open {
                                source: source.clone(),
                                alt: alt.clone(),
                            }),
                            cx,
                        );
                    })
            })
            .child(photo)
    }
}

/// Splits a Mono chat message's files into the images shown whole above its
/// bubble and the files that stay inside it.
/// Whether a Mono chat shows this file whole above the bubble.
pub(super) fn is_photo(file: &Attachment) -> bool {
    file.image && Origin::of(file).is_some()
}

pub(super) fn split_photos(files: &[Attachment]) -> (Vec<Attachment>, Vec<Attachment>) {
    files.iter().cloned().partition(is_photo)
}

#[cfg(test)]
mod tests {
    #[test]
    fn photos_keep_their_shape_inside_the_photo_square() {
        assert_eq!(super::photo_size(Some((1920, 1080))), (240., 135.));
        assert_eq!(super::photo_size(Some((300, 900))), (80., 240.));
        assert_eq!(super::photo_size(None), (240., 240.));
    }

    #[test]
    fn extreme_photo_shapes_keep_a_readable_short_side() {
        assert_eq!(super::photo_size(Some((2014, 150))), (240., 72.));
        assert_eq!(super::photo_size(Some((150, 2014))), (72., 240.));
        assert_eq!(super::photo_size(Some((1, 1))), (240., 240.));
    }

    #[test]
    fn only_images_with_pixels_leave_the_bubble() {
        let files = [
            serde_json::json!({"kind": "image", "name": "shot.png", "path": "/tmp/shot.png"}),
            serde_json::json!({"kind": "image", "name": "lost.png"}),
            serde_json::json!({"name": "notes.txt", "path": "/tmp/notes.txt"}),
        ]
        .map(super::Attachment::from_value);
        let (photos, rest) = super::split_photos(&files);
        let names = |files: &[super::Attachment]| {
            files.iter().map(|f| f.name.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(names(&photos), ["shot.png"]);
        assert_eq!(names(&rest), ["lost.png", "notes.txt"]);
    }

    use gpui::{
        Context, ImageSource, ImgResourceLoader, IntoElement, Render, Resource, Styled,
        TestAppContext, Window, img, px,
    };

    struct Viewer(ImageSource);

    impl Render for Viewer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            img(self.0.clone()).size(px(2.))
        }
    }

    #[gpui::test]
    fn evicting_a_decoded_source_frees_its_sprite(cx: &mut TestAppContext) {
        let path = std::env::temp_dir().join(format!("photo-evict-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        let resource = Resource::Path(path.clone().into());
        let source = ImageSource::Resource(resource.clone());
        let (_view, cx) = cx.add_window_view(|_, _| Viewer(source.clone()));
        cx.run_until_parked();
        let image = cx
            .update(|_, cx| cx.fetch_asset::<ImgResourceLoader>(&resource))
            .and_then(Result::ok)
            .expect("the image should have decoded");
        assert!(cx.update(|window, _| window.has_image_atlas_entry(&image)));

        // Views release their images from outside any window update.
        let app: &TestAppContext = cx;
        app.update(|cx| source.evict(cx));
        assert!(!cx.update(|window, _| window.has_image_atlas_entry(&image)));
        assert!(!cx.update(|_, cx| source.is_asset_cached(cx)));
        let _ = std::fs::remove_file(path);
    }
}
