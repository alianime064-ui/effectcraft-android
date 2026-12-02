//! EffectCraft on Android.
//!
//! The same engine, compositor, effects, and `egui` studio interface as the desktop app, hosted by
//! `eframe`'s `wgpu` Android backend (`winit` `android-activity` + Vulkan, OpenGL ES fallback).
//! What the desktop binary gets from OS portals and window managers, this crate supplies for
//! Android phones and tablets:
//!
//! | Desktop (`apps/effectcraft`) | Android (`apps/effectcraft-android`) |
//! |---|---|
//! | `rfd` native file dialogs | non-blocking touch file & media picker (`file_dialogs`) + runtime media permissions (`permissions`) |
//! | filesystem Render Queue output | private fast render folder + automatic `MediaStore` Gallery copy to `Movies/EffectCraft` (`gallery`) |
//! | mouse right-click & shortcuts | stationary hold → secondary click, 2-finger tap Undo, 3-finger tap Redo (`touch`) |
//! | desktop window manager IME & borders | `AndroidApp` soft-keyboard sync (`ime`) and cutout / keyboard safe-area insets (`safe_area`) |
//! | `cpal` desktop audio | `cpal` Android Oboe / AAudio preview output (`audio_out`) |
//! | crash logs | local-only [`diagnostics`] (`Crash & Bug Reporting System (Opt-in Diagnostics)`), zero network permissions |
//! | `--control` TCP flag | opt-in `127.0.0.1` loopback listener via `profile/control_port.txt` (`control_server`) |
//!
//! [`diagnostics`], [`file_dialogs`], and [`touch`] compile on all targets so their unit tests run
//! natively under `cargo test -p effectcraft-android`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod diagnostics;
pub mod file_dialogs;
pub mod touch;

#[cfg(target_os = "android")]
mod audio_out;
#[cfg(target_os = "android")]
mod control_server;
#[cfg(target_os = "android")]
mod gallery;
#[cfg(target_os = "android")]
mod ime;
#[cfg(target_os = "android")]
mod permissions;
#[cfg(target_os = "android")]
mod safe_area;

#[cfg(target_os = "android")]
mod host {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    use android_activity::{AndroidApp, WindowManagerFlags};
    use effectcraft_engine::sysinfo::MemoryWatch;
    use effectcraft_ui_egui::EffectcraftApp;
    use serde_json::json;

    use crate::diagnostics::{self, OptInPrompt};
    use crate::file_dialogs::{self, FileDialogHost};
    use crate::ime::ImeController;
    use crate::touch::{TouchAction, TouchTranslator};
    use crate::{audio_out, control_server, gallery, permissions, safe_area};

    struct Android {
        app: EffectcraftApp,
        android_app: AndroidApp,
        touch: TouchTranslator,
        pending_touch_action: Option<TouchAction>,
        ime: ImeController,
        file_dialogs: FileDialogHost,
        crash_prompt: Option<OptInPrompt>,
        gallery_status_rx: Receiver<String>,
        active_project_ptr: Option<PathBuf>,
        last_recorded_project: Option<String>,
        mem_watch: MemoryWatch,
        last_mem_poll: Instant,
    }

    impl eframe::App for Android {
        fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
            safe_area::apply_insets(&self.android_app, ctx, raw_input);
            self.touch.ensure_comfortable_scale(ctx, raw_input);
            let now = raw_input.time.unwrap_or(0.0);
            if let Some(action) = self.touch.step(ctx, raw_input, now) {
                self.pending_touch_action = Some(action);
            }
            self.app.raw_input_hook(ctx, raw_input);
        }

        fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
            if let Some(action) = self.pending_touch_action.take() {
                let cmd = match action {
                    TouchAction::Undo => "edit.undo",
                    TouchAction::Redo => "edit.redo",
                };
                let _ = self.app.session.execute(cmd, json!({}));
                ctx.request_repaint();
            }

            if self.last_mem_poll.elapsed() >= Duration::from_secs(2) {
                self.last_mem_poll = Instant::now();
                if let Some(reading) = self.mem_watch.latest() {
                    self.app.session.take_memory_reading(Some(reading));
                }
                self.mem_watch.poll_with("ec-mem", effectcraft_engine::sysinfo::memory);
            }

            self.app.logic(ctx, frame);
            self.ime.sync(&self.android_app, ctx);

            while let Ok(msg) = self.gallery_status_rx.try_recv() {
                self.app.ui.status = msg;
                ctx.request_repaint();
            }

            if self.app.session.path != self.last_recorded_project {
                self.last_recorded_project.clone_from(&self.app.session.path);
                if let Some(ptr) = &self.active_project_ptr {
                    match &self.last_recorded_project {
                        Some(p) if !p.is_empty() => {
                            let _ = std::fs::write(ptr, p);
                        }
                        _ => {
                            let _ = std::fs::remove_file(ptr);
                        }
                    }
                }
            }
        }

        fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
            self.app.ui(ui, frame);

            let ctx = ui.ctx().clone();
            if self.file_dialogs.is_open() {
                let has_perm = permissions::has_media_access(&self.android_app);
                let android_app = &self.android_app;
                let status_slot = &mut self.app.ui.status;
                self.file_dialogs.draw(&ctx, has_perm, || {
                    if let Err(e) = permissions::request_media_access(android_app) {
                        *status_slot = format!("Could not request media permission: {e}");
                    }
                });
            }

            diagnostics::draw_opt_in_modal(&ctx, &mut self.crash_prompt);
        }

        fn on_exit(&mut self) {
            diagnostics::add_breadcrumb("on_exit: shutting down frame workers and saving workspace");
            self.app.on_exit();
        }
    }

    pub fn run(android_app: AndroidApp) {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("effectcraft"),
        );

        let data_dir = android_app.internal_data_path();
        let crash_prompt = OptInPrompt::load_pending(data_dir.as_deref());
        diagnostics::init(data_dir.clone());
        diagnostics::add_breadcrumb("EffectCraft Android starting");

        let (gallery_tx, gallery_status_rx) = gallery::start_worker(android_app.clone());

        let mut session = effectcraft_host::session();
        session.exporter = Some(Arc::new(gallery::AndroidExporter::new(gallery_tx)));
        session.footage_cap = Some(usize::try_from(effectcraft_engine::prefs::HEADLESS_MEDIA_CACHE).unwrap_or(usize::MAX));
        session.apply_cache_budgets();
        session.take_memory_reading(effectcraft_engine::sysinfo::memory());

        let base_dir = data_dir.clone().unwrap_or_else(std::env::temp_dir);
        let profile_dir = base_dir.join("profile");
        let projects_dir = base_dir.join("projects");
        let renders_dir = base_dir.join("renders");
        let fonts_dir = base_dir.join("fonts");
        let _ = std::fs::create_dir_all(&profile_dir);
        let _ = std::fs::create_dir_all(&projects_dir);
        let _ = std::fs::create_dir_all(&renders_dir);
        let _ = std::fs::create_dir_all(&fonts_dir);

        let _ = effectcraft_host::app_dirs::set_profile_root(profile_dir.clone());
        let _ = effectcraft_engine::render::disk_cache::set_profile_root(profile_dir.clone());

        session.config = Some(Arc::new(effectcraft_engine::config::DirConfig::new(profile_dir.clone())));
        session.check_footage_on_open = true;
        session.autosave.background = true;
        session.load_settings();
        if session.prefs.export.default_output_folder.is_empty() {
            session.prefs.export.default_output_folder = renders_dir.to_string_lossy().into_owned();
        }

        let plugins_dir = profile_dir.join(effectcraft_engine::commands::PLUGINS_DIR);
        if plugins_dir.is_dir() {
            let _ = session.execute("effect.plugins.load", json!({ "folder": plugins_dir.to_string_lossy() }));
            if let Err(e) = session.execute("library.loadInstalled", json!({})) {
                log::warn!("plug-in library: {e}");
            }
        }

        let _ = session.execute("file.runStartupScripts", json!({}));
        let recovery = session.begin_recovery();

        std::thread::spawn(move || {
            effectcraft_text::fonts::add_source(&effectcraft_text::fonts::DirectorySource {
                dirs: vec![PathBuf::from("/system/fonts"), PathBuf::from("/product/fonts"), fonts_dir],
            });
            log::info!("system and user font directories indexed");
        });

        let active_project_ptr = data_dir.as_ref().map(|d| d.join("active_project.txt"));
        let mut restored_project = false;
        if let Some(ptr) = &active_project_ptr
            && let Ok(saved_path) = std::fs::read_to_string(ptr)
        {
            let candidate = PathBuf::from(saved_path.trim());
            if candidate.is_file() && session.execute("file.open", json!({ "path": candidate })).is_ok() {
                restored_project = true;
            }
        }

        let _ = session.execute("window.restoreScriptPanels", json!({}));

        android_app.set_window_flags(WindowManagerFlags::KEEP_SCREEN_ON, WindowManagerFlags::empty());

        let mut options = eframe::NativeOptions {
            renderer: eframe::Renderer::Wgpu,
            wgpu_options: wgpu_options(),
            ..Default::default()
        };
        options.android_app = Some(android_app.clone());

        let control_port = control_server::configured_port(&profile_dir);
        log::info!("EffectCraft Android {} starting", env!("CARGO_PKG_VERSION"));

        let result = eframe::run_native(
            "EffectCraft",
            options,
            Box::new(move |cc| {
                effectcraft_ui_egui::framework::install(&cc.egui_ctx)?;
                EffectcraftApp::install_ime_reset_hooks(&cc.egui_ctx);

                let gpu_failures = effectcraft_ui_egui::gpu_failure::GpuFailureBridge::new(&cc.egui_ctx);
                if let Some(rs) = &cc.wgpu_render_state {
                    let errors = gpu_failures.clone();
                    rs.device.on_uncaptured_error(Arc::new(move |error| {
                        let message = format!("uncaptured GPU error: {error}");
                        if errors.report(&message, false) {
                            log::error!("{message}");
                        }
                    }));
                    let lost = gpu_failures.clone();
                    rs.device.set_device_lost_callback(move |reason, message| {
                        let msg = format!("GPU device lost ({reason:?}): {message}");
                        diagnostics::record_gpu_loss(&msg);
                        lost.report(&msg, true);
                    });
                }

                let last_recorded_project = session.path.clone();
                let mut app = EffectcraftApp::new(session);
                app.set_gpu_failure_bridge(gpu_failures);
                app.hooks.audio_device = Some(Box::new(audio_out::open));
                app.hooks.audio_devices = Some(Box::new(audio_out::devices));
                app.hooks.device_lost = Some(Box::new(|saved| {
                    let note = match saved {
                        Some(Ok(path)) => format!("graphics device lost; unsaved work auto-saved to {path}"),
                        Some(Err(err)) => format!("graphics device lost; auto-save failed: {err}"),
                        None => String::from("graphics device lost"),
                    };
                    diagnostics::record_gpu_loss(&note);
                }));

                if !restored_project {
                    app.ui.start_screen = true;
                }
                if let Some(r) = recovery.filter(|r| r.autosave.is_some()) {
                    app.offer_recovery(r);
                }

                let file_dialogs = file_dialogs::install_hooks(&mut app, cc.egui_ctx.clone(), projects_dir, renders_dir);
                if let Some(port) = control_port {
                    let rx = control_server::start(port, cc.egui_ctx.clone());
                    app = app.with_control(rx);
                }

                let mem_watch = MemoryWatch::default();
                mem_watch.poll_with("ec-mem", effectcraft_engine::sysinfo::memory);

                Ok(Box::new(Android {
                    app,
                    android_app,
                    touch: TouchTranslator::default(),
                    pending_touch_action: None,
                    ime: ImeController::default(),
                    file_dialogs,
                    crash_prompt,
                    gallery_status_rx,
                    active_project_ptr,
                    last_recorded_project,
                    mem_watch,
                    last_mem_poll: Instant::now(),
                }))
            }),
        );

        match &result {
            Ok(()) => log::info!("eframe exited cleanly"),
            Err(e) => log::error!("eframe exited with error: {e}"),
        }
        // Android keeps the native process alive after the Activity finishes; winit allows only
        // one EventLoop per process, so exit explicitly before the next Activity launch.
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }

    fn wgpu_options() -> eframe::WgpuConfiguration {
        use eframe::egui_wgpu::WgpuSetup;
        let mut config = eframe::WgpuConfiguration::default().with_surface_config(eframe::SurfaceConfig::LOW_LATENCY);
        if let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
            setup.instance_descriptor.backends = eframe::wgpu::Backends::VULKAN | eframe::wgpu::Backends::GL;
            setup.instance_descriptor.flags = setup
                .instance_descriptor
                .flags
                .difference(eframe::wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL)
                .with_env();
            setup.device_descriptor = Arc::new(|adapter| eframe::wgpu::DeviceDescriptor {
                label: Some("EffectCraft Android device"),
                required_limits: eframe::wgpu::Limits {
                    max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d.min(16384),
                    ..adapter.limits()
                },
                memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            });
        }
        config
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    host::run(app);
}
