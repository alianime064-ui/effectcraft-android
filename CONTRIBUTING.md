# Contributing

Contributions to the Android host (`apps/effectcraft-android`) and Android-specific engine patches (`crates/engine/src/system/sysinfo.rs`) are welcome. For bugs or features in the shared compositor, effects, file formats, or desktop interface that are not Android-specific, please check whether the issue belongs upstream in [storytold/effectcraft](https://github.com/storytold/effectcraft) first so everyone benefits.

## Code rules

We follow upstream EffectCraft's workspace rules:

1. **No panicking shortcuts in library/app code.** Every crate enforces:
   ```rust
   #![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
   ```
   Handle missing JNI pointers, permission denials, and I/O errors explicitly instead of crashing the user's open project.
2. **Offline by default.** Do not add `android.permission.INTERNET` or background network clients (`ureq`, `reqwest`, analytics SDKs) to `effectcraft-android`.
3. **Clean-room & open-licence assets only.** No proprietary icons, fonts, or colour profiles; every non-code asset must be covered by [`ATTRIBUTION.md`](ATTRIBUTION.md) and [`NOTICE`](NOTICE). Do not re-add upstream's trademarked `docs/brand/` marks to modified forks.
4. **Test portable logic on the host.** Keep pure state machines (gesture recognition, file filtering, crash report formatting) outside `#[cfg(target_os = "android")]` so `cargo test -p effectcraft-android` exercises them in seconds without an emulator.

## Before opening a pull request

```sh
cargo test -p effectcraft-android
cargo clippy -p effectcraft-android --all-targets
```

If your change touches JNI (`gallery.rs`, `permissions.rs`), `wgpu` surface setup, or NDK build scripts, confirm that the `Android Build & Release` GitHub Actions workflow produces an APK cleanly and note which device / Android version you tested on.
