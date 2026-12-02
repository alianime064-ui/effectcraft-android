# EffectCraft for Android

<p align="center">
  <img src="docs/images/effectcraft-hero.png" alt="EffectCraft main window" width="960" />
</p>

<p align="center">
  <a href="#installing">Installing</a> ·
  <a href="#how-it-works-on-android">How it works on Android</a> ·
  <a href="#touch-and-input">Touch &amp; input</a> ·
  <a href="#building-from-source">Building from source</a> ·
  <a href="docs/android.md">Android notes</a> ·
  <a href="#licence">Licence</a>
</p>

EffectCraft is a layer-based compositing, motion graphics and visual effects studio written in Rust by the [upstream EffectCraft contributors](https://github.com/storytold/effectcraft). You assemble compositions out of footage, shapes, text, solids, 3D layers and nested pre-compositions, keyframe properties on a timeline, stack GPU or multi-threaded CPU effects, and render finished files through a Render Queue.

This repository packages the full desktop engine and `egui` interface as a native Android application (`arm64-v8a`, Android 8.0 / API 26 and newer) on top of `wgpu` and Vulkan, with an OpenGL ES fallback for devices whose Vulkan drivers are incomplete.

Nothing is stripped out to make a separate "mobile lite" app: expressions, JavaScript scripting, the curve editor, 3D layers, Roto Brush, motion tracking, After Effects (`.aep`) import, Lottie/SVG/PSD interchange, and WebAssembly effect plug-ins are compiled from the same workspace crates as the Linux, macOS, and Windows builds.

> **Note on screen size.** Because this is the desktop interface rather than a simplified phone editor, it is most comfortable on an Android tablet, an unfolded foldable, a stylus device, or a phone connected to an external monitor (Desktop Mode / DeX). On a standard phone in landscape you can open projects, trim clips, edit text or keyframes, and render exports, though dense property trees reward a stylus or mouse.

---

## Installing

Grab the latest `effectcraft-android-arm64-v8a.apk` (and its `.sha256` checksum) from the [**Releases**](../../releases) page and install it on an `arm64-v8a` device running Android 8.0 (Oreo) or newer.

Or install over USB with `adb`:

```sh
adb install -r effectcraft-android-arm64-v8a.apk
```

### Device requirements

| Requirement | Notes |
|---|---|
| Architecture | `arm64-v8a` (`aarch64-linux-android`) |
| Android version | Android 8.0+ (API 26+); tested against target SDK 34 |
| Graphics | Vulkan 1.1+ recommended for Mercury GPU compositing; falls back to OpenGL ES and multi-core CPU rendering |
| Memory | 6 GB RAM minimum; 8 GB+ recommended for 1080p/4K multi-layer compositions |

---

## How it works on Android

The upstream engine (`crates/*`) and `egui` frontend (`crates/ui-egui`) do almost all of the work. The Android crate ([`apps/effectcraft-android`](apps/effectcraft-android)) is a thin OS shell that bridges the gaps where Android differs from a desktop window manager:

- **Vulkan compositing & RAM accounting.** Uses `wgpu` with low-latency presentation and `MemoryUsage` allocation hints. `/proc/meminfo` is polled in the background so frame, layer, and footage caches shrink before Android's low-memory killer steps in, and concurrent hardware/software video decoders stay bounded.
- **Touch file & media picker.** Android has no `rfd` desktop file portal. `File ▸ Import`, `Open Project`, `Save As`, and ScriptUI file dialogs open a non-blocking in-app picker with direct shortcuts to `Projects`, `Renders`, `DCIM`, `Movies`, `Download`, `Pictures`, and `Music`.
- **Automatic Gallery export (`MediaStore`).** Render Queue jobs write to fast app-local storage first and, as soon as encoding finishes, publish a copy into Android's `MediaStore` (`Movies/EffectCraft`, `Pictures/EffectCraft`, or `Music/EffectCraft`). Finished `.mp4`, `.mov`, `.webm`, `.gif`, `.png`, and `.wav` renders show up directly in the system Gallery app without manual file copying.
- **Live audio preview.** Timeline playback routes stereo preview audio through `cpal`'s Android audio backend.
- **System & custom fonts.** Indexes `/system/fonts` and `/product/fonts` in the background at launch, plus any `.ttf`/`.otf` files placed in the app's `fonts/` folder.
- **Offline by design (no `INTERNET` permission).** The APK does not request `android.permission.INTERNET`. Projects, footage, caches, and settings stay entirely on the device.
- **Crash & Bug Reporting System (Opt-in Diagnostics).** If the app terminates from an unexpected panic or fatal GPU device loss, a sanitized summary is saved locally. On the next launch, an opt-in dialog lets you read the report, copy it to the clipboard to paste into an issue, or delete it. Nothing is ever transmitted automatically.

---

## Touch and input

Physical keyboards, trackpads, Bluetooth mice, and S-Pen / USI styluses work the same way they do on desktop. When working by touch alone:

| Gesture | Studio action |
|---|---|
| Single-finger tap / drag | Select, scrub playhead, trim layer bars, drag numeric values |
| Single-finger press & hold (~0.5 s) | Right-click (`Secondary` click) — opens context menus on layers, keyframes, Project items, and Render Queue rows |
| Two-finger tap | Undo (`edit.undo`) |
| Three-finger tap | Redo (`edit.redo`) |
| Tap any text field or text layer | Raises the Android soft keyboard automatically; dismissing focus hides it and restores the full viewport |

Display cutouts (hole-punch cameras) and the open soft keyboard are excluded from the active workspace rectangle via `AndroidApp::content_rect()`, keeping the top menu bar reachable in landscape.

---

## Permissions

EffectCraft asks for as little as Android allows:

- **`READ_MEDIA_VIDEO`, `READ_MEDIA_IMAGES`, `READ_MEDIA_AUDIO`** *(Android 13+)* / **`READ_EXTERNAL_STORAGE`** *(Android 8–12)* — requested at runtime only when you browse shared device folders (`DCIM`, `Movies`, `Download`, `Pictures`, `Music`) inside the file picker. Working strictly inside EffectCraft's own `Projects` and `Renders` folders requires no permissions at all.
- **No `INTERNET` permission.** The app cannot open external network connections.

---

## Building from source

You need:

- Rust **1.95+** (`rustup target add aarch64-linux-android`)
- Android SDK Platform **34** (`platforms;android-34`) and Build-Tools **34.0.0+**
- Android NDK **r27+** (`ANDROID_HOME` and `ANDROID_NDK_ROOT` set)
- [`cargo-apk`](https://crates.io/crates/cargo-apk) (`cargo install cargo-apk --locked`)

```sh
# 1. Point cc-rs and Cargo at the NDK clang toolchain
export PATH="$(sh scripts/android/ndk-env.sh):$PATH"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$PWD/scripts/android/ndk-link.sh"

# 2. Run the portable unit tests on your host machine
cargo test -p effectcraft-android

# 3. Point cargo-apk at your signing keystore (or create a local one once via keytool)
export CARGO_APK_RELEASE_KEYSTORE="$PWD/release.keystore"
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD="changeit"

# 4. Build the release arm64 APK
cargo apk build --release -p effectcraft-android
```

The built APK is written to:

```text
target/release/apk/effectcraft-android.apk
```

See [`docs/android.md`](docs/android.md) for signing instructions, custom font / WASM plug-in directories, and USB `adb forward` scripting with `effectcraft-cli`.

---

## Upstream & attribution

This project is an independent open-source Android port based on [**EffectCraft**](https://github.com/storytold/effectcraft) by the ArtCraft team and EffectCraft contributors. It is not an official ArtCraft product or endorsement.

All upstream engine crates, codecs (`craft-libs` / FilmCraft, pure Rust — no FFmpeg), and bundled open-font assets retain their original authorship and licences documented in [`NOTICE`](NOTICE) and [`ATTRIBUTION.md`](ATTRIBUTION.md).

## Licence

Dual-licensed under [**MIT**](LICENSE-MIT) or [**Apache-2.0**](LICENSE-APACHE), at your option — matching upstream EffectCraft.
