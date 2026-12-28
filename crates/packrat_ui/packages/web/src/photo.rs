//! Shrinks photos before upload and shows ones fetched through the API client.
use dioxus::html::FileData;
use dioxus::prelude::*;

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const MAX_EDGE: u32 = 1600;

#[cfg(target_arch = "wasm32")]
const JPEG_QUALITY: f64 = 0.85;

/// A photo ready to upload or display.
#[derive(Clone)]
pub struct Photo {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn shrunk_size(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= MAX_EDGE {
        return (width, height);
    }
    let scale = |edge: u32| {
        let scaled = f64::from(edge) * f64::from(MAX_EDGE) / f64::from(longest);
        (scaled.round() as u32).max(1)
    };
    (scale(width), scale(height))
}

/// Redraws the photo as a smaller JPEG, which leaves its metadata behind.
#[cfg(target_arch = "wasm32")]
pub async fn shrink(file: &FileData) -> Result<Photo, String> {
    use dioxus::web::WebFileExt;

    let file = file.get_web_file().ok_or("could not open the photo")?;
    let bytes = browser::redraw_as_jpeg(&file).await.map_err(|e| {
        dioxus::logger::tracing::warn!("could not shrink the photo: {e:?}");
        "This browser can't read that file as a photo. Try a JPEG, PNG or WebP image."
    })?;
    Ok(Photo {
        media_type: "image/jpeg".into(),
        bytes,
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn shrink(_file: &FileData) -> Result<Photo, String> {
    Err("Photos can only be added from a browser.".into())
}

/// A `blob:` URL that lasts as long as this value.
#[derive(PartialEq)]
pub struct ObjectUrl(String);

impl ObjectUrl {
    #[cfg(target_arch = "wasm32")]
    pub fn new(photo: &Photo) -> Result<Self, String> {
        browser::object_url(photo)
            .map(Self)
            .map_err(|_| "could not show the photo".into())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(_photo: &Photo) -> Result<Self, String> {
        Err("Photos can only be shown in a browser.".into())
    }

    #[cfg(target_arch = "wasm32")]
    pub fn of_file(file: &FileData) -> Option<Self> {
        use dioxus::web::WebFileExt;

        let file = file.get_web_file()?;
        web_sys::Url::create_object_url_with_blob(&file)
            .ok()
            .map(Self)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn of_file(_file: &FileData) -> Option<Self> {
        None
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Empties a clicked file input, which otherwise ignores the file it was last given.
#[cfg(target_arch = "wasm32")]
pub fn empty_file_input(evt: MouseEvent) {
    use dioxus::web::WebEventExt;
    use wasm_bindgen::JsCast;

    let input = evt
        .as_web_event()
        .target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok());
    if let Some(input) = input {
        input.set_value("");
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn empty_file_input(_evt: MouseEvent) {}

#[cfg(target_arch = "wasm32")]
impl Drop for ObjectUrl {
    fn drop(&mut self) {
        let _ = web_sys::Url::revoke_object_url(&self.0);
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use js_sys::{Array, Reflect, Uint8Array};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{
        Blob, BlobPropertyBag, File, ImageBitmap, ImageEncodeOptions, OffscreenCanvas,
        OffscreenCanvasRenderingContext2d, Url,
    };

    use super::{shrunk_size, Photo, JPEG_QUALITY};

    pub async fn redraw_as_jpeg(file: &File) -> Result<Vec<u8>, JsValue> {
        let window = web_sys::window().ok_or("no window")?;
        let bitmap: ImageBitmap = JsFuture::from(window.create_image_bitmap_with_blob(file)?)
            .await?
            .dyn_into()?;
        let canvas = draw(&bitmap);
        bitmap.close();

        let options = ImageEncodeOptions::new();
        options.set_type("image/jpeg");
        options.set_quality(JPEG_QUALITY);
        let blob: Blob = JsFuture::from(canvas?.convert_to_blob_with_options(&options)?)
            .await?
            .dyn_into()?;
        let buffer = JsFuture::from(blob.array_buffer()).await?;
        Ok(Uint8Array::new(&buffer).to_vec())
    }

    fn draw(bitmap: &ImageBitmap) -> Result<OffscreenCanvas, JsValue> {
        let (width, height) = shrunk_size(bitmap.width(), bitmap.height());
        let canvas = OffscreenCanvas::new(width, height)?;
        let context: OffscreenCanvasRenderingContext2d = canvas
            .get_context("2d")?
            .ok_or("no canvas context")?
            .dyn_into()?;
        let (width, height) = (f64::from(width), f64::from(height));
        // JPEG has no transparency, so clear areas would otherwise turn black.
        context.set_fill_style_str("white");
        context.fill_rect(0.0, 0.0, width, height);
        Reflect::set(&context, &"imageSmoothingQuality".into(), &"high".into())?;
        context.draw_image_with_image_bitmap_and_dw_and_dh(bitmap, 0.0, 0.0, width, height)?;
        Ok(canvas)
    }

    pub fn object_url(photo: &Photo) -> Result<String, JsValue> {
        let parts = Array::of1(&Uint8Array::from(photo.bytes.as_slice()));
        let options = BlobPropertyBag::new();
        options.set_type(&photo.media_type);
        let blob = Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
        Url::create_object_url_with_blob(&blob)
    }
}

#[cfg(test)]
mod tests {
    use super::shrunk_size;

    #[test]
    fn shrinks_the_longest_edge_to_1600_and_keeps_the_shape() {
        assert_eq!(shrunk_size(4000, 3000), (1600, 1200));
        assert_eq!(shrunk_size(3000, 4000), (1200, 1600));
        assert_eq!(shrunk_size(20_000, 1), (1600, 1));
    }

    #[test]
    fn never_enlarges_a_small_photo() {
        assert_eq!(shrunk_size(640, 480), (640, 480));
        assert_eq!(shrunk_size(1600, 1600), (1600, 1600));
    }
}
