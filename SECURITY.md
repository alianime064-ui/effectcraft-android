# Security Policy

## Threat surface on Android

`effectcraft-android` intentionally omits `android.permission.INTERNET` from its `AndroidManifest.xml`:

- The application cannot initiate outbound network connections or listen on external network interfaces.
- Crash diagnostics (`Crash & Bug Reporting System (Opt-in Diagnostics)`) are written only to the app's private internal directory (`files/crash_reports/last_crash.json`) and are never transmitted anywhere unless the user explicitly copies the text to their clipboard.
- Third-party `.wasm` effect plug-ins execute inside EffectCraft's sandboxed WebAssembly runtime without filesystem or network capabilities.

Untrusted inputs that *do* cross a security boundary include project files (`.ecproj`, `.aep`), media files (video, audio, images, fonts, SVGs, glTF/OBJ meshes), and JavaScript expressions/scripts inside opened projects.

## Reporting a vulnerability

Please do **not** open a public issue with exploit details for memory-safety bugs, sandbox escapes, or malicious media/project parsing vulnerabilities.

1. Use GitHub's [**Report a vulnerability**](../../security/advisories/new) tab on this repository so we can coordinate a fix privately.
2. If the issue affects shared upstream EffectCraft crates (`crates/*`) rather than `apps/effectcraft-android`, please also report it upstream at [storytold/effectcraft](https://github.com/storytold/effectcraft/security).
