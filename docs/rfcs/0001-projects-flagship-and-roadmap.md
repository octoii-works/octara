# RFC 0001: `apps/projects` Flagship Polish and Roadmap

- **Status**: Active
- **Baseline**: `v0.9.0`
- **Principles**: Zero legacy shims; code and rustdoc are the source of truth; real-app craft drives framework fixes.

## 1. Baseline

Octara `0.9.0` builds on the four-primitive core (`Surface`, `Scene`, `NativeView`, `HostEffect`), the diamond UI taxonomy (`octara` → `octara-headless` → `{octara-ui, octara-native, octara-tui}` + `octara-markdown`), and the Platform Bridge SDK (`octara-bridge-build`, `octara_core::bridge`, `#[derive(NativeProps)]`, `#[derive(HostEffect)]`).

Now that the architecture is clean, framework maturity is driven by shipping one reference app for desktop and Web (`apps/projects`) rather than speculative abstractions.

## 2. Track A (Primary): `apps/projects` Desktop and Web Flagship

Make `apps/projects` indistinguishable from a top-tier native app on every host, feeding every gap directly back into `octara-host-native`, `octara-native`, and `octara-ui`.

### A1. Desktop Native Craft
- **macOS (15.4+ / 26)**: `octara_native::split_pane` with `NSTrackingSeparatorToolbarItem`, `SurfaceMaterial::Sidebar` / Liquid Glass, `NSToolbar` (`shares_background`, native search field), `SurfaceKind::Panel` for quick-create / command palette, `NSMenu` context menus, and `NSWindowTabbingMode`.
- **Windows 11 (23H2+)**: DWM `Mica` / `MicaAlt` backdrop, Snap Layouts (`WM_NCHITTEST`), taskbar progress / jump list hooks, and Fluent 2 density & focus visuals.
- **Linux (Wayland / X11)**: CSD/SSD parity, XDG symbolic icons, and `xdg-desktop-portal` accent/color-scheme live sync.

### A2. Web Parity & Verification Loop
- Add a `web` runner for `apps/projects` on `octara-host-web` sharing `octara-projects` unchanged.
- Back every desktop and Web viewport size with deterministic `octara-inspect` semantic tests and `octara-cli capture --software` visual baselines.
- Fix discovered layout, focus, IME, surface lifecycle, and GPU issues directly in the framework crates—no app-level workarounds.

## 3. Track B: Ecosystem DX & Desktop, TUI and Web CI

- **`octara new` templates**: Minimal app, desktop and Web app, TUI app, and a standalone third-party native module template demonstrating `octara-bridge-build` + `#[derive(HostEffect)]` + `#[derive(NativeProps)]`.
- **5-platform CI**: GitHub Actions workflows verifying macOS, Windows, Linux, TUI, and Web/Wasm, alongside `check_layers.py`, `check_profiles.py`, and `OCTARA_VERIFY_RELEASE_API=1`.

## 4. Track C (Opt-in): `octara-modules` Tier-2

Expand `octara-modules` strictly behind opt-in Cargo features with zero default compile cost:
- **Documents & Media**: `pdf`, `maps`, `speech`.
- **Commerce & Identity**: `apple-auth`, `apple-pay`.

## 5. Track D (Opt-in): Native UI Islands

Introduce strictly opt-in host-native declarative islands for teams embedding platform-exclusive ecosystems:
- `ui/octara-swiftui` (macOS).
- Implemented purely on top of `octara-bridge-build`, `TypedNativeView`, and child `Surface` hosting—no special cases in `octara-core` and zero dependency impact on standard Octara apps.

## 6. Guardrails

- **No compatibility shims**: Remove superseded APIs cleanly before `1.0`.
- **No prose sprawl**: Keep API documentation in crate rustdoc (`//!` / `///`) and `tooling/octara-cli/skill/api.json.gz`; RFCs record direction and scope, not tutorials or changelogs.
- **Release gate**: Every milestone passes `tools/check_layers.py`, `tools/check_profiles.py`, `OCTARA_VERIFY_RELEASE_API=1 cargo test --workspace`, and `cargo clippy --workspace --all-targets -- -D warnings`.
