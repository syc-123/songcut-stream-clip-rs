//! The project cover (common.py `cover_image`): decoded and cropped like the browser preview.

use serde_json::Value;
use songcut_core::py;

use crate::image::{data_uri_bytes, Filter, Image};

/// Side of the square cover every theme starts from.
pub const COVER_SIZE: u32 = 643;

/// Decode the project cover and apply the crop chosen in the cover editor (`coverTransform`).
pub fn cover_image(data_uri: &str, transform: Option<&Value>) -> Option<Image> {
    if !data_uri.contains(',') {
        return None;
    }
    let artwork = Image::decode(&data_uri_bytes(data_uri)?)?;
    // Python: `if not transform` — a missing or empty transform means "centre and fill".
    let Some(transform) = transform.filter(|value| py::truthy(value)) else {
        return Some(artwork.fit(COVER_SIZE, COVER_SIZE, Filter::Lanczos));
    };
    let finite = |key: &str, default: f64| {
        let value = match transform {
            Value::Object(map) => map.get(key),
            _ => None,
        };
        // transform.get(key, default): a present null is float(None) -> the default.
        value.and_then(py::float).filter(|number| number.is_finite()).unwrap_or(default)
    };
    let (width, height) = (f64::from(artwork.width), f64::from(artwork.height));
    let size = f64::from(COVER_SIZE);
    let scale = finite("scale", 1.0).clamp(1.0, 3.0);
    let base = (size / width).max(size / height);
    let crop = size / (base * scale);
    let max_x = (width / crop - 1.0) / 2.0;
    let max_y = (height / crop - 1.0) / 2.0;
    let x = finite("x", 0.0).max(-max_x).min(max_x);
    let y = finite("y", 0.0).max(-max_y).min(max_y);
    let left = width / 2.0 - crop * (0.5 + x);
    let top = height / 2.0 - crop * (0.5 + y);
    Some(artwork.crop(left, top, left + crop, top + crop).resize(COVER_SIZE, COVER_SIZE, Filter::Lanczos, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use serde_json::json;

    fn data_uri(image: &Image) -> String {
        let encoded = base64::engine::general_purpose::STANDARD.encode(image.encode_png());
        format!("data:image/png;base64,{encoded}")
    }

    /// Red cover with a blue top-left quarter: rotation and crops change pixels.
    fn split_cover() -> String {
        let mut image = Image::filled(300, 300, [0xd0, 0x2c, 0x20, 255]);
        for y in 0..=140 {
            for x in 0..=140 {
                image.put_pixel(x, y, [0x23, 0x3d, 0x91, 255]);
            }
        }
        data_uri(&image)
    }

    #[test]
    fn cover_transform_changes_the_crop() {
        let centered = cover_image(&split_cover(), None).unwrap();
        let shifted = cover_image(&split_cover(), Some(&json!({"x": 1, "y": 0, "scale": 3}))).unwrap();
        assert_eq!((centered.width, centered.height), (COVER_SIZE, COVER_SIZE));
        assert_eq!((shifted.width, shifted.height), (COVER_SIZE, COVER_SIZE));
        assert_ne!(centered.data, shifted.data);
        // An empty transform behaves like none.
        assert_eq!(cover_image(&split_cover(), Some(&json!({}))).unwrap(), centered);
    }

    #[test]
    fn bad_data_is_no_cover() {
        assert!(cover_image("", None).is_none());
        assert!(cover_image("data:image/png;base64,@@", None).is_none());
        assert!(cover_image("data:image/png;base64,aGVsbG8=", None).is_none());
    }
}
