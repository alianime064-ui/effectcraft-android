//! Touch ergonomics and multi-finger gesture translation for phones and tablets.
//!
//! EffectCraft's shared panels rely heavily on secondary-click context menus (layer switches,
//! keyframe interpolation, Project items, Render Queue rows) and keyboard Undo/Redo. On touch
//! screens:
//! - Holding one finger steady for [`LONG_PRESS_SECS`] without dragging synthesizes a secondary
//!   click (`PointerButton::Secondary`) at that position. Moving beyond [`SLOP_POINTS`] cancels
//!   the hold immediately so scrubbing the playhead, dragging layers, and panning the viewer
//!   work without interference.
//! - A quick two-finger tap triggers Undo (`edit.undo`).
//! - A quick three-finger tap triggers Redo (`edit.redo`).

use std::collections::HashMap;

/// Hold duration before a stationary single-finger press becomes a secondary click.
pub const LONG_PRESS_SECS: f64 = 0.48;
/// Maximum finger drift (logical points) allowed during a long-press or multi-finger tap.
pub const SLOP_POINTS: f32 = 14.0;
/// Maximum duration of a two-finger or three-finger tap gesture.
pub const MULTI_TAP_MAX_SECS: f64 = 0.28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchAction {
    Undo,
    Redo,
}

#[derive(Clone, Copy, Debug)]
struct ActiveFinger {
    start_pos: egui::Pos2,
    last_pos: egui::Pos2,
}

#[derive(Default)]
pub struct TouchTranslator {
    fingers: HashMap<u64, ActiveFinger>,
    gesture_started_at: Option<f64>,
    peak_fingers: usize,
    moved_beyond_slop: bool,
    long_press_fired: bool,
    zoom_initialized: bool,
}

impl TouchTranslator {
    /// Apply a sensible initial zoom factor on compact high-density screens once per launch,
    /// leaving Settings ▸ Appearance UI scaling in full control afterwards.
    pub fn ensure_comfortable_scale(&mut self, ctx: &egui::Context, raw_input: &egui::RawInput) {
        if self.zoom_initialized {
            return;
        }
        let Some(rect) = raw_input.screen_rect else { return };
        self.zoom_initialized = true;
        // Phones in landscape typically report ~360–430 logical points vertically; nudging zoom
        // slightly upward keeps menu headers and timeline icons comfortable to tap without
        // collapsing multi-column docks on tablets (>= 600 logical pt short edge).
        let short_edge = rect.width().min(rect.height());
        if short_edge > 0.0 && short_edge < 440.0 {
            ctx.set_zoom_factor(1.1);
        }
    }

    /// Inspect `raw_input` touch events, emit synthetic secondary-click events on long-press,
    /// and return an optional Undo/Redo action when a multi-finger tap completes.
    pub fn step(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput, now: f64) -> Option<TouchAction> {
        let mut completed_action = None;

        for event in &raw_input.events {
            let egui::Event::Touch { device_id: _, id, phase, pos, force: _ } = *event else {
                continue;
            };
            match phase {
                egui::TouchPhase::Start => {
                    if self.fingers.is_empty() {
                        self.gesture_started_at = Some(now);
                        self.peak_fingers = 0;
                        self.moved_beyond_slop = false;
                        self.long_press_fired = false;
                    }
                    self.fingers.insert(id.0, ActiveFinger { start_pos: pos, last_pos: pos });
                    self.peak_fingers = self.peak_fingers.max(self.fingers.len());
                }
                egui::TouchPhase::Move => {
                    if let Some(finger) = self.fingers.get_mut(&id.0) {
                        finger.last_pos = pos;
                        if finger.start_pos.distance(pos) > SLOP_POINTS {
                            self.moved_beyond_slop = true;
                        }
                    }
                }
                egui::TouchPhase::End => {
                    if let Some(finger) = self.fingers.remove(&id.0)
                        && finger.start_pos.distance(pos) > SLOP_POINTS
                    {
                        self.moved_beyond_slop = true;
                    }
                    if self.fingers.is_empty() {
                        if let Some(started) = self.gesture_started_at.take() {
                            let elapsed = (now - started).max(0.0);
                            if !self.moved_beyond_slop && !self.long_press_fired && elapsed <= MULTI_TAP_MAX_SECS {
                                completed_action = match self.peak_fingers {
                                    2 => Some(TouchAction::Undo),
                                    3 => Some(TouchAction::Redo),
                                    _ => None,
                                };
                            }
                        }
                        self.peak_fingers = 0;
                    }
                }
                egui::TouchPhase::Cancel => {
                    self.fingers.clear();
                    self.gesture_started_at = None;
                    self.peak_fingers = 0;
                    self.moved_beyond_slop = true;
                }
            }
        }

        // Single-finger stationary hold -> synthesize Secondary click once, and schedule a repaint
        // at the threshold while the finger is still down so a motionless hold fires on time.
        if self.fingers.len() == 1
            && self.peak_fingers == 1
            && !self.moved_beyond_slop
            && !self.long_press_fired
            && let Some(started) = self.gesture_started_at
            && let Some(finger) = self.fingers.values().next().copied()
        {
            let elapsed = (now - started).max(0.0);
            if elapsed >= LONG_PRESS_SECS {
                self.long_press_fired = true;
                let pos = finger.last_pos;
                // Release the primary press egui inferred from TouchPhase::Start before opening
                // the context menu with Secondary press + release.
                raw_input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                raw_input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
                raw_input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
            } else {
                let remaining = (LONG_PRESS_SECS - elapsed).max(0.01);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
            }
        }

        completed_action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(id: u64, phase: egui::TouchPhase, pos: egui::Pos2) -> egui::Event {
        egui::Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(id),
            phase,
            pos,
            force: None,
        }
    }

    #[test]
    fn stationary_hold_emits_secondary_click() {
        let ctx = egui::Context::default();
        let mut tr = TouchTranslator::default();
        let p = egui::pos2(120.0, 200.0);

        let mut input = egui::RawInput { events: vec![touch(1, egui::TouchPhase::Start, p)], ..Default::default() };
        assert_eq!(tr.step(&ctx, &mut input, 1.0), None);
        assert_eq!(input.events.len(), 1);

        let mut hold = egui::RawInput::default();
        assert_eq!(tr.step(&ctx, &mut hold, 1.0 + LONG_PRESS_SECS + 0.02), None);
        assert!(hold.events.iter().any(|e| matches!(
            e,
            egui::Event::PointerButton { button: egui::PointerButton::Secondary, pressed: true, .. }
        )));
    }

    #[test]
    fn dragging_cancels_long_press() {
        let ctx = egui::Context::default();
        let mut tr = TouchTranslator::default();

        let mut start = egui::RawInput { events: vec![touch(1, egui::TouchPhase::Start, egui::pos2(50.0, 50.0))], ..Default::default() };
        let _ = tr.step(&ctx, &mut start, 0.0);

        let mut drag = egui::RawInput { events: vec![touch(1, egui::TouchPhase::Move, egui::pos2(90.0, 50.0))], ..Default::default() };
        let _ = tr.step(&ctx, &mut drag, 0.1);

        let mut later = egui::RawInput::default();
        let _ = tr.step(&ctx, &mut later, 1.0);
        assert!(later.events.is_empty());
    }

    #[test]
    fn two_and_three_finger_taps_trigger_undo_and_redo() {
        let ctx = egui::Context::default();
        let mut tr = TouchTranslator::default();

        let mut down = egui::RawInput {
            events: vec![
                touch(1, egui::TouchPhase::Start, egui::pos2(100.0, 100.0)),
                touch(2, egui::TouchPhase::Start, egui::pos2(160.0, 100.0)),
            ],
            ..Default::default()
        };
        assert_eq!(tr.step(&ctx, &mut down, 2.0), None);

        let mut up = egui::RawInput {
            events: vec![
                touch(1, egui::TouchPhase::End, egui::pos2(102.0, 100.0)),
                touch(2, egui::TouchPhase::End, egui::pos2(160.0, 101.0)),
            ],
            ..Default::default()
        };
        assert_eq!(tr.step(&ctx, &mut up, 2.12), Some(TouchAction::Undo));

        let mut down3 = egui::RawInput {
            events: vec![
                touch(1, egui::TouchPhase::Start, egui::pos2(100.0, 100.0)),
                touch(2, egui::TouchPhase::Start, egui::pos2(150.0, 100.0)),
                touch(3, egui::TouchPhase::Start, egui::pos2(200.0, 100.0)),
            ],
            ..Default::default()
        };
        assert_eq!(tr.step(&ctx, &mut down3, 3.0), None);

        let mut up3 = egui::RawInput {
            events: vec![
                touch(1, egui::TouchPhase::End, egui::pos2(100.0, 100.0)),
                touch(2, egui::TouchPhase::End, egui::pos2(150.0, 100.0)),
                touch(3, egui::TouchPhase::End, egui::pos2(200.0, 100.0)),
            ],
            ..Default::default()
        };
        assert_eq!(tr.step(&ctx, &mut up3, 3.15), Some(TouchAction::Redo));
    }
}
