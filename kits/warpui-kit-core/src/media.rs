//! Media helpers the chat surfaces needed and every app would otherwise
//! re-state: the mime guess for an attachment, and PNG bytes to a gpui
//! `RenderImage` for an inline image.

use std::sync::Arc;

/// The mime type for a file name, by extension. Unknown extensions are plain
/// text, which is what an attachment the app cannot preview should claim.
pub fn mime_for_path(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        _ => "text/plain",
    }
}

/// Decode PNG bytes into the frame gpui draws. Returns `None` for bytes that
/// are not an image, so a corrupt attachment renders as its name rather than
/// panicking the transcript.
///
/// `gpui::RenderImage` stores BGRA bytes (`RenderImage` is documented "in BGRA
/// format"), while `image` decodes to RGBA. The red and blue channels must be
/// swapped or a red mark draws blue-purple in every bubble and lightbox.
pub fn decode_png_render(png: &[u8]) -> Option<Arc<gpui::RenderImage>> {
    let decoded = image::load_from_memory(png).ok()?;
    let mut rgba = decoded.to_rgba8();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(Arc::new(gpui::RenderImage::new(smallvec::smallvec![
        image::Frame::new(rgba)
    ])))
}

#[cfg(test)]
mod tests {
    use super::decode_png_render;
    use image::{ImageFormat, Rgba, RgbaImage};

    #[test]
    fn decoded_images_are_bgra_for_gpui() {
        let source = RgbaImage::from_pixel(1, 1, Rgba([220, 40, 60, 255]));
        let mut png = Vec::new();
        source
            .write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png)
            .expect("encode png");
        let image = decode_png_render(&png).expect("decode png");
        assert_eq!(
            image.as_bytes(0).expect("frame bytes"),
            &[60, 40, 220, 255],
            "gpui RenderImage expects BGRA; a red pixel must keep red last, not first"
        );
    }
}
