//! Android soft-keyboard (IME) synchronization.
//!
//! `winit`'s `native-activity` backend does not automatically raise or dismiss Android's soft
//! keyboard when an `egui` text field gains focus. Watching `ctx.wants_keyboard_input()` edges
//! brings the keyboard up whenever the user taps a layer name, search filter, numeric scrub box,
//! or text layer on canvas, and hides it cleanly once focus leaves.

use android_activity::AndroidApp;

#[derive(Default)]
pub struct ImeController {
    visible: bool,
}

impl ImeController {
    pub fn sync(&mut self, android_app: &AndroidApp, ctx: &egui::Context) {
        let want = ctx.egui_wants_keyboard_input();
        if want == self.visible {
            return;
        }
        self.visible = want;
        if want {
            android_app.show_soft_input(true);
        } else {
            android_app.hide_soft_input(true);
        }
    }
}
