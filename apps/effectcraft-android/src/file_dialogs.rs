//! Non-blocking touch file and media picker (`Hooks::file_dialog_async`).
//!
//! Android has no desktop `rfd` portal, and blocking `winit`'s UI thread freezes the surface.
//! Installing [`install_hooks`] routes every `File ▸ Import`, `Open Project`, `Save As`, folder
//! picker, and ScriptUI file dialog into an in-app `egui` modal sheet with one-tap shortcuts to
//! EffectCraft's workspace folders (`Projects`, `Renders`) as well as shared Android media folders
//! (`DCIM`, `Movies`, `Download`, `Pictures`, `Music`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use effectcraft_ui_egui::{DialogDone, EffectcraftApp, FileDialog};

type DialogRequest = (FileDialog, DialogDone);

const SHARED_STORAGE_ROOT: &str = "/storage/emulated/0";

#[derive(Clone, Debug, PartialEq, Eq)]
enum PickerMode {
    OpenFiles { many: bool },
    PickFolder,
    SaveFile { default_ext: String },
}

#[derive(Clone, Debug)]
struct DirEntryRow {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size_bytes: u64,
}

struct ActiveDialog {
    title: String,
    mode: PickerMode,
    exts: Vec<String>,
    allow_all_toggle: bool,
    show_all_files: bool,
    cwd: PathBuf,
    entries: Vec<DirEntryRow>,
    read_error: Option<String>,
    selected: BTreeSet<PathBuf>,
    filter_query: String,
    save_name: String,
    confirm_overwrite: Option<PathBuf>,
    creating_folder: Option<String>,
    done: Option<DialogDone>,
}

/// Queue and state for the non-blocking Android file picker.
pub struct FileDialogHost {
    rx: Receiver<DialogRequest>,
    active: Option<ActiveDialog>,
    projects_dir: PathBuf,
    renders_dir: PathBuf,
    last_open_dir: PathBuf,
}

/// Wire EffectCraft's [`Hooks::file_dialog_async`] to a new [`FileDialogHost`].
pub fn install_hooks(
    app: &mut EffectcraftApp,
    ctx: egui::Context,
    projects_dir: PathBuf,
    renders_dir: PathBuf,
) -> FileDialogHost {
    let (tx, rx) = channel::<DialogRequest>();
    app.hooks.file_dialog_async = Some(Box::new(move |dialog, done| {
        if tx.send((dialog, done)).is_ok() {
            ctx.request_repaint();
        }
    }));

    FileDialogHost {
        rx,
        active: None,
        last_open_dir: projects_dir.clone(),
        projects_dir,
        renders_dir,
    }
}

impl FileDialogHost {
    pub fn is_open(&mut self) -> bool {
        self.poll_requests();
        self.active.is_some()
    }

    pub fn poll_requests(&mut self) {
        if self.active.is_some() {
            return;
        }
        if let Ok((dialog, done)) = self.rx.try_recv() {
            self.active = Some(self.open_state(dialog, done));
        }
    }

    fn open_state(&self, dialog: FileDialog, done: DialogDone) -> ActiveDialog {
        let mut title = String::from("Select File");
        let mut exts: Vec<String> = Vec::new();
        let mut allow_all_toggle = true;
        let mut cwd = self.last_open_dir.clone();
        let mut save_name = String::new();

        let mode = match dialog {
            FileDialog::Open { exts: e, many } => {
                title = if many { "Import Files".into() } else { "Select File".into() };
                exts = normalize_exts(&e);
                let dcim = PathBuf::from(SHARED_STORAGE_ROOT).join("DCIM");
                let dl = PathBuf::from(SHARED_STORAGE_ROOT).join("Download");
                if cwd == self.projects_dir {
                    if dcim.is_dir() {
                        cwd = dcim;
                    } else if dl.is_dir() {
                        cwd = dl;
                    }
                }
                PickerMode::OpenFiles { many }
            }
            FileDialog::OpenProject => {
                title = "Open Project".into();
                exts = vec!["ecproj".into(), "ecprojx".into(), "ec".into(), "aep".into()];
                cwd = self.projects_dir.clone();
                PickerMode::OpenFiles { many: false }
            }
            FileDialog::Folder => {
                title = "Select Folder".into();
                allow_all_toggle = false;
                PickerMode::PickFolder
            }
            FileDialog::Script { label: _, exts: e, any, many, prompt, start } => {
                if !prompt.is_empty() {
                    title = prompt;
                }
                exts = normalize_exts(&e);
                allow_all_toggle = any || exts.is_empty();
                if let Some(dir) = resolve_start_dir(&start) {
                    cwd = dir;
                }
                PickerMode::OpenFiles { many }
            }
            FileDialog::ScriptFolder { prompt, start } => {
                title = if prompt.is_empty() { "Select Folder".into() } else { prompt };
                allow_all_toggle = false;
                if let Some(dir) = resolve_start_dir(&start) {
                    cwd = dir;
                }
                PickerMode::PickFolder
            }
            FileDialog::ScriptSave { default, prompt, label: _, exts: e, any } => {
                title = if prompt.is_empty() { "Save File".into() } else { prompt };
                exts = normalize_exts(&e);
                allow_all_toggle = any;
                let (dir, fname, fallback_ext) = split_default_save(&default, &self.projects_dir);
                cwd = dir;
                save_name = fname;
                let default_ext = exts.first().cloned().unwrap_or(fallback_ext);
                PickerMode::SaveFile { default_ext }
            }
            FileDialog::Save { default, ext, project } => {
                title = if project { "Save Project As".into() } else { "Export / Save File".into() };
                let clean_ext = ext.trim_start_matches('.').to_ascii_lowercase();
                if !clean_ext.is_empty() {
                    exts = vec![clean_ext.clone()];
                }
                let fallback_root = if project { &self.projects_dir } else { &self.renders_dir };
                let (dir, fname, fallback_ext) = split_default_save(&default, fallback_root);
                cwd = dir;
                save_name = fname;
                let default_ext = if !clean_ext.is_empty() {
                    clean_ext
                } else if project {
                    "ecproj".into()
                } else {
                    fallback_ext
                };
                PickerMode::SaveFile { default_ext }
            }
        };

        let mut dlg = ActiveDialog {
            title,
            mode,
            exts,
            allow_all_toggle,
            show_all_files: false,
            cwd,
            entries: Vec::new(),
            read_error: None,
            selected: BTreeSet::new(),
            filter_query: String::new(),
            save_name,
            confirm_overwrite: None,
            creating_folder: None,
            done: Some(done),
        };
        refresh_entries(&mut dlg);
        dlg
    }

    /// Render the active file picker modal if one is open.
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        has_media_permission: bool,
        mut request_media_permission: impl FnMut(),
    ) {
        self.poll_requests();
        let Some(mut dlg) = self.active.take() else { return };

        let mut keep_open = true;
        let mut finish_with: Option<Vec<String>> = None;

        egui::Window::new(&dlg.title)
            .collapsible(false)
            .resizable(true)
            .default_size(egui::vec2(620.0, 420.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .open(&mut keep_open)
            .show(ctx, |ui| {
                // Quick-jump folder bar
                ui.horizontal_wrapped(|ui| {
                    let roots: [(&str, PathBuf); 7] = [
                        ("Projects", self.projects_dir.clone()),
                        ("Renders", self.renders_dir.clone()),
                        ("Camera", PathBuf::from(SHARED_STORAGE_ROOT).join("DCIM")),
                        ("Movies", PathBuf::from(SHARED_STORAGE_ROOT).join("Movies")),
                        ("Downloads", PathBuf::from(SHARED_STORAGE_ROOT).join("Download")),
                        ("Pictures", PathBuf::from(SHARED_STORAGE_ROOT).join("Pictures")),
                        ("Music", PathBuf::from(SHARED_STORAGE_ROOT).join("Music")),
                    ];
                    for (label, target) in roots {
                        let active_root = dlg.cwd.starts_with(&target);
                        if ui.selectable_label(active_root, label).clicked() {
                            let _ = if target == self.projects_dir || target == self.renders_dir {
                                std::fs::create_dir_all(&target)
                            } else {
                                Ok(())
                            };
                            navigate_to(&mut dlg, target);
                        }
                    }
                });

                ui.separator();

                // Shared-storage permission prompt when browsing /storage/emulated/0
                let in_shared = dlg.cwd.starts_with(SHARED_STORAGE_ROOT);
                if in_shared && !has_media_permission {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Grant media permission so Android shows your photos, videos, and audio:");
                        if ui.button("Grant Media Access").clicked() {
                            request_media_permission();
                        }
                        if ui.button("Refresh").clicked() {
                            refresh_entries(&mut dlg);
                        }
                    });
                    ui.separator();
                }

                // Current directory + Up + Search + New Folder
                ui.horizontal(|ui| {
                    let can_up = dlg.cwd.parent().is_some();
                    if ui.add_enabled(can_up, egui::Button::new("Up")).clicked()
                        && let Some(parent) = dlg.cwd.parent().map(Path::to_path_buf)
                    {
                        navigate_to(&mut dlg, parent);
                    }
                    if ui.button("Refresh").clicked() {
                        refresh_entries(&mut dlg);
                    }
                    if ui.button("New Folder").clicked() && dlg.creating_folder.is_none() {
                        dlg.creating_folder = Some(String::from("New Folder"));
                    }
                    ui.monospace(dlg.cwd.to_string_lossy().as_ref());
                });

                if let Some(mut folder_name) = dlg.creating_folder.take() {
                    let mut keep_creating = true;
                    ui.horizontal(|ui| {
                        ui.label("Folder name:");
                        ui.text_edit_singleline(&mut folder_name);
                        if ui.button("Create").clicked() {
                            let clean = folder_name.trim();
                            if !clean.is_empty() && !clean.contains('/') && !clean.contains('\\') {
                                let new_dir = dlg.cwd.join(clean);
                                if std::fs::create_dir_all(&new_dir).is_ok() {
                                    navigate_to(&mut dlg, new_dir);
                                }
                            }
                            keep_creating = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep_creating = false;
                        }
                    });
                    if keep_creating {
                        dlg.creating_folder = Some(folder_name);
                    }
                }

                ui.horizontal(|ui| {
                    ui.label("Search:");
                    ui.add(egui::TextEdit::singleline(&mut dlg.filter_query).desired_width(220.0));
                    if dlg.allow_all_toggle && !dlg.exts.is_empty() {
                        let filter_desc = format!("Show all files (filtering .{})", dlg.exts.join(", ."));
                        if ui.checkbox(&mut dlg.show_all_files, filter_desc).changed() {
                            refresh_entries(&mut dlg);
                        }
                    }
                });

                if let Some(err) = &dlg.read_error {
                    ui.colored_label(egui::Color32::from_rgb(230, 140, 90), format!("Cannot list folder: {err}"));
                }

                ui.separator();

                // Directory listing
                let query = dlg.filter_query.trim().to_ascii_lowercase();
                let mut enter_dir: Option<PathBuf> = None;
                let mut double_clicked_file: Option<PathBuf> = None;

                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for row in &dlg.entries {
                            if !query.is_empty() && !row.name.to_ascii_lowercase().contains(&query) {
                                continue;
                            }
                            if !row.is_dir && matches!(dlg.mode, PickerMode::PickFolder) {
                                continue;
                            }
                            let is_selected = dlg.selected.contains(&row.path);
                            let label = if row.is_dir {
                                format!("[Folder]  {}", row.name)
                            } else {
                                format!("{}   ({})", row.name, format_bytes(row.size_bytes))
                            };
                            let resp = ui.selectable_label(is_selected, label);
                            if resp.clicked() {
                                if row.is_dir {
                                    enter_dir = Some(row.path.clone());
                                } else {
                                    match &dlg.mode {
                                        PickerMode::OpenFiles { many: true } => {
                                            if is_selected {
                                                dlg.selected.remove(&row.path);
                                            } else {
                                                dlg.selected.insert(row.path.clone());
                                            }
                                        }
                                        PickerMode::OpenFiles { many: false } => {
                                            dlg.selected.clear();
                                            dlg.selected.insert(row.path.clone());
                                        }
                                        PickerMode::SaveFile { .. } => {
                                            dlg.save_name.clone_from(&row.name);
                                            dlg.confirm_overwrite = None;
                                        }
                                        PickerMode::PickFolder => {}
                                    }
                                }
                            }
                            if resp.double_clicked() && !row.is_dir && matches!(dlg.mode, PickerMode::OpenFiles { .. }) {
                                double_clicked_file = Some(row.path.clone());
                            }
                        }
                    });

                if let Some(dir) = enter_dir {
                    navigate_to(&mut dlg, dir);
                }
                if let Some(file) = double_clicked_file {
                    finish_with = Some(vec![file.to_string_lossy().into_owned()]);
                }

                ui.separator();

                // Bottom action bar per mode
                match &dlg.mode {
                    PickerMode::OpenFiles { many } => {
                        ui.horizontal(|ui| {
                            let count = dlg.selected.len();
                            let btn_text = if *many && count > 1 {
                                format!("Open {count} Files")
                            } else {
                                String::from("Open")
                            };
                            if ui.add_enabled(count > 0, egui::Button::new(btn_text)).clicked() {
                                finish_with = Some(dlg.selected.iter().map(|p| p.to_string_lossy().into_owned()).collect());
                            }
                            if ui.button("Cancel").clicked() {
                                finish_with = Some(Vec::new());
                            }
                        });
                    }
                    PickerMode::PickFolder => {
                        ui.horizontal(|ui| {
                            if ui.button("Use Current Folder").clicked() {
                                finish_with = Some(vec![dlg.cwd.to_string_lossy().into_owned()]);
                            }
                            if ui.button("Cancel").clicked() {
                                finish_with = Some(Vec::new());
                            }
                        });
                    }
                    PickerMode::SaveFile { default_ext } => {
                        let ext_copy = default_ext.clone();
                        ui.horizontal(|ui| {
                            ui.label("File name:");
                            if ui.add(egui::TextEdit::singleline(&mut dlg.save_name).desired_width(280.0)).changed() {
                                dlg.confirm_overwrite = None;
                            }
                        });
                        if let Some(existing) = dlg.confirm_overwrite.clone() {
                            ui.horizontal(|ui| {
                                ui.colored_label(
                                    egui::Color32::from_rgb(235, 175, 80),
                                    format!(
                                        "{} already exists. Replace it?",
                                        existing.file_name().unwrap_or_default().to_string_lossy()
                                    ),
                                );
                                if ui.button("Replace").clicked() {
                                    finish_with = Some(vec![existing.to_string_lossy().into_owned()]);
                                }
                                if ui.button("Keep Editing").clicked() {
                                    dlg.confirm_overwrite = None;
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                let valid = !dlg.save_name.trim().is_empty();
                                if ui.add_enabled(valid, egui::Button::new("Save")).clicked() {
                                    let resolved = finalize_save_path(&dlg.cwd, &dlg.save_name, &ext_copy);
                                    if resolved.exists() {
                                        dlg.confirm_overwrite = Some(resolved);
                                    } else {
                                        finish_with = Some(vec![resolved.to_string_lossy().into_owned()]);
                                    }
                                }
                                if ui.button("Cancel").clicked() {
                                    finish_with = Some(Vec::new());
                                }
                            });
                        }
                    }
                }
            });

        if !keep_open && finish_with.is_none() {
            finish_with = Some(Vec::new());
        }

        if let Some(paths) = finish_with {
            if !paths.is_empty() {
                self.last_open_dir.clone_from(&dlg.cwd);
            }
            if let Some(done) = dlg.done.take() {
                done(Ok(paths));
            }
            ctx.request_repaint();
        } else {
            self.active = Some(dlg);
        }
    }
}

fn navigate_to(dlg: &mut ActiveDialog, dir: PathBuf) {
    dlg.cwd = dir;
    dlg.selected.clear();
    dlg.confirm_overwrite = None;
    refresh_entries(dlg);
}

fn refresh_entries(dlg: &mut ActiveDialog) {
    dlg.entries.clear();
    dlg.read_error = None;
    let read = match std::fs::read_dir(&dlg.cwd) {
        Ok(r) => r,
        Err(e) => {
            dlg.read_error = Some(e.to_string());
            return;
        }
    };
    for entry in read.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
        if !is_dir && !dlg.show_all_files && !dlg.exts.is_empty() && !matches_extension(&path, &dlg.exts) {
            continue;
        }
        let size_bytes = meta.map_or(0, |m| m.len());
        dlg.entries.push(DirEntryRow { name, path, is_dir, size_bytes });
    }
    dlg.entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())));
}

pub(crate) fn normalize_exts(exts: &[String]) -> Vec<String> {
    exts.iter()
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty() && e != "*")
        .collect()
}

pub(crate) fn matches_extension(path: &Path, exts: &[String]) -> bool {
    if exts.is_empty() {
        return true;
    }
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    exts.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed))
}

pub(crate) fn finalize_save_path(dir: &Path, typed_name: &str, default_ext: &str) -> PathBuf {
    let trimmed = typed_name.trim();
    let candidate = Path::new(trimmed);
    let with_ext = if candidate.extension().is_none() && !default_ext.is_empty() {
        format!("{trimmed}.{default_ext}")
    } else {
        trimmed.to_string()
    };
    dir.join(with_ext)
}

fn resolve_start_dir(start: &str) -> Option<PathBuf> {
    if start.trim().is_empty() {
        return None;
    }
    let p = PathBuf::from(start.trim());
    if p.is_dir() {
        Some(p)
    } else {
        p.parent().filter(|d| d.is_dir()).map(Path::to_path_buf)
    }
}

fn split_default_save(default: &str, fallback_dir: &Path) -> (PathBuf, String, String) {
    let p = Path::new(default.trim());
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let file_name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            if ext.is_empty() {
                String::from("Untitled.ecproj")
            } else {
                format!("Untitled.{ext}")
            }
        });
    let dir = p
        .parent()
        .filter(|d| !d.as_os_str().is_empty() && d.is_dir())
        .map_or_else(|| fallback_dir.to_path_buf(), Path::to_path_buf);
    (dir, file_name, ext)
}

fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * 1024 * 1024;
    if bytes >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    } else if bytes >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB as f64)
    } else if bytes >= KIB {
        format!("{} KB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_filter_is_case_insensitive() {
        let exts = normalize_exts(&[".MP4".into(), "Mov".into(), "*".into()]);
        assert_eq!(exts, vec!["mp4", "mov"]);
        assert!(matches_extension(Path::new("/sdcard/DCIM/CLIP_01.MP4"), &exts));
        assert!(matches_extension(Path::new("/sdcard/Movies/take2.mov"), &exts));
        assert!(!matches_extension(Path::new("/sdcard/Music/song.wav"), &exts));
    }

    #[test]
    fn save_path_appends_missing_extension() {
        let dir = Path::new("/data/projects");
        assert_eq!(finalize_save_path(dir, "Intro Title", "ecproj"), PathBuf::from("/data/projects/Intro Title.ecproj"));
        assert_eq!(finalize_save_path(dir, "Intro Title.ecproj", "ecproj"), PathBuf::from("/data/projects/Intro Title.ecproj"));
    }
}
