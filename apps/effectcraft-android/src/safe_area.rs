//! Display-cutout, status-bar, navigation-bar, and IME safe-area inset handling.
//!
//! Android's fullscreen window spans camera cutouts and remains full-height when the soft keyboard
//! slides over the bottom half of the display. Intersecting `raw_input.screen_rect` with
//! [`AndroidApp::content_rect`] keeps the menu bar clear of punch-hole cameras and reflows bottom
//! panels above the open keyboard.

use android_activity::AndroidApp;

pub fn apply_insets(android_app: &AndroidApp, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    let Some(screen) = raw_input.screen_rect else { return };
    let content = android_app.content_rect();
    if content.right <= content.left || content.bottom <= content.top {
        return;
    }

    let ppp = raw_input.viewport().native_pixels_per_point.unwrap_or_else(|| ctx.pixels_per_point()).max(0.5);
    let safe = egui::Rect::from_min_max(
        egui::pos2(content.left as f32 / ppp, content.top as f32 / ppp),
        egui::pos2(content.right as f32 / ppp, content.bottom as f32 / ppp),
    );
    let clipped = screen.intersect(safe);
    // Guard against transient degenerate rects during orientation changes.
    if clipped.width() >= 160.0 && clipped.height() >= 120.0 {
        raw_input.screen_rect = Some(clipped);
    }
}
