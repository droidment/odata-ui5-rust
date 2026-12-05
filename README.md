# odata-ui5-rust

Porting SAP UI5 / Fiori Elements OData apps to a native Rust desktop UI.

## Overview

`odata-ui5-rust` explores a metadata- and annotation-driven desktop client for OData services in Rust on Windows. Instead of hardcoding views per service, it compiles OData `$metadata` (CSDL) and UI/Vocabulary annotations into an intermediate UI blueprint and renders dynamic list reports, object pages, filters, value helps, and bound/unbound actions at runtime.

## Architecture

1. **`CSDL + Annotation Resolver`** — Parses OData `$metadata` XML, vocabulary annotations (and optional v2 `sap:*` attributes), and local overrides, including dynamic annotation expressions.
2. **`UI Blueprint Compiler (IR)`** — Compiles entity containers, capabilities, `UI.LineItem`, `UI.SelectionFields`, `UI.HeaderInfo`, `UI.Facets`, `UI.FieldGroup`, and action bindings into a UI-framework-agnostic Intermediate Representation (with fallback heuristics when annotations are sparse).
3. **`Dynamic OData Client`** — Handles async HTTP/JSON communication, typed dynamic values (`EdmValue`), `$select`/`$filter`/`$orderby`/`$expand`, pagination, ETag concurrency, and actions/functions.
4. **`Dynamic UI Renderer`** — Native Windows desktop interface driven directly by the compiled UI IR.

## Planned Crate Layout

- `crates/odata-csdl` — EDMX/CSDL XML parser, vocabulary resolver, annotation merger, and expression AST.
- `crates/odata-ui-ir` — Compiles CSDL + annotations + fallback heuristics into `AppBlueprint`, `ListSpec`, `ObjectSpec`, `FieldSpec`, and `ActionSpec`.
- `crates/odata-client` — Async OData HTTP/JSON client, dynamic `EdmValue` codec, query builder, and authentication.
- `crates/app` — Windows desktop UI application consuming `odata-ui-ir` and `odata-client`.

## Status

Initial repository setup.
