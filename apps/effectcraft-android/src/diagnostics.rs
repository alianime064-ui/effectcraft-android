//! Crash & Bug Reporting System (Opt-in Diagnostics).
//!
//! EffectCraft on Android makes zero network connections. When an unexpected panic or fatal GPU
//! device loss happens, this module writes a sanitized local summary (`last_crash.json`) inside
//! the app's private data directory. On the next launch, an opt-in dialog lets the user inspect
//! the full text, copy it to the clipboard to attach to a bug report, or delete it immediately.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const MAX_BREADCRUMBS: usize = 50;
const REPORT_DIR: &str = "crash_reports";
const LAST_REPORT_FILE: &str = "last_crash.json";

static REPORT_PATH: OnceLock<PathBuf> = OnceLock::new();
static BREADCRUMBS: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiagnosticReport {
    pub app_version: String,
    pub os_summary: String,
    pub cpu_summary: String,
    pub memory_total_mb: Option<u64>,
    pub memory_available_mb: Option<u64>,
    pub timestamp_unix: u64,
    pub kind: String,
    pub message: String,
    pub location: Option<String>,
    pub breadcrumbs: Vec<String>,
}

impl DiagnosticReport {
    /// Format as plain Markdown suitable for pasting into a GitHub issue.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("### EffectCraft Android Diagnostic Report\n\n");
        out.push_str(&format!("- **Version:** `{}`\n", self.app_version));
        out.push_str(&format!("- **System:** `{}`\n", self.os_summary));
        out.push_str(&format!("- **SoC / CPU:** `{}`\n", self.cpu_summary));
        if let (Some(avail), Some(total)) = (self.memory_available_mb, self.memory_total_mb) {
            out.push_str(&format!("- **Memory at event:** `{avail} MiB available / {total} MiB total`\n"));
        }
        out.push_str(&format!("- **Event kind:** `{}`\n", self.kind));
        if let Some(loc) = &self.location {
            out.push_str(&format!("- **Location:** `{loc}`\n"));
        }
        out.push_str(&format!("- **Summary:** `{}`\n\n", self.message));
        if !self.breadcrumbs.is_empty() {
            out.push_str("<details><summary>Recent engine breadcrumbs</summary>\n\n```text\n");
            for line in &self.breadcrumbs {
                out.push_str(line);
                out.push('\n');
            }
            out.push_str("```\n</details>\n");
        }
        out
    }
}

/// Interactive state for the next-launch opt-in modal.
pub struct OptInPrompt {
    report_file: PathBuf,
    report: DiagnosticReport,
    copied_notice: bool,
    show_raw: bool,
}

impl OptInPrompt {
    pub fn load_pending(data_dir: Option<&Path>) -> Option<Self> {
        let file = data_dir?.join(REPORT_DIR).join(LAST_REPORT_FILE);
        let bytes = std::fs::read(&file).ok()?;
        let report: DiagnosticReport = serde_json::from_slice(&bytes).ok()?;
        Some(Self { report_file: file, report, copied_notice: false, show_raw: false })
    }

    fn delete_file(&self) {
        let _ = std::fs::remove_file(&self.report_file);
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn ring() -> &'static Mutex<VecDeque<String>> {
    BREADCRUMBS.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_BREADCRUMBS)))
}

fn push_into_ring(ring: &mut VecDeque<String>, entry: String) {
    if ring.len() >= MAX_BREADCRUMBS {
        ring.pop_front();
    }
    ring.push_back(entry);
}

/// Record a short stage breadcrumb (do not pass user file names or paths).
pub fn add_breadcrumb(msg: impl Into<String>) {
    let stamped = format!("[{}] {}", unix_seconds(), msg.into());
    if let Ok(mut guard) = ring().lock() {
        push_into_ring(&mut guard, stamped);
    }
}

fn snapshot_breadcrumbs() -> Vec<String> {
    match ring().lock() {
        Ok(guard) => guard.iter().cloned().collect(),
        Err(poisoned) => poisoned.into_inner().iter().cloned().collect(),
    }
}

fn build_report(kind: &str, message: String, location: Option<String>) -> DiagnosticReport {
    let mem = effectcraft_engine::sysinfo::memory();
    DiagnosticReport {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os_summary: effectcraft_engine::sysinfo::os_version(),
        cpu_summary: effectcraft_engine::sysinfo::cpu_name().unwrap_or_else(|| std::env::consts::ARCH.to_string()),
        memory_total_mb: mem.map(|m| m.total >> 20),
        memory_available_mb: mem.map(|m| m.available >> 20),
        timestamp_unix: unix_seconds(),
        kind: kind.to_string(),
        message,
        location,
        breadcrumbs: snapshot_breadcrumbs(),
    }
}

fn persist_report(report: &DiagnosticReport) {
    let Some(path) = REPORT_PATH.get() else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec_pretty(report) {
        let _ = std::fs::write(path, json);
    }
}

/// Install the local panic recorder. Any previous report is read first via [`OptInPrompt::load_pending`].
pub fn init(data_dir: Option<PathBuf>) {
    if let Some(dir) = data_dir {
        let _ = REPORT_PATH.set(dir.join(REPORT_DIR).join(LAST_REPORT_FILE));
    }

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "non-string panic payload".to_string()
        };
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        log::error!("panic recorded ({}): {payload}", location.as_deref().unwrap_or("unknown"));
        persist_report(&build_report("panic", payload, location));
        previous(info);
    }));
}

/// Record a fatal Vulkan/GLES device loss so the user can inspect what happened on next launch.
pub fn record_gpu_loss(reason: &str) {
    persist_report(&build_report("gpu_device_lost", reason.to_string(), None));
}

/// Draw the opt-in diagnostics review window if a previous crash report is waiting.
/// Returns `true` while the dialog stays open, `false` once the user dismisses it.
pub fn draw_opt_in_modal(ctx: &egui::Context, slot: &mut Option<OptInPrompt>) -> bool {
    let Some(prompt) = slot.as_mut() else { return false };
    let mut keep_open = true;
    let mut should_dismiss = false;

    egui::Window::new("Crash & Bug Reporting System (Opt-in Diagnostics)")
        .collapsible(false)
        .resizable(true)
        .default_width(460.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .open(&mut keep_open)
        .show(ctx, |ui| {
            ui.label(
                "EffectCraft closed unexpectedly during an earlier session. Nothing is ever sent automatically — \
                 this app has no network permission. If you want to report the problem, copy the diagnostic \
                 summary below and paste it into a bug report.",
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.strong("Event:");
                ui.monospace(&prompt.report.kind);
                if let Some(loc) = &prompt.report.location {
                    ui.strong("at");
                    ui.monospace(loc);
                }
            });
            ui.label(egui::RichText::new(&prompt.report.message).monospace());
            ui.add_space(6.0);

            ui.checkbox(&mut prompt.show_raw, "Preview full report before copying");
            if prompt.show_raw {
                let text = prompt.report.to_markdown();
                egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                    let mut preview = text.as_str();
                    ui.add(egui::TextEdit::multiline(&mut preview).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                });
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Copy Diagnostic Report").clicked() {
                    ctx.copy_text(prompt.report.to_markdown());
                    prompt.copied_notice = true;
                }
                if ui.button("Dismiss & Delete Report").clicked() {
                    should_dismiss = true;
                }
                if prompt.copied_notice {
                    ui.label("Copied to clipboard.");
                }
            });
        });

    if !keep_open || should_dismiss {
        if let Some(done) = slot.take() {
            done.delete_file();
        }
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breadcrumb_ring_caps_at_limit() {
        let mut q = VecDeque::new();
        for i in 0..(MAX_BREADCRUMBS + 12) {
            push_into_ring(&mut q, format!("step-{i}"));
        }
        assert_eq!(q.len(), MAX_BREADCRUMBS);
        assert_eq!(q.front().map(String::as_str), Some("step-12"));
    }

    #[test]
    fn markdown_report_contains_core_fields() {
        let r = DiagnosticReport {
            app_version: "0.26.0".into(),
            os_summary: "Android 15 (aarch64)".into(),
            cpu_summary: "SM8550".into(),
            memory_total_mb: Some(12288),
            memory_available_mb: Some(6144),
            timestamp_unix: 1_700_000_000,
            kind: "panic".into(),
            message: "test assertion".into(),
            location: Some("src/lib.rs:42:5".into()),
            breadcrumbs: vec!["[1700000000] engine starting".into()],
        };
        let md = r.to_markdown();
        assert!(md.contains("0.26.0"));
        assert!(md.contains("Android 15"));
        assert!(md.contains("6144 MiB available / 12288 MiB total"));
        assert!(md.contains("src/lib.rs:42:5"));
    }
}
