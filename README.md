# odata-ui5-rust

Rust SAP Fiori Generator & Runtime — convert SAP Fiori Apps Library apps or custom SAPUI5 `.zip` / `webapp/` projects into strongly-typed, single-binary **Windows Native (`.exe`)** and **WebAssembly (`wasm32-unknown-unknown`)** applications with live runtime layout and rule adaptation.

## Overview

`odata-ui5-rust` pairs a standalone **Rust Fiori Generator** (`fiori-generator` desktop GUI Wizard and `fiori-generator-cli`) with a metadata-, annotation-, and SAPUI5-view-driven code generator & UI framework:

1. **Ingest & Inspect**: Pass a SAP Fiori Apps Library ID/URL (e.g. `F2358`, `F3074A`, `F0842A`, or URL) or a custom SAPUI5 `.zip` / `webapp/` folder.
2. **Artifact Checklist & Prompting**: Automatically detects and prompts for any missing artifacts (`$metadata` XML, external `annotations.xml`, `manifest.json`, XML views, controllers, `i18n.properties`, SAP OData URL, and mock seed JSON).
3. **Optional Google Gemini API (`GEMINI_API_KEY`)**: Uses Gemini (via `x-goog-api-key` HTTP header, never embedded in generated binaries) to synthesize missing `$metadata` XML or translate JS controller logic into typed button visibility & data-action rules, with deterministic offline defaults when no key is supplied.
4. **Strongly-Typed Codegen & Single-Binary Compilation**: Emits a self-contained Rust crate (`FieldId`, `ActionId`, typed `<Entity>Row` structs) and compiles both a single Windows `.exe` (`x86_64-pc-windows-gnu` or native Windows) and a WebAssembly bundle (`trunk`).
5. **On-the-Fly Live Adaptation**: Every generated app includes **`⚙ Columns`** (add/remove/reorder/resize widths), **`⚙ Adapt Filters`**, **`⚙ Rules & Actions`** (`Hide When` button rules & `WHEN ... -> THEN ...` data-driven action rules), **`💾 Variant JSON`** hot-export/import, and automatic `eframe::Storage` persistence.

## Crate Layout

- `crates/odata-csdl` — OData V2 & V4 EDMX/CSDL XML parser (`sap:label`, `<FunctionImport>`, `sap:action-for`, `UI.*` / `Common.*` annotations).
- `crates/odata-ui-ir` — Compiles CSDL + annotations + fallback heuristics into `AppBlueprint`, `EntityAppSpec`, `ListSpec`, `ObjectSpec`, `FacetSpec`, `FieldSpec`, `ValueHelpSpec`, and `ActionSpec`.
- `crates/odata-client` — Cross-platform OData HTTP/JSON client and seeded offline `MockInspectionService`.
- `crates/app` (`odata-ui5-app`) — Built-in SAP Fiori Horizon F2358 Inspection Characteristics app (Windows `.exe` + WASM).
- `crates/ui5-ingest` — SAPUI5 `.zip` / folder parser for `manifest.json`, `i18n*.properties`, `*.view.xml` / `*.fragment.xml` (including `{= ${Prop} op val }` expressions), and `*.controller.js`.
- `crates/fiori-generator-core` — Catalog templates, artifact inspector, Google Gemini integration, strongly-typed Rust app generator, and `cargo` / `trunk` builder.
- `crates/fiori-generator-cli` — CLI frontend (`inspect`, `export-sample-zip`, `generate`).
- `crates/fiori-generator-ui` (`fiori-generator`) — Standalone SAP Fiori Horizon 4-step desktop GUI Wizard (`.exe`).
- `assets/samples/custom_qm_worklist/` — Sample custom OData V2 SAPUI5 Worklist / Object Page app.

## Building & Running

### Launch the Rust Fiori Generator GUI Wizard
```bash
cargo run -p fiori-generator-ui --bin fiori-generator
```

### Generate & Compile via CLI
```bash
# Export the built-in custom SAPUI5 sample .zip
cargo run -p fiori-generator-cli -- export-sample-zip /tmp/custom_qm_worklist.zip

# Inspect missing/present artifacts
cargo run -p fiori-generator-cli -- inspect --zip /tmp/custom_qm_worklist.zip

# Generate & compile standalone Windows .exe + WASM bundle
cargo run -p fiori-generator-cli -- generate \
  --zip /tmp/custom_qm_worklist.zip \
  --out /tmp/generated-qm-app \
  --exe --wasm --release --non-interactive
```

### Cross-Compile Standalone Generator Windows `.exe`s (from Linux)
```bash
cargo build --release -p fiori-generator-ui -p fiori-generator-cli --target x86_64-pc-windows-gnu
```

### Run Workspace Tests & Checks
```bash
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p odata-csdl -p odata-ui-ir -p odata-client -p odata-ui5-app --target wasm32-unknown-unknown -- -D warnings
```
