# RFC 0001: `apps/projects` Flagship Polish & Post-0.8 Roadmap

- **Status**: Active
- **Baseline**: `v0.8.0`
- **Principles**: Zero legacy shims; code and rustdoc are the source of truth; real-app craft drives framework fixes.

## 1. Baseline (`0.8.0`)

Octara `0.8.0` establishes the four-primitive core (`Surface`, `Scene`, `NativeView`, `HostEffect`), the diamond UI taxonomy (`octara` → `octara-headless` → `{octara-ui, octara-native, octara-tui}` + `octara-markdown`), and the Platform Bridge SDK (`octara-bridge-build`, `octara_core::bridge`, `#[derive(NativeProps)]`, `#[derive(HostEffect)]`).

Now that the architecture is clean, framework maturity is driven by shipping one real, five-platform reference app (`apps/projects`) rather than speculative abstractions.

## 2. Track A (`0.8.1`, Primary): `apps/projects` Five-Platform Flagship

Make `apps/projects` indistinguishable from a top-tier native app on every host, feeding every gap directly back into `octara-host-native`, `octara-native`, and `octara-ui`.

### A1. Desktop Native Craft
- **macOS (15.4+ / 26)**: `octara_native::split_pane` with `NSTrackingSeparatorToolbarItem`, `SurfaceMaterial::Sidebar` / Liquid Glass, `NSToolbar` (`shares_background`, native search field), `SurfaceKind::Panel` for quick-create / command palette, `NSMenu` context menus, and `NSWindowTabbingMode`.
- **Windows 11 (23H2+)**: DWM `Mica` / `MicaAlt` backdrop, Snap Layouts (`WM_NCHITTEST`), taskbar progress / jump list hooks, and Fluent 2 density & focus visuals.
- **Linux (Wayland / X11)**: CSD/SSD parity, XDG symbolic icons, and `xdg-desktop-portal` accent/color-scheme live sync.

### A2. Mobile First-Class Responsive UX
- **Targets**: Add iOS (`18.4+ / 26`) and Android (`API 34+`, Vulkan 1.3, `arm64-v8a` primary with 16 KB page alignment, `x86_64` emulator opt-in) runner crates under `apps/projects/`.
- **Adaptive shell**: Compact viewports switch from three-column desktop layout to native `UINavigationBar` + `UISearchController` / Android TopAppBar + bottom tab bar, `octara_native::list` (`InsetGrouped` with swipe actions and pull-to-refresh), and detented `SurfaceKind::Sheet` (`FitContent` / `Medium` / `Large`).
- **Input & ergonomics**: `octara_native::text_area` with `inputAccessoryView` / IME inset tracking, Dynamic Type / font scaling, haptic feedback via `octara-modules`, and Android Predictive Back.

### A3. Web Parity & Verification Loop
- Add a `web` runner for `apps/projects` on `octara-host-web` sharing `octara-projects` unchanged.
- Back every desktop/mobile/web breakpoint with deterministic `octara-inspect` semantic tests and `octara-cli capture --software` visual baselines.
- Fix discovered layout, focus, IME, surface lifecycle, and GPU issues directly in the framework crates—no app-level workarounds.

## 3. Track B (`0.8.2`): Ecosystem DX & 5-Platform CI

- **`octara new` templates**: Minimal app, desktop+mobile+web multi-target app, TUI app, and a standalone third-party native module template demonstrating `octara-bridge-build` + `#[derive(HostEffect)]` + `#[derive(NativeProps)]`.
- **5-platform CI**: GitHub Actions workflows verifying macOS, iOS simulator, Windows, Linux, Web/WASM, and Android (`arm64-v8a` release build + `x86_64` emulator smoke test), alongside `check_layers.py`, `check_profiles.py`, and `OCTARA_VERIFY_RELEASE_API=1`.

## 4. Track C (`0.8.x`, Opt-in): `octara-modules` Tier-2

Expand `octara-modules` strictly behind opt-in Cargo features with zero default compile cost:
- **Documents & Media**: `pdf`, `maps`, `pencil-kit`, `vision-kit`, `speech`.
- **Commerce & Identity**: `apple-auth`, `apple-pay`.
- **Device & Form-Factor**: `hinge`, `screen-orientation`, `brightness`.

## 5. Track D (`0.9.0`, Opt-in): Native UI Islands

Introduce strictly opt-in host-native declarative islands for teams embedding platform-exclusive ecosystems:
- `ui/octara-swiftui` (Apple) and `ui/octara-jetpack-compose` (Android).
- Implemented purely on top of `octara-bridge-build`, `TypedNativeView`, and child `Surface` hosting—no special cases in `octara-core` and zero dependency impact on standard Octara apps.

## 6. Guardrails

- **No compatibility shims**: Remove superseded APIs cleanly before `1.0`.
- **No prose sprawl**: Keep API documentation in crate rustdoc (`//!` / `///`) and `tooling/octara-cli/skill/api.json.gz`; RFCs record direction and scope, not tutorials or changelogs.
- **Release gate**: Every milestone passes `tools/check_layers.py`, `tools/check_profiles.py`, `OCTARA_VERIFY_RELEASE_API=1 cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`.
