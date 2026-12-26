#![forbid(unsafe_code)]

//! Pointer, touch, keyboard, and coordinate normalization from Windows viewport to Android space.

/// Maps a window cursor coordinate into normalized `[0.0, 1.0]` coordinates inside the video rect.
/// Returns `None` when the pointer is outside the rendered video surface (e.g. letterbox area).
pub fn normalize_pointer(
    cursor_x: f32,
    cursor_y: f32,
    vp_x: f32,
    vp_y: f32,
    vp_w: f32,
    vp_h: f32,
) -> Option<(f32, f32)> {
    if vp_w <= 0.0 || vp_h <= 0.0 {
        return None;
    }
    let rel_x = (cursor_x - vp_x) / vp_w;
    let rel_y = (cursor_y - vp_y) / vp_h;
    if (0.0..=1.0).contains(&rel_x) && (0.0..=1.0).contains(&rel_y) {
        Some((rel_x, rel_y))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_pointer_inside_letterboxed_viewport() {
        let pt = normalize_pointer(960.0, 540.0, 717.0, 0.0, 486.0, 1080.0);
        let (x, y) = pt.expect("inside phone area");
        assert!((x - 0.5).abs() < 0.01);
        assert!((y - 0.5).abs() < 0.01);
    }

    #[test]
    fn ignores_pointer_in_letterbox_margin() {
        assert_eq!(normalize_pointer(100.0, 540.0, 717.0, 0.0, 486.0, 1080.0), None);
    }
}
