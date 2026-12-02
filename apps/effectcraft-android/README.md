# `effectcraft-android`

Android host crate (`cdylib` + `rlib`) for EffectCraft.

All compositing, timeline editing, effects, scripting, codecs, and panels come from the shared workspace crates (`effectcraft-engine`, `effectcraft-host`, `effectcraft-ui-egui`). This crate provides only the Android OS glue:

| Module | Target | Responsibility |
|---|---|---|
| `lib.rs` | Android + host | `android_main` entry point, `wgpu` Vulkan/GLES configuration, `eframe::App` wrapper |
| `file_dialogs.rs` | All targets | Non-blocking `egui` file & media picker wired to `Hooks::file_dialog_async` |
| `touch.rs` | All targets | Stationary hold → secondary click; 2-finger tap Undo; 3-finger tap Redo |
| `diagnostics.rs` | All targets | Local-only `Crash & Bug Reporting System (Opt-in Diagnostics)` |
| `gallery.rs` | Android | JNI `MediaStore` publisher wrapping `effectcraft_host::FileExporter` |
| `permissions.rs` | Android | JNI runtime media-permission check and prompt (`API 26–35+`) |
| `ime.rs` | Android | Soft-keyboard show/hide driven by `egui::Context::egui_wants_keyboard_input` |
| `safe_area.rs` | Android | Display cutout and soft-keyboard inset clipping via `AndroidApp::content_rect` |
| `audio_out.rs` | Android | `cpal` preview audio stream |
| `control_server.rs` | Android | Opt-in `127.0.0.1` JSON-lines control channel |

## Running unit tests on desktop

`diagnostics`, `file_dialogs`, and `touch` have no Android NDK dependency and run natively:

```sh
cargo test -p effectcraft-android
```

## Building the APK

From the workspace root:

```sh
export PATH="$(sh scripts/android/ndk-env.sh):$PATH"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$PWD/scripts/android/ndk-link.sh"
cargo apk build --release -p effectcraft-android
```
