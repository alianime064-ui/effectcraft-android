# Android Technical Guide

This document covers storage layout, touch mapping, Gallery export, local USB automation, and release signing for `apps/effectcraft-android`.

---

## 1. On-device directory layout

EffectCraft stores its workspace, preferences, caches, and crash diagnostics inside Android's private internal app directory (`/data/data/org.effectcraft.android/files/`):

| Path (relative to internal `files/`) | Purpose |
|---|---|
| `projects/` | Default folder opened by `File ▸ Open Project` and `Save Project As` |
| `renders/` | Default `Render Queue` output directory before `MediaStore` Gallery copy |
| `fonts/` | Drop `.ttf` or `.otf` font files here; indexed alongside `/system/fonts` and `/product/fonts` |
| `profile/` | Preferences (`settings.json`), workspaces, keyboard presets, auto-saves, disk cache |
| `profile/Plug-ins/` | Sandboxed WebAssembly (`.wasm`) effect plug-ins loaded at startup |
| `profile/control_port.txt` | Optional port number (e.g. `9877`) enabling the `127.0.0.1` control listener |
| `active_project.txt` | Tracks the last open project file so relaunching resumes where you left off |
| `crash_reports/last_crash.json` | Pending local report for `Crash & Bug Reporting System (Opt-in Diagnostics)` |

---

## 2. How Render Queue exports reach the Android Gallery

Writing video containers (`MP4`, `MOV`, `WebM`) directly through Android's Storage Access Framework can stall muxers that seek back to rewrite `moov` atoms or chunk headers. To avoid slow seeks over Binder IPC:

1. `effectcraft-export` writes and finalizes the container on the native filesystem (`files/renders/` by default).
2. Once `FileExporter` closes the file, `gallery::AndroidExporter` hands the finished path to a background worker thread (`ec-mediastore`).
3. Over JNI, the worker inserts a new `MediaStore` record with `is_pending = 1` (Android 10 / API 29+), streams the file in 64 KiB chunks through `ContentResolver.openOutputStream`, and flips `is_pending = 0`.

 Destination folders in shared storage:

- Video (`.mp4`, `.m4v`, `.mov`, `.webm`, `.mkv`) → `Movies/EffectCraft/`
- Stills & animations (`.png`, `.jpg`, `.webp`, `.gif`) → `Pictures/EffectCraft/`
- Audio stems (`.wav`, `.mp3`, `.flac`, `.m4a`) → `Music/EffectCraft/`

Multi-frame image sequences stay in their output folder so thousands of individual frames do not flood the camera roll.

---

## 3. Touch, stylus, and keyboard behaviour

- **Context menus:** Stationary single-finger hold (`480 ms`, drift `<= 14 pt`) releases the primary pointer press and dispatches a `PointerButton::Secondary` click at the held coordinate. Moving past `14 pt` before `480 ms` cancels the hold so timeline scrubbing, box selection, and numeric drags behave normally.
- **Undo / Redo:** Quick two-finger tap (`<= 280 ms`) runs `edit.undo`; quick three-finger tap runs `edit.redo`.
- **Compact-screen scaling:** On phone displays whose shorter logical edge is under `440 pt`, initial zoom defaults to `1.1×` on launch. You can override interface scaling at any time under `Edit ▸ Settings ▸ Appearance`.
- **Safe-area insets & soft keyboard:** `safe_area::apply_insets` intersects `egui`'s screen rectangle with `AndroidApp::content_rect()`. Camera cutouts in landscape and the Android IME keyboard automatically shrink the active dock area instead of covering menus or text inputs.

---

## 4. Crash & Bug Reporting System (Opt-in Diagnostics)

Because the APK ships without `android.permission.INTERNET`, telemetry is impossible by construction.

1. During a session, `diagnostics` keeps an in-memory ring buffer of the last 50 engine lifecycle breadcrumbs (without project names or user file paths).
2. If a Rust panic unwinds or `wgpu` reports a fatal `DeviceLost`, `last_crash.json` is written to `files/crash_reports/`.
3. On the next launch, **Crash & Bug Reporting System (Opt-in Diagnostics)** opens as a modal window showing the event summary, OS/SoC/memory snapshot, and optional raw Markdown preview.
4. You can either copy the Markdown report to the Android clipboard to paste into a GitHub issue, or click **Dismiss & Delete Report** to erase `last_crash.json`.

*(Separately, EffectCraft's own project auto-save recovery still runs at startup and offers to restore unsaved project edits if a session ended mid-work.)*

---

## 5. Driving EffectCraft over USB (`adb forward`)

Desktop tools (`effectcraft-cli`, `effectcraft-mcp`, custom Python/shell scripts) speak EffectCraft's line-delimited JSON control protocol (`docs/control-protocol.md`). On Android, the listener is **off by default** and binds strictly to `127.0.0.1` when enabled.

Note that without `android.permission.INTERNET`, stock Android kernels restrict `AF_INET` sockets unless built as a developer variant with loopback enabled. If you are building locally for USB automation, add `android.permission.INTERNET` in a local dev branch, write a port number to `profile/control_port.txt`, and forward over `adb`:

```sh
adb shell "run-as org.effectcraft.android sh -c 'mkdir -p files/profile && echo 9877 > files/profile/control_port.txt'"
adb forward tcp:9877 tcp:9877
```

---

## 6. Building & signing a release APK

`cargo-apk --release` requires a signing keystore via `CARGO_APK_RELEASE_KEYSTORE` and `CARGO_APK_RELEASE_KEYSTORE_PASSWORD`. If you don't already have a keystore for local testing, generate one once with `keytool`:

```sh
keytool -genkeypair -v \
  -keystore release.keystore \
  -alias effectcraft \
  -keyalg RSA -keysize 2048 -validity 10000 \
  -storepass changeit -keypass changeit \
  -dname "CN=EffectCraft Local, O=Open Source, C=US"
```

Then build and apply Android APK Signature Scheme v2/v3 with `zipalign` + `apksigner` (included in Android SDK `build-tools`):

```sh
export PATH="$(sh scripts/android/ndk-env.sh):$PATH"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$PWD/scripts/android/ndk-link.sh"
export CARGO_APK_RELEASE_KEYSTORE="$PWD/release.keystore"
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD="changeit"

cargo apk build --release -p effectcraft-android

RAW_APK="target/release/apk/effectcraft-android.apk"
ALIGNED="target/release/apk/effectcraft-android-aligned.apk"
SIGNED="target/release/apk/effectcraft-android-arm64-v8a.apk"

zipalign -f -p 4 "$RAW_APK" "$ALIGNED"
apksigner sign \
  --ks release.keystore \
  --ks-pass pass:changeit \
  --out "$SIGNED" \
  "$ALIGNED"
apksigner verify --verbose "$SIGNED"
```
