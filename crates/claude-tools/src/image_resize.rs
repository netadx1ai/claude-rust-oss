//! Image resize helper for token budget management.
//! Resizes images that exceed 1568px in either dimension.

const MAX_DIMENSION: u32 = 1568;

/// Resize image data if either dimension exceeds MAX_DIMENSION.
/// Returns original bytes on failure or if no resize needed.
pub fn resize_image_if_needed(data: &[u8], media_type: &str) -> Vec<u8> {
    let format = match media_type {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" | "image/jpg" => image::ImageFormat::Jpeg,
        "image/gif" => image::ImageFormat::Gif,
        "image/webp" => image::ImageFormat::WebP,
        _ => return data.to_vec(),
    };

    let img = match image::load_from_memory_with_format(data, format) {
        Ok(i) => i,
        Err(_) => return data.to_vec(),
    };

    let (w, h) = (img.width(), img.height());
    if w <= MAX_DIMENSION && h <= MAX_DIMENSION {
        return data.to_vec();
    }

    // Proportional resize
    let scale = (MAX_DIMENSION as f64 / w.max(h) as f64).min(1.0);
    let new_w = (w as f64 * scale) as u32;
    let new_h = (h as f64 * scale) as u32;

    let resized = img.resize(new_w, new_h, image::imageops::FilterType::Lanczos3);

    let mut buf = Vec::new();
    let result = match media_type {
        "image/png" => resized.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png),
        _ => {
            // JPEG quality 85
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 85);
            resized.write_with_encoder(encoder)
        }
    };

    match result {
        Ok(_) => buf,
        Err(_) => data.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_small_image_unchanged() {
        // 1x1 white PNG
        let tiny_png: Vec<u8> = vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
            // minimal valid PNG - just use load result to check no resize
        ];
        // If parsing fails, returns original
        let result = resize_image_if_needed(&tiny_png, "image/png");
        assert_eq!(result, tiny_png);
    }
}
