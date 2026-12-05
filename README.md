# odata-ui5-rust

Porting SAP UI5 / Fiori Elements OData apps to a native Rust desktop (Windows/Linux) and WebAssembly UI.

## Overview

`odata-ui5-rust` is a metadata- and annotation-driven OData client in pure Rust. Instead of hardcoding screens per service, it compiles OData V4 `$metadata` (CSDL) and SAP Fiori vocabulary annotations (`UI.*`, `Common.*`) into an intermediate UI blueprint (`AppBlueprint`) and renders dynamic List Reports, Object Pages, Filter Bars, Value Helps, and bound actions at runtime via `egui`/`eframe` — compiling from a single codebase to both **Windows Native (`.exe`)** and **WebAssembly (`wasm32-unknown-unknown`)**.

## Crate Layout

- `crates/odata-csdl` — EDMX/CSDL XML parser, schema/vocabulary alias resolver, and `AnnotationExpr` AST.
- `crates/odata-ui-ir` — Compiles CSDL + annotations + fallback heuristics into `AppBlueprint`, `EntityAppSpec`, `ListSpec`, `ObjectSpec`, `FacetSpec`, `FieldSpec`, `ValueHelpSpec`, and `ActionSpec`.
- `crates/odata-client` — Cross-platform async OData V4 HTTP/JSON client (`reqwest` native TLS on Windows/Linux and browser `fetch` on WASM), typed `EdmValue` codec, `ODataQuery` builder, and a seeded offline `MockInspectionService` modeling SAP Fiori app **Manage Master Inspection Characteristics (F2358)**.
- `crates/app` (`odata-ui5-app`) — SAP Fiori Horizon Light/Dark dynamic renderer with dual Windows/Desktop Native and `trunk` WebAssembly entrypoints.
- `assets/metadata/inspection_characteristics_metadata.xml` — Sample SAP QM F2358 OData V4 `$metadata` document with `UI.HeaderInfo`, `UI.SelectionFields`, `UI.LineItem`, `UI.Facets`, `UI.FieldGroup`, `Common.ValueList`, and bound actions.

## Building & Running

### Run Desktop Native (Linux / Windows)
```bash
cargo run -p odata-ui5-app
```

### Cross-Compile Windows Native `.exe` (from Linux)
```bash
cargo build -p odata-ui5-app --target x86_64-pc-windows-gnu
```

### Build & Serve WebAssembly (Browser)
```bash
cd crates/app
trunk serve --port 8080
# Or produce a static dist/ bundle:
trunk build --release
```

### Run Workspace Tests & Checks
```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown -- -D warnings
```
