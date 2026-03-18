//! Animation state for the TUI.
//!
//! Centralizes shimmer, cursor blink, overlay transitions, and progress bar
//! state. The `tick()` method is called every frame (~33ms at 30 FPS).

use ratatui::style::Color;

/// Frames per second (must match events.rs TICK_RATE).
#[allow(dead_code)]
const FPS: u32 = 30;

/// Cursor blink period in frames (~500ms at 30 FPS = 15 frames).
const CURSOR_BLINK_FRAMES: u32 = 15;

/// Overlay transition duration in frames (~100ms at 30 FPS = 3 frames).
const OVERLAY_TRANSITION_FRAMES: u8 = 3;

/// Shimmer cycle period in frames (~2 seconds = 60 frames).
const SHIMMER_CYCLE_FRAMES: u32 = 60;

/// Centralized animation state, ticked once per frame.
#[derive(Debug, Clone)]
pub struct AnimationState {
    /// Monotonically increasing frame counter (wraps at u32::MAX).
    pub frame: u32,
    /// Shimmer phase 0.0..1.0 (sinusoidal cycle).
    pub shimmer_phase: f32,
    /// Whether the cursor is currently visible.
    pub cursor_visible: bool,
    /// Frame counter for cursor blink (resets on keypress).
    cursor_blink_counter: u32,
    /// Overlay transition progress: 0 = closed, OVERLAY_TRANSITION_FRAMES = fully open.
    pub overlay_transition: u8,
    /// Whether an overlay is currently opening (true) or closing (false).
    pub overlay_opening: bool,
}

impl Default for AnimationState {
    fn default() -> Self {
        Self {
            frame: 0,
            shimmer_phase: 0.0,
            cursor_visible: true,
            cursor_blink_counter: 0,
            overlay_transition: 0,
            overlay_opening: false,
        }
    }
}

impl AnimationState {
    /// Advance all animations by one frame. Returns `true` if any visual state changed.
    pub fn tick(&mut self) -> bool {
        let mut changed = false;
        self.frame = self.frame.wrapping_add(1);

        // Shimmer phase: triangle wave 0→1→0 over SHIMMER_CYCLE_FRAMES
        let cycle_pos = (self.frame % SHIMMER_CYCLE_FRAMES) as f32 / SHIMMER_CYCLE_FRAMES as f32;
        let new_phase = 1.0 - (2.0 * cycle_pos - 1.0).abs();
        if (new_phase - self.shimmer_phase).abs() > 0.01 {
            self.shimmer_phase = new_phase;
            changed = true;
        }

        // Cursor blink
        self.cursor_blink_counter += 1;
        if self.cursor_blink_counter >= CURSOR_BLINK_FRAMES {
            self.cursor_blink_counter = 0;
            self.cursor_visible = !self.cursor_visible;
            changed = true;
        }

        // Overlay transition
        if self.overlay_opening && self.overlay_transition < OVERLAY_TRANSITION_FRAMES {
            self.overlay_transition += 1;
            changed = true;
        } else if !self.overlay_opening && self.overlay_transition > 0 {
            self.overlay_transition -= 1;
            changed = true;
        }

        changed
    }

    /// Interpolate between base and shimmer colors based on current shimmer phase.
    pub fn shimmer_color(&self, base: Color, shimmer: Color) -> Color {
        interpolate_color(base, shimmer, self.shimmer_phase)
    }

    /// Whether the cursor should be drawn this frame.
    pub fn cursor_should_show(&self) -> bool {
        self.cursor_visible
    }

    /// Reset cursor blink to visible (call on any keypress).
    pub fn reset_cursor_blink(&mut self) {
        self.cursor_visible = true;
        self.cursor_blink_counter = 0;
    }

    /// Begin opening an overlay panel.
    pub fn start_overlay(&mut self) {
        self.overlay_opening = true;
    }

    /// Begin closing an overlay panel.
    pub fn close_overlay(&mut self) {
        self.overlay_opening = false;
    }

    /// Overlay alpha 0.0 (closed) to 1.0 (fully open).
    pub fn overlay_alpha(&self) -> f32 {
        self.overlay_transition as f32 / OVERLAY_TRANSITION_FRAMES as f32
    }

    /// Whether overlay transition is complete (fully open).
    pub fn overlay_fully_open(&self) -> bool {
        self.overlay_transition >= OVERLAY_TRANSITION_FRAMES
    }

    /// Whether overlay is completely closed.
    pub fn overlay_closed(&self) -> bool {
        self.overlay_transition == 0 && !self.overlay_opening
    }

    /// Get the current spinner frame index (0-9, for 10-frame Braille spinner).
    pub fn spinner_frame(&self) -> usize {
        // Spinner should cycle at ~10 FPS (every 3 frames at 30 FPS)
        ((self.frame / 3) % 10) as usize
    }

}

/// Linearly interpolate between two RGB colors. Falls back to `base` if either
/// is not an RGB color.
fn interpolate_color(base: Color, target: Color, t: f32) -> Color {
    match (base, target) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let t = t.clamp(0.0, 1.0);
            let r = (r1 as f32 + (r2 as f32 - r1 as f32) * t) as u8;
            let g = (g1 as f32 + (g2 as f32 - g1 as f32) * t) as u8;
            let b = (b1 as f32 + (b2 as f32 - b1 as f32) * t) as u8;
            Color::Rgb(r, g, b)
        }
        _ => base,
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shimmer_interpolation() {
        let base = Color::Rgb(100, 100, 100);
        let target = Color::Rgb(200, 200, 200);

        // t=0 → base
        let c = interpolate_color(base, target, 0.0);
        assert_eq!(c, Color::Rgb(100, 100, 100));

        // t=1 → target
        let c = interpolate_color(base, target, 1.0);
        assert_eq!(c, Color::Rgb(200, 200, 200));

        // t=0.5 → midpoint
        let c = interpolate_color(base, target, 0.5);
        assert_eq!(c, Color::Rgb(150, 150, 150));
    }

    #[test]
    fn test_shimmer_non_rgb_fallback() {
        let base = Color::Red;
        let target = Color::Blue;
        let c = interpolate_color(base, target, 0.5);
        assert_eq!(c, Color::Red); // Falls back to base
    }

    #[test]
    fn test_cursor_blink_timing() {
        let mut anim = AnimationState::default();
        assert!(anim.cursor_should_show());

        // Tick CURSOR_BLINK_FRAMES times → cursor should toggle
        for _ in 0..CURSOR_BLINK_FRAMES {
            anim.tick();
        }
        assert!(!anim.cursor_should_show());

        // Tick again → toggle back
        for _ in 0..CURSOR_BLINK_FRAMES {
            anim.tick();
        }
        assert!(anim.cursor_should_show());
    }

    #[test]
    fn test_cursor_blink_reset() {
        let mut anim = AnimationState::default();
        for _ in 0..CURSOR_BLINK_FRAMES {
            anim.tick();
        }
        assert!(!anim.cursor_should_show());

        anim.reset_cursor_blink();
        assert!(anim.cursor_should_show());
    }

    #[test]
    fn test_overlay_transition() {
        let mut anim = AnimationState::default();
        assert_eq!(anim.overlay_alpha(), 0.0);

        anim.start_overlay();
        for _ in 0..OVERLAY_TRANSITION_FRAMES as u32 {
            anim.tick();
        }
        assert_eq!(anim.overlay_alpha(), 1.0);
        assert!(anim.overlay_fully_open());

        anim.close_overlay();
        for _ in 0..OVERLAY_TRANSITION_FRAMES as u32 {
            anim.tick();
        }
        assert_eq!(anim.overlay_alpha(), 0.0);
        assert!(anim.overlay_closed());
    }

    #[test]
    fn test_spinner_frame_cycles() {
        let mut anim = AnimationState::default();
        let mut seen_frames = std::collections::HashSet::new();
        for _ in 0..100 {
            anim.tick();
            seen_frames.insert(anim.spinner_frame());
        }
        // Should see all 10 frames
        assert_eq!(seen_frames.len(), 10);
    }

}
