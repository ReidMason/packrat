use std::io::Cursor;

use async_trait::async_trait;
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage};
use packrat_application::{PhotoEditError, PhotoEditorPort, ThingBox};
use packrat_domain::photo::{Photo, PhotoFormat};

/// Enough for a 48-megapixel phone photo. A small file can claim to be far larger.
const MAX_DECODED_BYTES: u64 = 150 * 1024 * 1024;
/// The size the web app shrinks photos to.
const MAX_EDGE: u32 = 1600;
const JPEG_QUALITY: u8 = 90;

/// Reads and cuts photos on threads that may block.
pub struct BlockingPhotoEditor;

async fn run<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, PhotoEditError> + Send + 'static,
) -> Result<T, PhotoEditError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|err| Err(unusable(err)))
}

#[async_trait]
impl PhotoEditorPort for BlockingPhotoEditor {
    async fn upright(&self, photo: Photo) -> Result<Photo, PhotoEditError> {
        run(move || {
            let (decoder, orientation) = open(&photo)?;
            if orientation != Orientation::NoTransforms {
                return to_photo(decode(decoder, orientation)?);
            }
            drop(decoder);
            Ok(photo)
        })
        .await
    }

    async fn cut_out(
        &self,
        photo: Photo,
        boxes: Vec<ThingBox>,
    ) -> Result<Vec<Photo>, PhotoEditError> {
        run(move || {
            let (decoder, orientation) = open(&photo)?;
            let image = decode(decoder, orientation)?;
            boxes
                .into_iter()
                .map(|thing| to_photo(crop(&image, thing)))
                .collect()
        })
        .await
    }

    async fn rotate(&self, photo: Photo) -> Result<Photo, PhotoEditError> {
        run(move || {
            let (decoder, orientation) = open(&photo)?;
            to_photo(decode(decoder, orientation)?.rotate90())
        })
        .await
    }
}

fn unusable(err: impl std::fmt::Display) -> PhotoEditError {
    PhotoEditError(err.to_string())
}

// Reads only the start, to refuse a photo that is too large before making room for it.
fn open(photo: &Photo) -> Result<(impl ImageDecoder + '_, Orientation), PhotoEditError> {
    let format = match photo.format() {
        PhotoFormat::Jpeg => ImageFormat::Jpeg,
        PhotoFormat::Png => ImageFormat::Png,
        PhotoFormat::WebP => ImageFormat::WebP,
    };
    let mut reader = ImageReader::with_format(Cursor::new(photo.bytes()), format);
    let mut limits = Limits::no_limits();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unusable)?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        let (width, height) = decoder.dimensions();
        return Err(unusable(format!("{width} x {height} is too large")));
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((decoder, orientation))
}

fn decode(
    decoder: impl ImageDecoder,
    orientation: Orientation,
) -> Result<DynamicImage, PhotoEditError> {
    let mut image = DynamicImage::from_decoder(decoder).map_err(unusable)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn crop(image: &DynamicImage, thing: ThingBox) -> DynamicImage {
    let span = |start: f64, end: f64, length: u32| {
        let edge = |at: f64| (at * f64::from(length)).round() as u32;
        let first = edge(start).min(length - 1);
        (first, edge(end).clamp(first + 1, length) - first)
    };
    let (x, width) = span(thing.left(), thing.right(), image.width());
    let (y, height) = span(thing.top(), thing.bottom(), image.height());
    image.crop_imm(x, y, width, height)
}

fn to_photo(mut image: DynamicImage) -> Result<Photo, PhotoEditError> {
    if image.width().max(image.height()) > MAX_EDGE {
        image = image.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Triangle);
    }
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
        .encode_image(&on_white(image))
        .map_err(unusable)?;
    Ok(Photo::from_stored(PhotoFormat::Jpeg, bytes))
}

// JPEG has no transparency, so clear areas would otherwise turn black.
fn on_white(image: DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.into_rgb8();
    }
    let image = image.into_rgba8();
    RgbImage::from_fn(image.width(), image.height(), |x, y| {
        let [red, green, blue, alpha] = image.get_pixel(x, y).0;
        let blend = |channel: u8| {
            let (channel, alpha) = (u16::from(channel), u16::from(alpha));
            ((channel * alpha + 255 * (255 - alpha)) / 255) as u8
        };
        image::Rgb([blend(red), blend(green), blend(blue)])
    })
}
