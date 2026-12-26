//! Direct3D 11 / DXGI zero-copy compositor and aspect-ratio viewport math.

pub mod d3d11;

use shunt_core::AspectMode;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresentConfig {
    pub allow_tearing: bool,
    pub max_frame_latency: u32,
}

impl Default for PresentConfig {
    fn default() -> Self {
        Self {
            allow_tearing: true,
            max_frame_latency: 1,
        }
    }
}

/// Computes the exact destination rectangle for `Fit`, `Fill`, or `PixelPerfect` scaling.
pub fn compute_viewport(
    window_w: f32,
    window_h: f32,
    video_w: f32,
    video_h: f32,
    mode: AspectMode,
) -> ViewportRect {
    if window_w <= 0.0 || window_h <= 0.0 || video_w <= 0.0 || video_h <= 0.0 {
        return ViewportRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
    }

    match mode {
        AspectMode::Fit => {
            let scale = (window_w / video_w).min(window_h / video_h);
            let width = video_w * scale;
            let height = video_h * scale;
            ViewportRect {
                x: (window_w - width) * 0.5,
                y: (window_h - height) * 0.5,
                width,
                height,
            }
        }
        AspectMode::Fill => {
            let scale = (window_w / video_w).max(window_h / video_h);
            let width = video_w * scale;
            let height = video_h * scale;
            ViewportRect {
                x: (window_w - width) * 0.5,
                y: (window_h - height) * 0.5,
                width,
                height,
            }
        }
        AspectMode::PixelPerfect => ViewportRect {
            x: (window_w - video_w) * 0.5,
            y: (window_h - video_h) * 0.5,
            width: video_w,
            height: video_h,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_mode_centers_portrait_phone_inside_landscape_laptop() {
        let vp = compute_viewport(1920.0, 1080.0, 1080.0, 2400.0, AspectMode::Fit);
        assert!((vp.height - 1080.0).abs() < 0.01);
        assert!((vp.width - 486.0).abs() < 0.01);
        assert!((vp.x - 717.0).abs() < 0.01);
        assert!((vp.y - 0.0).abs() < 0.01);
    }

    #[test]
    fn fill_mode_covers_entire_window() {
        let vp = compute_viewport(1920.0, 1080.0, 1080.0, 2400.0, AspectMode::Fill);
        assert!(vp.width >= 1920.0);
        assert!(vp.height >= 1080.0);
    }
}
