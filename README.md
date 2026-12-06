# odata-ui5-rust

Rust SAP Fiori Generator & Runtime — convert SAP Fiori Apps Library apps or custom SAPUI5 `.zip` / `webapp/` projects into standalone **Tauri v2 + React + Tailwind CSS v4 + shadcn/ui** **Windows (`.exe`)** and **Web** applications with zero local Rust/Node toolchain required on Windows.

## Overview

`odata-ui5-rust` pairs a **Tauri v2 + shadcn/ui** desktop **Rust Fiori Generator** (`fiori-generator.exe`) and CLI (`fiori-generator-cli.exe`) with a Rust OData/SAPUI5 ingestion engine and zero-toolchain single-`.exe` packer (`FIORIPAK`):

1. **Ingest & Inspect**: Pass a SAP Fiori Apps Library ID/URL (e.g., `F0842A`, `F2358`, `F3074A`, or URL) or a custom SAPUI5 `.zip` / `webapp/` folder.
2. **Artifact Checklist & Prompting**: Detects and prompts for missing artifacts (`$metadata` XML, external `annotations.xml`, `manifest.json`, XML views, controllers, `i18n.properties`, SAP OData URL, and mock seed JSON).
3. **Optional Google Gemini API (`GEMINI_API_KEY`)**: Uses Gemini (via `x-goog-api-key` HTTP header, never embedded in generated binaries) to synthesize missing `$metadata` XML or translate JS controller logic into typed button visibility and data-action rules, with deterministic offline defaults when no key is supplied.
4. **Zero-Toolchain Instant Standalone Pack (<1s)**: Both `fiori-generator.exe` and `fiori-generator-cli.exe` embed a prebuilt static MSVC `fiori-tauri-runtime.exe` (statically linking `WebView2LoaderStatic.lib` and the React + shadcn/ui bundle) plus static web assets. On any Windows 10/11 machine — **with no `cargo`, `rustc`, Visual Studio C++ Build Tools, or `node` installed** — the generator produces:
   - The full editable strongly-typed Rust source crate (`Cargo.toml`, `src/domain.rs`, `src/rules.rs`, `src/app.rs`, `src/odata.rs`, `src/main.rs`),
   - `dist/<app>.exe` — a single standalone ~10 MB Windows GUI `.exe` (`FIORIPAK` PE overlay, zero external DLLs), and
   - `dist/web/` — a ~390 KB standalone shadcn/ui Web bundle (`index.html`, `assets/*.js`, `assets/*.css`).
5. **On-the-Fly Live Adaptation**: Every generated app includes **`Columns`** (add/remove/reorder/drag-resize widths), **`Adapt Filters`**, **`Rules & Actions`** (`Always Hide` / `Hide When` / `Disable When` button rules & `WHEN -> THEN` data-driven action rules), **`Variant JSON`** hot-export/import, Light/Dark mode, and automatic layout persistence.

## Repository Layout

### Rust Workspace Crates
- `crates/odata-csdl` — OData V2 & V4 EDMX/CSDL XML parser (`sap:label`, `<FunctionImport>`, `sap:action-for`, `UI.*` / `Common.*` annotations).
- `crates/odata-ui-ir` — Compiles CSDL + annotations + fallback heuristics into `AppBlueprint`, `EntityAppSpec`, `ListSpec`, `ObjectSpec`, `FacetSpec`, `FieldSpec`, `ValueHelpSpec`, and `ActionSpec`.
- `crates/odata-client` — Cross-platform OData HTTP/JSON client and seeded offline `MockInspectionService`.
- `crates/ui5-ingest` — SAPUI5 `.zip` / folder parser for `manifest.json`, `i18n*.properties`, `*.view.xml` / `*.fragment.xml` (including `{= ${Prop} op val }` expressions), and `*.controller.js`.
- `crates/fiori-pack` — `FIORIPAK` PE overlay packer/reader and HTML `<script id="fiori-app-pack">` injector.
- `crates/fiori-generator-core` — Catalog templates, artifact inspector, Google Gemini integration, Rust codegen, zero-toolchain packer, and smart `cargo` discovery.
- `crates/fiori-generator-cli` — CLI frontend (`inspect`, `export-sample-zip`, `bundle-stubs`, `generate`).
- `crates/fiori-tauri-runtime` — Tauri v2 standalone desktop runtime reading its own `FIORIPAK` PE overlay and serving OData + layout persistence IPC commands.
- `crates/fiori-tauri-generator` (`fiori-generator`) — Tauri v2 + shadcn/ui 4-step desktop Generator Wizard with native OS dialogs and streaming build console.
- `crates/app` (`odata-ui5-app`) — Original F2358 Inspection Characteristics `egui` reference app.

### Frontend UIs (React 19 + TypeScript + Tailwind CSS v4 + shadcn/ui)
- `ui/runtime-app/` — Generated SAP Fiori Horizon Worklist + Object Inspector UI (runs inside Tauri `.exe` via IPC and standalone in any web browser).
- `ui/generator-app/` — 4-step Rust Fiori Generator Wizard UI.

## Building & Testing

### Build Frontends
```bash
(cd ui/runtime-app && npm install && npm run build)
(cd ui/generator-app && npm install && npm run build)
```

### Run Workspace Tests & Checks
```bash
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

### Generate Standalone `.exe` & Web Bundle via CLI
```bash
cargo run -p fiori-generator-cli -- generate \
  --fiori F0842A \
  --out /tmp/f0842a-app \
  --exe --wasm --non-interactive
```
