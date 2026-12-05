use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use odata_csdl::EdmType;
use odata_ui_ir::{ActionSpec, EntityAppSpec, FieldSpec};
use serde::{Deserialize, Serialize};

use crate::GeneratorError;
use crate::gemini::{GeneratedCondition, RuleEnhancementSpec};
use crate::inspector::InspectionReport;

#[derive(Debug, Clone, Default)]
pub struct GenerateOptions {
    pub output_dir: PathBuf,
    pub package_name: Option<String>,
    pub service_url_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedProject {
    pub output_dir: PathBuf,
    pub package_name: String,
    pub lib_name: String,
    pub entity_set: String,
    pub field_count: usize,
    pub action_count: usize,
    pub files_written: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
struct NormalizedField {
    raw_name: String,
    label: String,
    variant_name: String,
    snake_name: String,
    edm_type: EdmType,
    is_key: bool,
    width: f32,
}

#[derive(Debug, Clone)]
struct NormalizedAction {
    variant_name: String,
    label: String,
    operation_name: String,
    is_bound: bool,
}

pub fn generate_rust_project(
    report: &InspectionReport,
    enhancement: &RuleEnhancementSpec,
    opts: &GenerateOptions,
) -> Result<GeneratedProject, GeneratorError> {
    let entity = report.primary_entity().ok_or_else(|| {
        GeneratorError::MissingArtifact(
            "cannot generate code: no entity set found in $metadata".to_owned(),
        )
    })?;

    let package_name = opts
        .package_name
        .as_deref()
        .map(sanitize_package_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| sanitize_package_name(&report.app_id));
    let lib_name = package_name.replace('-', "_");

    let fields = normalize_fields(entity, &report.column_width_hints);
    if fields.is_empty() {
        return Err(GeneratorError::MissingArtifact(format!(
            "entity '{}' has zero properties",
            entity.entity_set
        )));
    }

    let actions = normalize_actions(entity, report);
    let row_struct_name = format!("{}Row", to_pascal_case(&entity.type_name));
    let service_url = opts
        .service_url_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&report.service_url);

    let out = &opts.output_dir;
    fs::create_dir_all(out.join("src"))?;

    let mut written = Vec::new();
    let write_file =
        |rel: &str, content: &str, list: &mut Vec<PathBuf>| -> Result<(), GeneratorError> {
            let p = out.join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&p, content)?;
            list.push(p);
            Ok(())
        };

    write_file(
        "Cargo.toml",
        &render_cargo_toml(&package_name, &lib_name, &report.app_title),
        &mut written,
    )?;
    write_file("Trunk.toml", RENDER_TRUNK_TOML, &mut written)?;
    write_file(
        "index.html",
        &render_index_html(&report.app_title),
        &mut written,
    )?;
    write_file("src/lib.rs", RENDER_LIB_RS, &mut written)?;
    write_file(
        "src/main.rs",
        &render_main_rs(&lib_name, &report.app_title),
        &mut written,
    )?;
    write_file(
        "src/domain.rs",
        &render_domain_rs(entity, &row_struct_name, &fields, &actions, enhancement),
        &mut written,
    )?;
    write_file(
        "src/rules.rs",
        &render_rules_rs(
            entity,
            &row_struct_name,
            &fields,
            &actions,
            enhancement,
            service_url,
            &report.odata_version,
        ),
        &mut written,
    )?;
    write_file(
        "src/odata.rs",
        &render_odata_rs(entity, &row_struct_name, &actions, &report.odata_version),
        &mut written,
    )?;
    write_file(
        "src/app.rs",
        &render_app_rs(report, entity, &row_struct_name),
        &mut written,
    )?;

    Ok(GeneratedProject {
        output_dir: out.clone(),
        package_name,
        lib_name,
        entity_set: entity.entity_set.clone(),
        field_count: fields.len(),
        action_count: actions.len(),
        files_written: written,
    })
}

fn render_cargo_toml(package_name: &str, lib_name: &str, title: &str) -> String {
    format!(
        r#"[package]
name = {pkg:?}
version = "0.1.0"
edition = "2024"
description = {desc:?}

[lib]
name = {lib_name:?}
path = "src/lib.rs"

[[bin]]
name = {pkg:?}
path = "src/main.rs"

[dependencies]
egui = "0.38.0"
eframe = {{ version = "0.38.0", features = ["persistence"] }}
egui_extras = "0.38.0"
serde = {{ version = "1.0", features = ["derive"] }}
serde_json = "1.0"
urlencoding = "2.1"
web-time = "1.1"
log = "0.4"

[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
env_logger = "0.11"
tokio = {{ version = "1", features = ["rt-multi-thread"] }}
reqwest = {{ version = "0.13", default-features = false, features = ["native-tls", "json", "charset"] }}

[target.'cfg(target_arch = "wasm32")'.dependencies]
wasm-bindgen = "0.2.130"
wasm-bindgen-futures = "0.4.80"
web-sys = {{ version = "0.3", features = ["Document", "Element", "HtmlCanvasElement", "Window"] }}
reqwest = {{ version = "0.13", default-features = false, features = ["json", "charset"] }}

[profile.release]
opt-level = 2
"#,
        pkg = package_name,
        lib_name = lib_name,
        desc = format!("Generated SAP Fiori Rust app for {}", title),
    )
}

const RENDER_TRUNK_TOML: &str = r#"[build]
target = "index.html"
dist = "dist/wasm"
"#;

fn render_index_html(title: &str) -> String {
    let escaped = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0, user-scalable=no" />
    <title>{escaped} — SAP Fiori Rust/WASM</title>
    <link data-trunk rel="rust" data-wasm-opt="0" />
    <base data-trunk-public-url />
    <style>
        html, body {{
            overflow: hidden;
            margin: 0;
            padding: 0;
            width: 100%;
            height: 100%;
            background: #f5f6f7;
            font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
        }}
        canvas {{
            position: absolute;
            top: 0;
            left: 0;
            width: 100%;
            height: 100%;
            display: block;
        }}
        #loading_text {{
            position: absolute;
            top: 50%;
            left: 50%;
            transform: translate(-50%, -50%);
            text-align: center;
            color: #0070f2;
            font-size: 16px;
            font-weight: 600;
        }}
    </style>
</head>
<body>
    <canvas id="the_canvas_id"></canvas>
    <div id="loading_text">Loading {escaped} (WebAssembly)...</div>
</body>
</html>
"#
    )
}

const RENDER_LIB_RS: &str = r#"pub mod app;
pub mod domain;
pub mod odata;
pub mod rules;
"#;

fn render_main_rs(lib_name: &str, app_title: &str) -> String {
    format!(
        r##"#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use {lib_name}::app::FioriGeneratedApp;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result<()> {{
    env_logger::init();
    let native_options = eframe::NativeOptions {{
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360.0, 840.0])
            .with_min_inner_size([920.0, 620.0]),
        ..Default::default()
    }};
    eframe::run_native(
        {app_title:?},
        native_options,
        Box::new(|cc| Ok(Box::new(FioriGeneratedApp::new(cc)))),
    )
}}

#[cfg(target_arch = "wasm32")]
fn main() {{
    use wasm_bindgen::JsCast as _;

    eframe::WebLogger::init(log::LevelFilter::Info).ok();
    let web_options = eframe::WebOptions::default();

    wasm_bindgen_futures::spawn_local(async {{
        let window = web_sys::window().expect("no global window");
        let document = window.document().expect("no document");
        let canvas = document
            .get_element_by_id("the_canvas_id")
            .expect("missing canvas #the_canvas_id")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("#the_canvas_id is not an HtmlCanvasElement");
        if let Some(loading) = document.get_element_by_id("loading_text") {{
            loading.remove();
        }}
        let start_res = eframe::WebRunner::new()
            .start(
                canvas,
                web_options,
                Box::new(|cc| Ok(Box::new(FioriGeneratedApp::new(cc)))),
            )
            .await;
        if let Err(err) = start_res {{
            log::error!("eframe start failed: {{err:?}}");
        }}
    }});
}}
"##,
        lib_name = lib_name,
        app_title = app_title,
    )
}

fn render_domain_rs(
    entity: &EntityAppSpec,
    row_struct_name: &str,
    fields: &[NormalizedField],
    actions: &[NormalizedAction],
    enhancement: &RuleEnhancementSpec,
) -> String {
    let mut s = String::new();
    writeln!(s, "use serde::{{Deserialize, Serialize}};").ok();
    writeln!(s).ok();

    // FieldId enum
    writeln!(
        s,
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]"
    )
    .ok();
    writeln!(s, "pub enum FieldId {{").ok();
    for f in fields {
        writeln!(s, "    {},", f.variant_name).ok();
    }
    writeln!(s, "}}").ok();
    writeln!(s).ok();

    writeln!(s, "impl FieldId {{").ok();
    writeln!(s, "    pub const ALL: &'static [Self] = &[").ok();
    for f in fields {
        writeln!(s, "        Self::{},", f.variant_name).ok();
    }
    writeln!(s, "    ];").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn edm_name(self) -> &'static str {{").ok();
    writeln!(s, "        match self {{").ok();
    for f in fields {
        writeln!(
            s,
            "            Self::{} => {:?},",
            f.variant_name, f.raw_name
        )
        .ok();
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn label(self) -> &'static str {{").ok();
    writeln!(s, "        match self {{").ok();
    for f in fields {
        writeln!(s, "            Self::{} => {:?},", f.variant_name, f.label).ok();
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn is_key(self) -> bool {{").ok();
    writeln!(s, "        matches!(self,").ok();
    let keys: Vec<String> = fields
        .iter()
        .filter(|f| f.is_key)
        .map(|f| format!("Self::{}", f.variant_name))
        .collect();
    if keys.is_empty() {
        writeln!(s, "            Self::{}", fields[0].variant_name).ok();
    } else {
        writeln!(s, "            {}", keys.join(" | ")).ok();
    }
    writeln!(s, "        )").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn is_numeric(self) -> bool {{").ok();
    let numeric: Vec<String> = fields
        .iter()
        .filter(|f| {
            matches!(
                f.edm_type,
                EdmType::Int32 | EdmType::Int64 | EdmType::Decimal | EdmType::Double
            )
        })
        .map(|f| format!("Self::{}", f.variant_name))
        .collect();
    if numeric.is_empty() {
        writeln!(s, "        false").ok();
    } else {
        writeln!(s, "        matches!(self, {})", numeric.join(" | ")).ok();
    }
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn is_bool(self) -> bool {{").ok();
    let bools: Vec<String> = fields
        .iter()
        .filter(|f| matches!(f.edm_type, EdmType::Boolean))
        .map(|f| format!("Self::{}", f.variant_name))
        .collect();
    if bools.is_empty() {
        writeln!(s, "        false").ok();
    } else {
        writeln!(s, "        matches!(self, {})", bools.join(" | ")).ok();
    }
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn default_width(self) -> f32 {{").ok();
    writeln!(s, "        match self {{").ok();
    for f in fields {
        writeln!(s, "            Self::{} => {:.1},", f.variant_name, f.width).ok();
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn from_edm_name(name: &str) -> Option<Self> {{").ok();
    writeln!(
        s,
        "        Self::ALL.iter().copied().find(|f| f.edm_name().eq_ignore_ascii_case(name))"
    )
    .ok();
    writeln!(s, "    }}").ok();
    writeln!(s, "}}").ok();
    writeln!(s).ok();

    // ActionId enum
    writeln!(
        s,
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]"
    )
    .ok();
    writeln!(s, "pub enum ActionId {{").ok();
    for a in actions {
        writeln!(s, "    {},", a.variant_name).ok();
    }
    writeln!(s, "}}").ok();
    writeln!(s).ok();

    writeln!(s, "impl ActionId {{").ok();
    writeln!(s, "    pub const ALL: &'static [Self] = &[").ok();
    for a in actions {
        writeln!(s, "        Self::{},", a.variant_name).ok();
    }
    writeln!(s, "    ];").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn label(self) -> &'static str {{").ok();
    writeln!(s, "        match self {{").ok();
    for a in actions {
        writeln!(s, "            Self::{} => {:?},", a.variant_name, a.label).ok();
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn operation_name(self) -> &'static str {{").ok();
    writeln!(s, "        match self {{").ok();
    for a in actions {
        writeln!(
            s,
            "            Self::{} => {:?},",
            a.variant_name, a.operation_name
        )
        .ok();
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn is_bound(self) -> bool {{").ok();
    writeln!(s, "        match self {{").ok();
    for a in actions {
        writeln!(s, "            Self::{} => {},", a.variant_name, a.is_bound).ok();
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s, "}}").ok();
    writeln!(s).ok();

    // Strongly-typed entity row struct
    writeln!(
        s,
        "#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]"
    )
    .ok();
    writeln!(s, "pub struct {row_struct_name} {{").ok();
    for f in fields {
        writeln!(
            s,
            "    pub {}: {},",
            f.snake_name,
            rust_type_for(&f.edm_type)
        )
        .ok();
    }
    writeln!(s, "}}").ok();
    writeln!(s).ok();

    writeln!(s, "impl {row_struct_name} {{").ok();
    writeln!(s, "    pub fn default_new(seq: usize) -> Self {{").ok();
    writeln!(s, "        Self {{").ok();
    for f in fields {
        let init = match f.edm_type {
            EdmType::Boolean => "false".to_owned(),
            EdmType::Int32 | EdmType::Int64 => "0".to_owned(),
            EdmType::Decimal | EdmType::Double => "0.0".to_owned(),
            _ => {
                if f.is_key {
                    "format!(\"NEW-{:04}\", seq)".to_string()
                } else if f.raw_name.to_ascii_lowercase().contains("status")
                    || f.raw_name.to_ascii_lowercase().contains("decision")
                {
                    "\"OPEN\".to_owned()".to_owned()
                } else {
                    "String::new()".to_owned()
                }
            }
        };
        writeln!(s, "            {}: {init},", f.snake_name).ok();
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    let key_field = fields.iter().find(|f| f.is_key).unwrap_or(&fields[0]);
    writeln!(s, "    pub fn key_string(&self) -> String {{").ok();
    writeln!(
        s,
        "        self.field_display(FieldId::{})",
        key_field.variant_name
    )
    .ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(
        s,
        "    pub fn field_display(&self, field: FieldId) -> String {{"
    )
    .ok();
    writeln!(s, "        match field {{").ok();
    for f in fields {
        match f.edm_type {
            EdmType::Boolean | EdmType::Int32 | EdmType::Int64 => {
                writeln!(
                    s,
                    "            FieldId::{} => self.{}.to_string(),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
            EdmType::Decimal | EdmType::Double => {
                writeln!(
                    s,
                    "            FieldId::{} => format!(\"{{:.2}}\", self.{}),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
            _ => {
                writeln!(
                    s,
                    "            FieldId::{} => self.{}.clone(),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
        }
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(
        s,
        "    pub fn field_f64(&self, field: FieldId) -> Option<f64> {{"
    )
    .ok();
    writeln!(s, "        match field {{").ok();
    for f in fields {
        match f.edm_type {
            EdmType::Int32 | EdmType::Int64 => {
                writeln!(
                    s,
                    "            FieldId::{} => Some(self.{} as f64),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
            EdmType::Decimal | EdmType::Double => {
                writeln!(
                    s,
                    "            FieldId::{} => Some(self.{}),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
            EdmType::Boolean => {
                writeln!(s, "            FieldId::{} => None,", f.variant_name).ok();
            }
            _ => {
                writeln!(
                    s,
                    "            FieldId::{} => self.{}.trim().parse::<f64>().ok(),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
        }
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(
        s,
        "    pub fn field_bool(&self, field: FieldId) -> Option<bool> {{"
    )
    .ok();
    writeln!(s, "        match field {{").ok();
    for f in fields {
        match f.edm_type {
            EdmType::Boolean => {
                writeln!(
                    s,
                    "            FieldId::{} => Some(self.{}),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
            EdmType::Int32 | EdmType::Int64 => {
                writeln!(
                    s,
                    "            FieldId::{} => Some(self.{} != 0),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
            EdmType::Decimal | EdmType::Double => {
                writeln!(
                    s,
                    "            FieldId::{} => Some(self.{}.abs() > f64::EPSILON),",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
            _ => {
                writeln!(
                    s,
                    "            FieldId::{} => match self.{}.trim().to_ascii_lowercase().as_str() {{ \"true\" | \"yes\" | \"1\" => Some(true), \"false\" | \"no\" | \"0\" => Some(false), _ => None }},",
                    f.variant_name, f.snake_name
                ).ok();
            }
        }
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(s, "    pub fn set_field_from_str(&mut self, field: FieldId, raw: &str) -> Result<(), String> {{").ok();
    writeln!(s, "        let trimmed = raw.trim();").ok();
    writeln!(s, "        match field {{").ok();
    for f in fields {
        match f.edm_type {
            EdmType::Boolean => {
                writeln!(
                    s,
                    "            FieldId::{} => {{ let parsed = match trimmed.to_ascii_lowercase().as_str() {{ \"true\" | \"yes\" | \"1\" => true, \"false\" | \"no\" | \"0\" => false, _ => return Err(format!(\"expected boolean for {{}}\", field.label())) }}; self.{} = parsed; Ok(()) }}",
                    f.variant_name, f.snake_name
                ).ok();
            }
            EdmType::Int32 => {
                writeln!(
                    s,
                    "            FieldId::{} => {{ self.{} = trimmed.parse::<i32>().map_err(|e| format!(\"invalid integer for {{}}: {{e}}\", field.label()))?; Ok(()) }}",
                    f.variant_name, f.snake_name
                ).ok();
            }
            EdmType::Int64 => {
                writeln!(
                    s,
                    "            FieldId::{} => {{ self.{} = trimmed.parse::<i64>().map_err(|e| format!(\"invalid integer for {{}}: {{e}}\", field.label()))?; Ok(()) }}",
                    f.variant_name, f.snake_name
                ).ok();
            }
            EdmType::Decimal | EdmType::Double => {
                writeln!(
                    s,
                    "            FieldId::{} => {{ self.{} = trimmed.parse::<f64>().map_err(|e| format!(\"invalid decimal for {{}}: {{e}}\", field.label()))?; Ok(()) }}",
                    f.variant_name, f.snake_name
                ).ok();
            }
            _ => {
                writeln!(
                    s,
                    "            FieldId::{} => {{ self.{} = raw.to_owned(); Ok(()) }}",
                    f.variant_name, f.snake_name
                )
                .ok();
            }
        }
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(
        s,
        "    pub fn from_json_object(obj: &serde_json::Map<String, serde_json::Value>) -> Self {{"
    )
    .ok();
    writeln!(s, "        Self {{").ok();
    for f in fields {
        match f.edm_type {
            EdmType::Boolean => {
                writeln!(
                    s,
                    "            {}: obj.get({:?}).and_then(|v| v.as_bool()).unwrap_or(false),",
                    f.snake_name, f.raw_name
                )
                .ok();
            }
            EdmType::Int32 => {
                writeln!(
                    s,
                    "            {}: obj.get({:?}).and_then(|v| v.as_i64()).unwrap_or(0) as i32,",
                    f.snake_name, f.raw_name
                )
                .ok();
            }
            EdmType::Int64 => {
                writeln!(
                    s,
                    "            {}: obj.get({:?}).and_then(|v| v.as_i64()).unwrap_or(0),",
                    f.snake_name, f.raw_name
                )
                .ok();
            }
            EdmType::Decimal | EdmType::Double => {
                writeln!(s, "            {}: obj.get({:?}).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0.0),", f.snake_name, f.raw_name).ok();
            }
            _ => {
                writeln!(
                    s,
                    "            {}: obj.get({:?}).and_then(|v| v.as_str().map(ToOwned::to_owned).or_else(|| if v.is_null() {{ None }} else {{ Some(v.to_string()) }})).unwrap_or_default(),",
                    f.snake_name, f.raw_name
                ).ok();
            }
        }
    }
    writeln!(s, "        }}").ok();
    writeln!(s, "    }}").ok();
    writeln!(s).ok();

    writeln!(
        s,
        "    pub fn to_json_object(&self) -> serde_json::Value {{"
    )
    .ok();
    writeln!(s, "        serde_json::json!({{").ok();
    for f in fields {
        writeln!(s, "            {:?}: self.{},", f.raw_name, f.snake_name).ok();
    }
    writeln!(s, "        }})").ok();
    writeln!(s, "    }}").ok();
    writeln!(s, "}}").ok();
    writeln!(s).ok();

    // Seed rows function
    writeln!(s, "pub fn seed_rows() -> Vec<{row_struct_name}> {{").ok();
    writeln!(s, "    vec![").ok();
    for row_map in &enhancement.seed_rows {
        writeln!(s, "        {row_struct_name} {{").ok();
        for f in fields {
            let expr = render_field_literal(f, row_map.get(&f.raw_name));
            writeln!(s, "            {}: {expr},", f.snake_name).ok();
        }
        writeln!(s, "        }},").ok();
    }
    writeln!(s, "    ]").ok();
    writeln!(s, "}}").ok();
    writeln!(s).ok();

    // Embedded unit test for generated entity + strong typing
    writeln!(s, "#[cfg(test)]").ok();
    writeln!(s, "mod tests {{").ok();
    writeln!(s, "    use super::*;").ok();
    writeln!(s).ok();
    writeln!(s, "    #[test]").ok();
    writeln!(s, "    fn typed_entity_seed_and_json_roundtrip() {{").ok();
    writeln!(s, "        let rows = seed_rows();").ok();
    writeln!(
        s,
        "        assert!(!rows.is_empty(), \"seed rows present for {}\");",
        entity.entity_set
    )
    .ok();
    writeln!(s, "        let first = rows[0].clone();").ok();
    writeln!(s, "        let json = first.to_json_object();").ok();
    writeln!(s, "        let obj = json.as_object().expect(\"object\");").ok();
    writeln!(
        s,
        "        let roundtrip = {row_struct_name}::from_json_object(obj);"
    )
    .ok();
    writeln!(
        s,
        "        assert_eq!(roundtrip.key_string(), first.key_string());"
    )
    .ok();
    writeln!(s, "    }}").ok();
    writeln!(s, "}}").ok();

    s
}

#[allow(clippy::too_many_arguments)]
fn render_rules_rs(
    entity: &EntityAppSpec,
    row_struct_name: &str,
    fields: &[NormalizedField],
    actions: &[NormalizedAction],
    enhancement: &RuleEnhancementSpec,
    service_url: &str,
    odata_version: &str,
) -> String {
    let mut s = String::new();
    writeln!(s, "use serde::{{Deserialize, Serialize}};").ok();
    writeln!(s).ok();
    writeln!(
        s,
        "use crate::domain::{{ActionId, FieldId, {row_struct_name}}};"
    )
    .ok();
    writeln!(s).ok();

    writeln!(
        s,
        r#"#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompareOp {{
    Eq,
    NotEq,
    Contains,
    Gt,
    Gte,
    Lt,
    Lte,
    IsEmpty,
    IsNotEmpty,
}}

impl CompareOp {{
    pub const ALL: &'static [Self] = &[
        Self::Eq,
        Self::NotEq,
        Self::Contains,
        Self::Gt,
        Self::Gte,
        Self::Lt,
        Self::Lte,
        Self::IsEmpty,
        Self::IsNotEmpty,
    ];

    pub fn label(self) -> &'static str {{
        match self {{
            Self::Eq => "==",
            Self::NotEq => "!=",
            Self::Contains => "contains",
            Self::Gt => ">",
            Self::Gte => ">=",
            Self::Lt => "<",
            Self::Lte => "<=",
            Self::IsEmpty => "is empty",
            Self::IsNotEmpty => "not empty",
        }}
    }}
}}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldCondition {{
    pub field: FieldId,
    pub op: CompareOp,
    pub value: String,
}}

impl FieldCondition {{
    pub fn matches(&self, row: &{row_struct_name}) -> bool {{
        let actual = row.field_display(self.field);
        let actual_trim = actual.trim();
        let target_trim = self.value.trim();

        match self.op {{
            CompareOp::IsEmpty => actual_trim.is_empty(),
            CompareOp::IsNotEmpty => !actual_trim.is_empty(),
            CompareOp::Contains => actual_trim
                .to_ascii_lowercase()
                .contains(&target_trim.to_ascii_lowercase()),
            CompareOp::Eq => {{
                if let (Some(a), Some(b)) = (row.field_bool(self.field), parse_bool_str(target_trim)) {{
                    return a == b;
                }}
                if let (Some(a), Some(b)) = (row.field_f64(self.field), target_trim.parse::<f64>().ok()) {{
                    return (a - b).abs() < 1e-6;
                }}
                actual_trim.eq_ignore_ascii_case(target_trim)
            }}
            CompareOp::NotEq => !Self {{
                field: self.field,
                op: CompareOp::Eq,
                value: self.value.clone(),
            }}
            .matches(row),
            CompareOp::Gt => cmp_num(row.field_f64(self.field), target_trim, |a, b| a > b),
            CompareOp::Gte => cmp_num(row.field_f64(self.field), target_trim, |a, b| a >= b),
            CompareOp::Lt => cmp_num(row.field_f64(self.field), target_trim, |a, b| a < b),
            CompareOp::Lte => cmp_num(row.field_f64(self.field), target_trim, |a, b| a <= b),
        }}
    }}
}}

fn parse_bool_str(s: &str) -> Option<bool> {{
    match s.to_ascii_lowercase().as_str() {{
        "true" | "yes" | "1" => Some(true),
        "false" | "no" | "0" => Some(false),
        _ => None,
    }}
}}

fn cmp_num(actual: Option<f64>, target: &str, pred: fn(f64, f64) -> bool) -> bool {{
    match (actual, target.parse::<f64>().ok()) {{
        (Some(a), Some(b)) => pred(a, b),
        _ => false,
    }}
}}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonRule {{
    pub action: ActionId,
    pub always_hidden: bool,
    pub hide_when: Option<FieldCondition>,
    pub disable_when: Option<FieldCondition>,
}}

impl ButtonRule {{
    pub fn is_visible(&self, selected: Option<&{row_struct_name}>) -> bool {{
        if self.always_hidden {{
            return false;
        }}
        if let (Some(cond), Some(row)) = (&self.hide_when, selected) {{
            if cond.matches(row) {{
                return false;
            }}
        }}
        true
    }}

    pub fn is_enabled(&self, selected: Option<&{row_struct_name}>) -> bool {{
        if self.action.is_bound() && selected.is_none() {{
            return false;
        }}
        if let (Some(cond), Some(row)) = (&self.disable_when, selected) {{
            if cond.matches(row) {{
                return false;
            }}
        }}
        true
    }}
}}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionEffect {{
    SetField {{ field: FieldId, value: String }},
    RunODataAction {{ action: ActionId }},
    FlagMessage {{ message: String }},
}}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataActionRule {{
    pub name: String,
    pub enabled: bool,
    pub condition: FieldCondition,
    pub effect: ActionEffect,
    pub auto_apply: bool,
}}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnSpec {{
    pub field: FieldId,
    pub visible: bool,
    pub width: f32,
}}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterSpec {{
    pub field: FieldId,
    pub enabled: bool,
}}

#[derive(Debug, Clone, Default)]
pub struct RuleRunOutcome {{
    pub matched_count: usize,
    pub updated_count: usize,
    pub messages: Vec<String>,
    pub triggered_actions: Vec<(String, ActionId)>,
}}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeLayoutConfig {{
    pub columns: Vec<ColumnSpec>,
    pub filters: Vec<FilterSpec>,
    pub button_rules: Vec<ButtonRule>,
    pub data_rules: Vec<DataActionRule>,
    pub odata_url: String,
    pub odata_version: String,
    pub dark_mode: bool,
}}

impl RuntimeLayoutConfig {{
    pub fn ensure_button_rule(&mut self, action: ActionId) -> &mut ButtonRule {{
        if let Some(pos) = self.button_rules.iter().position(|r| r.action == action) {{
            return &mut self.button_rules[pos];
        }}
        self.button_rules.push(ButtonRule {{
            action,
            always_hidden: false,
            hide_when: None,
            disable_when: None,
        }});
        self.button_rules.last_mut().expect("just pushed")
    }}

    pub fn is_button_visible(&self, action: ActionId, selected: Option<&{row_struct_name}>) -> bool {{
        self.button_rules
            .iter()
            .find(|r| r.action == action)
            .is_none_or(|r| r.is_visible(selected))
    }}

    pub fn is_button_enabled(&self, action: ActionId, selected: Option<&{row_struct_name}>) -> bool {{
        match self.button_rules.iter().find(|r| r.action == action) {{
            Some(rule) => rule.is_enabled(selected),
            None => !(action.is_bound() && selected.is_none()),
        }}
    }}

    pub fn apply_data_rules(&self, rows: &mut [{row_struct_name}], auto_only: bool) -> RuleRunOutcome {{
        let mut outcome = RuleRunOutcome::default();
        for rule in &self.data_rules {{
            if !rule.enabled || (auto_only && !rule.auto_apply) {{
                continue;
            }}
            for row in rows.iter_mut() {{
                if rule.condition.matches(row) {{
                    outcome.matched_count += 1;
                    match &rule.effect {{
                        ActionEffect::SetField {{ field, value }} => {{
                            if row.set_field_from_str(*field, value).is_ok() {{
                                outcome.updated_count += 1;
                            }}
                        }}
                        ActionEffect::RunODataAction {{ action }} => {{
                            outcome.triggered_actions.push((row.key_string(), *action));
                        }}
                        ActionEffect::FlagMessage {{ message }} => {{
                            outcome.messages.push(format!("{{}}: {{}}", row.key_string(), message));
                        }}
                    }}
                }}
            }}
        }}
        outcome
    }}

    pub fn to_pretty_json(&self) -> Result<String, serde_json::Error> {{
        serde_json::to_string_pretty(self)
    }}

    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {{
        serde_json::from_str(raw)
    }}
}}
"#
    ).ok();

    // Default layout initialization
    let initial_col_names: BTreeSet<&str> = entity
        .list
        .columns
        .iter()
        .map(|c| c.property.as_str())
        .collect();
    let initial_filter_names: BTreeSet<&str> = entity
        .list
        .selection_fields
        .iter()
        .map(|c| c.property.as_str())
        .collect();

    // Order columns: list.columns first, then remaining entity fields (hidden initially).
    let mut ordered_fields: Vec<(&NormalizedField, bool)> = Vec::new();
    for col in &entity.list.columns {
        if let Some(nf) = fields.iter().find(|f| f.raw_name == col.property)
            && !ordered_fields
                .iter()
                .any(|(x, _)| x.raw_name == nf.raw_name)
        {
            ordered_fields.push((nf, true));
        }
    }
    for nf in fields {
        if !ordered_fields
            .iter()
            .any(|(x, _)| x.raw_name == nf.raw_name)
        {
            let vis = initial_col_names.is_empty() && ordered_fields.len() < 7;
            ordered_fields.push((nf, vis));
        }
    }

    writeln!(s, "impl Default for RuntimeLayoutConfig {{").ok();
    writeln!(s, "    fn default() -> Self {{").ok();
    writeln!(s, "        let columns = vec![").ok();
    for (nf, vis) in &ordered_fields {
        writeln!(
            s,
            "            ColumnSpec {{ field: FieldId::{}, visible: {}, width: {:.1} }},",
            nf.variant_name, vis, nf.width
        )
        .ok();
    }
    writeln!(s, "        ];").ok();

    writeln!(s, "        let filters = vec![").ok();
    for nf in fields {
        let enabled = initial_filter_names.contains(nf.raw_name.as_str());
        writeln!(
            s,
            "            FilterSpec {{ field: FieldId::{}, enabled: {} }},",
            nf.variant_name, enabled
        )
        .ok();
    }
    writeln!(s, "        ];").ok();

    writeln!(s, "        let button_rules = vec![").ok();
    for br in &enhancement.button_rules {
        if let Some(act) = match_action_for_name(&br.action_name, actions) {
            writeln!(s, "            ButtonRule {{").ok();
            writeln!(s, "                action: ActionId::{},", act.variant_name).ok();
            writeln!(s, "                always_hidden: false,").ok();
            if let Some(hw) = &br.hide_when {
                if let Some(cond_code) = render_condition_literal(hw, fields) {
                    writeln!(s, "                hide_when: Some({cond_code}),").ok();
                } else {
                    writeln!(s, "                hide_when: None,").ok();
                }
            } else {
                writeln!(s, "                hide_when: None,").ok();
            }
            if let Some(dw) = &br.disable_when {
                if let Some(cond_code) = render_condition_literal(dw, fields) {
                    writeln!(s, "                disable_when: Some({cond_code}),").ok();
                } else {
                    writeln!(s, "                disable_when: None,").ok();
                }
            } else {
                writeln!(s, "                disable_when: None,").ok();
            }
            writeln!(s, "            }},").ok();
        }
    }
    writeln!(s, "        ];").ok();

    writeln!(s, "        let data_rules = vec![").ok();
    for dr in &enhancement.data_action_rules {
        if let (Some(cond_code), Some(target_nf)) = (
            render_condition_literal(&dr.condition, fields),
            fields.iter().find(|f| f.raw_name == dr.target_field),
        ) {
            writeln!(s, "            DataActionRule {{").ok();
            writeln!(s, "                name: {:?}.to_owned(),", dr.name).ok();
            writeln!(s, "                enabled: true,").ok();
            writeln!(s, "                condition: {cond_code},").ok();
            writeln!(
                s,
                "                effect: ActionEffect::SetField {{ field: FieldId::{}, value: {:?}.to_owned() }},",
                target_nf.variant_name, dr.set_value
            )
            .ok();
            writeln!(s, "                auto_apply: {},", dr.auto_apply).ok();
            writeln!(s, "            }},").ok();
        }
    }
    writeln!(s, "        ];").ok();

    writeln!(
        s,
        r#"        Self {{
            columns,
            filters,
            button_rules,
            data_rules,
            odata_url: {url:?}.to_owned(),
            odata_version: {ver:?}.to_owned(),
            dark_mode: false,
        }}
    }}
}}

#[cfg(test)]
mod tests {{
    use super::*;
    use crate::domain::seed_rows;

    #[test]
    fn default_layout_json_roundtrip_and_rules_evaluate() {{
        let cfg = RuntimeLayoutConfig::default();
        let json = cfg.to_pretty_json().expect("serialize");
        let parsed = RuntimeLayoutConfig::from_json(&json).expect("deserialize");
        assert_eq!(parsed.columns.len(), cfg.columns.len());
        let mut rows = seed_rows();
        let _outcome = parsed.apply_data_rules(&mut rows, false);
    }}
}}
"#,
        url = service_url,
        ver = odata_version,
    )
    .ok();

    s
}

fn render_odata_rs(
    entity: &EntityAppSpec,
    row_struct_name: &str,
    actions: &[NormalizedAction],
    _odata_version: &str,
) -> String {
    let key_prop = entity
        .keys
        .first()
        .cloned()
        .unwrap_or_else(|| "ID".to_owned());
    let _ = actions;
    format!(
        r##"use std::sync::mpsc::Sender;

use reqwest::Client;
use serde_json::Value;

use crate::domain::{{ActionId, {row_struct_name}}};

#[derive(Debug)]
pub enum ODataEvent {{
    Fetched(Result<Vec<{row_struct_name}>, String>),
    ActionResult(Result<String, String>),
}}

pub fn spawn_fetch_rows(
    base_url: String,
    user: String,
    pass: String,
    search: String,
    tx: Sender<ODataEvent>,
) {{
    spawn_async(async move {{
        let res = fetch_rows_async(&base_url, &user, &pass, &search).await;
        let _ = tx.send(ODataEvent::Fetched(res));
    }});
}}

pub fn spawn_run_action(
    base_url: String,
    user: String,
    pass: String,
    key: String,
    action: ActionId,
    tx: Sender<ODataEvent>,
) {{
    spawn_async(async move {{
        let res = run_action_async(&base_url, &user, &pass, &key, action).await;
        let _ = tx.send(ODataEvent::ActionResult(res));
    }});
}}

async fn fetch_rows_async(
    base_url: &str,
    user: &str,
    pass: &str,
    search: &str,
) -> Result<Vec<{row_struct_name}>, String> {{
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || !trimmed.starts_with("http") {{
        return Err("Configure an http(s) SAP Gateway OData URL or stay in Demo Seed mode.".to_owned());
    }}
    let mut url = format!("{{trimmed}}/{entity_set}?$top=100&$format=json");
    if !search.trim().is_empty() {{
        let encoded = urlencoding::encode(search.trim());
        url.push_str(&format!("&$search={{encoded}}"));
    }}

    let client = Client::new();
    let mut req = client.get(&url).header("Accept", "application/json");
    if !user.trim().is_empty() {{
        req = req.basic_auth(user.trim(), Some(pass));
    }}

    let resp = req.send().await.map_err(|e| format!("HTTP send error: {{e}}"))?;
    let status = resp.status();
    let json: Value = resp.json().await.map_err(|e| format!("JSON parse error: {{e}}"))?;
    if !status.is_success() {{
        return Err(format!("OData returned HTTP {{status}}"));
    }}

    let arr = json
        .get("value")
        .and_then(|v| v.as_array())
        .or_else(|| json.get("d").and_then(|d| d.get("results")).and_then(|v| v.as_array()))
        .or_else(|| json.get("d").and_then(|v| v.as_array()))
        .ok_or_else(|| "Unexpected OData JSON payload (expected 'value' or 'd.results')".to_owned())?;

    let mut rows = Vec::with_capacity(arr.len());
    for item in arr {{
        if let Some(obj) = item.as_object() {{
            rows.push({row_struct_name}::from_json_object(obj));
        }}
    }}
    Ok(rows)
}}

async fn run_action_async(
    base_url: &str,
    user: &str,
    pass: &str,
    key: &str,
    action: ActionId,
) -> Result<String, String> {{
    let trimmed = base_url.trim().trim_end_matches('/');
    if !trimmed.starts_with("http") {{
        return Err("Not an http(s) URL".to_owned());
    }}
    let op = action.operation_name();
    let escaped_key = urlencoding::encode(key);
    let endpoint = if action.is_bound() {{
        format!("{{trimmed}}/{entity_set}({key_prop}='{{escaped_key}}')/{{op}}")
    }} else {{
        format!("{{trimmed}}/{{op}}")
    }};

    let client = Client::new();
    let mut req = client
        .post(&endpoint)
        .header("Accept", "application/json")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(&serde_json::json!({{}}));
    if !user.trim().is_empty() {{
        req = req.basic_auth(user.trim(), Some(pass));
    }}
    let resp = req.send().await.map_err(|e| format!("Action request error: {{e}}"))?;
    if !resp.status().is_success() {{
        return Err(format!("Action {{op}} failed with HTTP {{}}", resp.status()));
    }}
    Ok(format!("Executed {{}} on {{key}} (HTTP {{}})", action.label(), resp.status()))
}}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_async<F: std::future::Future<Output = ()> + Send + 'static>(fut: F) {{
    std::thread::spawn(move || {{
        if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {{
            rt.block_on(fut);
        }}
    }});
}}

#[cfg(target_arch = "wasm32")]
fn spawn_async<F: std::future::Future<Output = ()> + 'static>(fut: F) {{
    wasm_bindgen_futures::spawn_local(fut);
}}
"##,
        entity_set = entity.entity_set,
        key_prop = key_prop,
    )
}

fn render_app_rs(
    report: &InspectionReport,
    entity: &EntityAppSpec,
    row_struct_name: &str,
) -> String {
    format!(
        r##"use std::collections::BTreeMap;
use std::sync::mpsc::{{self, Receiver, Sender}};

use egui::{{Color32, CornerRadius, RichText, Stroke}};
use egui_extras::{{Column, TableBuilder}};
use web_time::Instant;

use crate::domain::{{seed_rows, ActionId, FieldId, {row_struct_name}}};
use crate::odata::{{spawn_fetch_rows, spawn_run_action, ODataEvent}};
use crate::rules::{{
    ActionEffect, CompareOp, DataActionRule, FieldCondition, RuntimeLayoutConfig,
}};

const PERSIST_KEY: &str = "fiori_generated_layout_v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceMode {{
    DemoSeed,
    LiveOData,
}}

struct NewRuleDraft {{
    name: String,
    cond_field: FieldId,
    cond_op: CompareOp,
    cond_value: String,
    target_field: FieldId,
    target_value: String,
    flag_message: String,
    effect_kind: usize,
    auto_apply: bool,
}}

impl Default for NewRuleDraft {{
    fn default() -> Self {{
        Self {{
            name: "Highlight Flagged Item".to_owned(),
            cond_field: FieldId::ALL[0],
            cond_op: CompareOp::NotEq,
            cond_value: String::new(),
            target_field: *FieldId::ALL.last().unwrap_or(&FieldId::ALL[0]),
            target_value: "UPDATED".to_owned(),
            flag_message: "Rule matched row".to_owned(),
            effect_kind: 0,
            auto_apply: false,
        }}
    }}
}}

pub struct FioriGeneratedApp {{
    layout: RuntimeLayoutConfig,
    source_mode: SourceMode,
    odata_user: String,
    odata_pass: String,
    rows: Vec<{row_struct_name}>,
    selected_idx: Option<usize>,
    edit_buffers: BTreeMap<FieldId, String>,
    edit_error: Option<String>,
    search_query: String,
    filter_values: BTreeMap<FieldId, String>,
    status_banner: String,
    inflight: bool,
    last_refresh: Instant,
    tx: Sender<ODataEvent>,
    rx: Receiver<ODataEvent>,
    show_columns_modal: bool,
    show_filters_modal: bool,
    show_rules_modal: bool,
    show_json_modal: bool,
    table_epoch: u64,
    json_editor: String,
    rule_draft: NewRuleDraft,
}}

impl FioriGeneratedApp {{
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {{
        install_horizon_themes(&cc.egui_ctx);

        let mut layout = cc
            .storage
            .and_then(|s| eframe::get_value::<RuntimeLayoutConfig>(s, PERSIST_KEY))
            .unwrap_or_default();

        // Ensure newly added entity fields appear cleanly even with older persisted configs.
        for field in FieldId::ALL {{
            if !layout.columns.iter().any(|c| c.field == *field) {{
                layout.columns.push(crate::rules::ColumnSpec {{
                    field: *field,
                    visible: false,
                    width: field.default_width(),
                }});
            }}
            if !layout.filters.iter().any(|f| f.field == *field) {{
                layout.filters.push(crate::rules::FilterSpec {{
                    field: *field,
                    enabled: false,
                }});
            }}
        }}

        cc.egui_ctx.set_theme(if layout.dark_mode {{
            egui::Theme::Dark
        }} else {{
            egui::Theme::Light
        }});

        let mut rows = seed_rows();
        let init_outcome = layout.apply_data_rules(&mut rows, true);
        let status_banner = if init_outcome.updated_count > 0 {{
            format!(
                "Loaded {{}} seeded records (auto-applied rules to {{}} fields)",
                rows.len(),
                init_outcome.updated_count
            )
        }} else {{
            format!(
                "Loaded {{}} strongly-typed {{}} records — use Columns / Filters / Rules to adapt live",
                rows.len(),
                {entity_set:?}
            )
        }};

        let (tx, rx) = mpsc::channel();
        let json_editor = layout.to_pretty_json().unwrap_or_default();
        let mut app = Self {{
            layout,
            source_mode: SourceMode::DemoSeed,
            odata_user: String::new(),
            odata_pass: String::new(),
            rows,
            selected_idx: None,
            edit_buffers: BTreeMap::new(),
            edit_error: None,
            search_query: String::new(),
            filter_values: BTreeMap::new(),
            status_banner,
            inflight: false,
            last_refresh: Instant::now(),
            tx,
            rx,
            show_columns_modal: false,
            show_filters_modal: false,
            show_rules_modal: false,
            show_json_modal: false,
            table_epoch: 0,
            json_editor,
            rule_draft: NewRuleDraft::default(),
        }};
        if !app.rows.is_empty() {{
            app.select_row(Some(0));
        }}
        app
    }}

    fn select_row(&mut self, idx: Option<usize>) {{
        self.selected_idx = idx;
        self.edit_buffers.clear();
        self.edit_error = None;
        if let Some(i) = idx {{
            if let Some(row) = self.rows.get(i) {{
                for field in FieldId::ALL {{
                    self.edit_buffers.insert(*field, row.field_display(*field));
                }}
            }}
        }}
    }}

    fn filtered_indices(&self) -> Vec<usize> {{
        let q = self.search_query.trim().to_ascii_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {{
                if !q.is_empty() {{
                    let any_match = FieldId::ALL
                        .iter()
                        .any(|f| row.field_display(*f).to_ascii_lowercase().contains(&q));
                    if !any_match {{
                        return false;
                    }}
                }}
                for flt in self.layout.filters.iter().filter(|f| f.enabled) {{
                    if let Some(val) = self.filter_values.get(&flt.field) {{
                        let needle = val.trim().to_ascii_lowercase();
                        if !needle.is_empty()
                            && !row
                                .field_display(flt.field)
                                .to_ascii_lowercase()
                                .contains(&needle)
                        {{
                            return false;
                        }}
                    }}
                }}
                true
            }})
            .map(|(idx, _)| idx)
            .collect()
    }}

    fn trigger_refresh(&mut self) {{
        self.last_refresh = Instant::now();
        match self.source_mode {{
            SourceMode::DemoSeed => {{
                self.rows = seed_rows();
                let res = self.layout.apply_data_rules(&mut self.rows, true);
                self.select_row((!self.rows.is_empty()).then_some(0));
                self.status_banner = format!(
                    "Reloaded {{}} demo records (auto-rules touched {{}})",
                    self.rows.len(),
                    res.updated_count
                );
            }}
            SourceMode::LiveOData => {{
                self.inflight = true;
                self.status_banner = format!("Fetching live OData from {{}} ...", self.layout.odata_url);
                spawn_fetch_rows(
                    self.layout.odata_url.clone(),
                    self.odata_user.clone(),
                    self.odata_pass.clone(),
                    self.search_query.clone(),
                    self.tx.clone(),
                );
            }}
        }}
    }}

    fn run_action(&mut self, action: ActionId) {{
        let key = self
            .selected_idx
            .and_then(|i| self.rows.get(i))
            .map(|r| r.key_string())
            .unwrap_or_default();

        if self.source_mode == SourceMode::LiveOData {{
            self.inflight = true;
            spawn_run_action(
                self.layout.odata_url.clone(),
                self.odata_user.clone(),
                self.odata_pass.clone(),
                key,
                action,
                self.tx.clone(),
            );
            return;
        }}

        // Offline strongly-typed action handler
        let mut msg = format!("Executed action '{{}}' (offline demo mode)", action.label());
        if let Some(idx) = self.selected_idx {{
            if let Some(row) = self.rows.get_mut(idx) {{
                // Apply sensible state update if entity has a Status/Decision/Approved field
                let lower_op = action.operation_name().to_ascii_lowercase();
                for field in FieldId::ALL {{
                    let fname = field.edm_name().to_ascii_lowercase();
                    if field.is_bool() && (fname.contains("release") || fname.contains("approv")) {{
                        let flag = !(lower_op.contains("cancel") || lower_op.contains("block") || lower_op.contains("reject"));
                        let _ = row.set_field_from_str(*field, if flag {{ "true" }} else {{ "false" }});
                    }} else if fname.contains("status") || fname.contains("decision") {{
                        let next_status = if lower_op.contains("cancel") || lower_op.contains("block") || lower_op.contains("reject") {{
                            "BLOCKED"
                        }} else if lower_op.contains("accept") || lower_op.contains("approv") {{
                            "APPROVED"
                        }} else {{
                            "RELEASED"
                        }};
                        let _ = row.set_field_from_str(*field, next_status);
                    }}
                }}
                msg = format!("Executed '{{}}' on {{}}", action.label(), row.key_string());
            }}
            self.select_row(Some(idx));
        }}
        self.status_banner = msg;
    }}

    fn execute_all_data_rules(&mut self) {{
        let outcome = self.layout.apply_data_rules(&mut self.rows, false);
        if self.source_mode == SourceMode::LiveOData {{
            for (key, act) in &outcome.triggered_actions {{
                spawn_run_action(
                    self.layout.odata_url.clone(),
                    self.odata_user.clone(),
                    self.odata_pass.clone(),
                    key.clone(),
                    *act,
                    self.tx.clone(),
                );
            }}
        }}
        if let Some(idx) = self.selected_idx {{
            self.select_row(Some(idx));
        }}
        self.status_banner = if outcome.messages.is_empty() {{
            format!(
                "Data rules evaluated: {{}} matches, {{}} fields updated, {{}} actions triggered",
                outcome.matched_count,
                outcome.updated_count,
                outcome.triggered_actions.len()
            )
        }} else {{
            outcome.messages.join(" | ")
        }};
    }}

    fn poll_odata(&mut self) {{
        while let Ok(ev) = self.rx.try_recv() {{
            self.inflight = false;
            match ev {{
                ODataEvent::Fetched(Ok(mut rows)) => {{
                    let outcome = self.layout.apply_data_rules(&mut rows, true);
                    self.rows = rows;
                    self.select_row((!self.rows.is_empty()).then_some(0));
                    self.status_banner = format!(
                        "Loaded {{}} live OData rows (rules updated {{}} fields)",
                        self.rows.len(),
                        outcome.updated_count
                    );
                }}
                ODataEvent::Fetched(Err(err)) => {{
                    self.status_banner = format!("OData error: {{err}}");
                }}
                ODataEvent::ActionResult(Ok(msg)) => {{
                    self.status_banner = msg;
                }}
                ODataEvent::ActionResult(Err(err)) => {{
                    self.status_banner = format!("Action error: {{err}}");
                }}
            }}
        }}
    }}
}}

impl eframe::App for FioriGeneratedApp {{
    fn save(&mut self, storage: &mut dyn eframe::Storage) {{
        eframe::set_value(storage, PERSIST_KEY, &self.layout);
    }}

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {{
        self.poll_odata();
        if self.inflight {{
            ui.ctx().request_repaint();
        }}

        let filtered = self.filtered_indices();
        let selected_row = self.selected_idx.and_then(|i| self.rows.get(i)).cloned();

        // Top SAP Fiori Horizon Shell Bar
        egui::Panel::top("shell_bar").show(ui, |ui| {{
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {{
                ui.label(
                    RichText::new({app_title:?})
                        .size(18.0)
                        .strong()
                        .color(ui.visuals().hyperlink_color),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "{{}} / {{}} {{}}",
                        filtered.len(),
                        self.rows.len(),
                        {entity_set:?}
                    ))
                    .small(),
                );
                ui.separator();

                if ui.selectable_label(self.source_mode == SourceMode::DemoSeed, "Demo Seed").clicked() {{
                    self.source_mode = SourceMode::DemoSeed;
                    self.trigger_refresh();
                }}
                if ui.selectable_label(self.source_mode == SourceMode::LiveOData, "Live OData").clicked() {{
                    self.source_mode = SourceMode::LiveOData;
                }}

                if ui.button("↻ Refresh").clicked() {{
                    self.trigger_refresh();
                }}

                ui.separator();
                if ui.button("⚙ Columns").clicked() {{
                    self.show_columns_modal = true;
                }}
                if ui.button("⚙ Adapt Filters").clicked() {{
                    self.show_filters_modal = true;
                }}
                if ui.button("⚙ Rules & Actions").clicked() {{
                    self.show_rules_modal = true;
                }}
                if ui.button("💾 Variant JSON").clicked() {{
                    self.json_editor = self.layout.to_pretty_json().unwrap_or_default();
                    self.show_json_modal = true;
                }}

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {{
                    let theme_btn = if self.layout.dark_mode {{ "☀ Light" }} else {{ "🌙 Dark" }};
                    if ui.button(theme_btn).clicked() {{
                        self.layout.dark_mode = !self.layout.dark_mode;
                        ui.ctx().set_theme(if self.layout.dark_mode {{
                            egui::Theme::Dark
                        }} else {{
                            egui::Theme::Light
                        }});
                    }}
                    if ui.button("🔄 Reset Layout").clicked() {{
                        let url = self.layout.odata_url.clone();
                        let dark = self.layout.dark_mode;
                        self.layout = RuntimeLayoutConfig::default();
                        self.layout.odata_url = url;
                        self.layout.dark_mode = dark;
                        self.table_epoch = self.table_epoch.wrapping_add(1);
                        self.status_banner = "Reset columns, filters & rules to generator defaults".to_owned();
                    }}
                }});
            }});

            if self.source_mode == SourceMode::LiveOData {{
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {{
                    ui.label("OData URL:");
                    ui.add(egui::TextEdit::singleline(&mut self.layout.odata_url).desired_width(420.0));
                    ui.label("User:");
                    ui.add(egui::TextEdit::singleline(&mut self.odata_user).desired_width(110.0));
                    ui.label("Pass:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.odata_pass)
                            .password(true)
                            .desired_width(110.0),
                    );
                    if ui.button("Connect & Fetch").clicked() {{
                        self.trigger_refresh();
                    }}
                }});
            }}
            ui.add_space(4.0);
        }});

        // Bottom Status Bar
        egui::Panel::bottom("status_bar").show(ui, |ui| {{
            ui.horizontal(|ui| {{
                ui.label(RichText::new(&self.status_banner).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {{
                    let elapsed = self.last_refresh.elapsed().as_secs();
                    ui.label(RichText::new(format!("Updated {{elapsed}}s ago | OData {{}}", self.layout.odata_version)).small());
                }});
            }});
        }});

        // Object Page Inspector Right Panel
        egui::Panel::right("object_inspector")
            .default_size(360.0)
            .min_size(280.0)
            .show(ui, |ui| {{
                ui.heading("Object Inspector");
                ui.separator();

                if let Some(sel_idx) = self.selected_idx {{
                    if let Some(row) = self.rows.get(sel_idx).cloned() {{
                        ui.label(
                            RichText::new(format!("Key: {{}}", row.key_string()))
                                .strong()
                                .color(ui.visuals().hyperlink_color),
                        );
                        ui.add_space(4.0);

                        // Dynamic Action Buttons (bound rules control hidden/disabled on the fly)
                        ui.horizontal_wrapped(|ui| {{
                            for action in ActionId::ALL {{
                                if !self.layout.is_button_visible(*action, Some(&row)) {{
                                    continue;
                                }}
                                let enabled = self.layout.is_button_enabled(*action, Some(&row));
                                if ui
                                    .add_enabled(enabled, egui::Button::new(action.label()))
                                    .clicked()
                                {{
                                    self.run_action(*action);
                                }}
                            }}
                        }});

                        ui.separator();
                        if let Some(err) = &self.edit_error {{
                            ui.label(RichText::new(err).color(Color32::from_rgb(200, 35, 45)).small());
                        }}

                        egui::ScrollArea::vertical().show(ui, |ui| {{
                            egui::Grid::new("object_fields_grid")
                                .num_columns(2)
                                .spacing([10.0, 6.0])
                                .show(ui, |ui| {{
                                    for field in FieldId::ALL {{
                                        ui.label(RichText::new(field.label()).strong());
                                        let buf = self
                                            .edit_buffers
                                            .entry(*field)
                                            .or_insert_with(|| row.field_display(*field));
                                        let changed = ui
                                            .add_enabled(
                                                !field.is_key(),
                                                egui::TextEdit::singleline(buf).desired_width(180.0),
                                            )
                                            .changed();
                                        if changed {{
                                            let next_val = buf.clone();
                                            if let Some(mut_row) = self.rows.get_mut(sel_idx) {{
                                                match mut_row.set_field_from_str(*field, &next_val) {{
                                                    Ok(()) => self.edit_error = None,
                                                    Err(e) => self.edit_error = Some(e),
                                                }}
                                            }}
                                        }}
                                        ui.end_row();
                                    }}
                                }});
                        }});
                    }}
                }} else {{
                    ui.label("Select any row in the Worklist table to inspect or edit fields.");
                }}
            }});

        // Central Dynamic FilterBar + Strongly-Typed Resizable Worklist Table
        egui::CentralPanel::default().show(ui, |ui| {{
            // Dynamic FilterBar
            ui.group(|ui| {{
                ui.horizontal_wrapped(|ui| {{
                    ui.label(RichText::new("Search:").strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .hint_text("Quick filter across all columns...")
                            .desired_width(210.0),
                    );

                    for flt in self.layout.filters.iter().filter(|f| f.enabled) {{
                        ui.label(format!("{{}}:", flt.field.label()));
                        let val = self.filter_values.entry(flt.field).or_default();
                        ui.add(egui::TextEdit::singleline(val).desired_width(110.0));
                    }}

                    if ui.button("Clear Filters").clicked() {{
                        self.search_query.clear();
                        self.filter_values.clear();
                    }}
                }});
            }});

            ui.add_space(4.0);

            // Toolbar actions strip
            ui.horizontal_wrapped(|ui| {{
                if ui.button("+ New Record").clicked() {{
                    let seq = self.rows.len() + 101;
                    self.rows.push({row_struct_name}::default_new(seq));
                    let new_idx = self.rows.len() - 1;
                    self.select_row(Some(new_idx));
                    self.status_banner = "Added strongly-typed record".to_owned();
                }}
                if ui.button("▶ Run Data Rules").clicked() {{
                    self.execute_all_data_rules();
                }}

                ui.separator();
                for action in ActionId::ALL {{
                    if !self.layout.is_button_visible(*action, selected_row.as_ref()) {{
                        continue;
                    }}
                    let enabled = self.layout.is_button_enabled(*action, selected_row.as_ref());
                    if ui
                        .add_enabled(enabled, egui::Button::new(action.label()))
                        .clicked()
                    {{
                        self.run_action(*action);
                    }}
                }}
            }});

            ui.add_space(6.0);

            // Strongly-typed dynamic TableBuilder
            let visible_cols: Vec<(FieldId, f32)> = self
                .layout
                .columns
                .iter()
                .filter(|c| c.visible)
                .map(|c| (c.field, c.width))
                .collect();

            if visible_cols.is_empty() {{
                ui.label("All columns hidden. Open '⚙ Columns' in the top bar to add columns.");
                return;
            }}

            let mut clicked_row: Option<usize> = None;
            let mut builder = TableBuilder::new(ui)
                .id_salt(("fiori_table", self.table_epoch))
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click());
            for (_field, width) in &visible_cols {{
                builder = builder.column(Column::initial(*width).at_least(56.0).clip(true));
            }}

            builder
                .header(26.0, |mut header| {{
                    for (field, _) in &visible_cols {{
                        header.col(|ui| {{
                            ui.strong(field.label());
                        }});
                    }}
                }})
                .body(|body| {{
                    body.rows(28.0, filtered.len(), |mut row_ui| {{
                        let data_idx = filtered[row_ui.index()];
                        let selected = self.selected_idx == Some(data_idx);
                        row_ui.set_selected(selected);
                        let record = &self.rows[data_idx];
                        for (field, _) in &visible_cols {{
                            row_ui.col(|ui| {{
                                let val = record.field_display(*field);
                                if *field == FieldId::ALL[0] {{
                                    ui.strong(val);
                                }} else {{
                                    ui.label(val);
                                }}
                            }});
                        }}
                        if row_ui.response().clicked() {{
                            clicked_row = Some(data_idx);
                        }}
                    }});
                }});

            if let Some(next_idx) = clicked_row {{
                self.select_row(Some(next_idx));
            }}
        }});

        // Live Columns Modal (Add / Remove / Reorder / Resize Widths)
        if self.show_columns_modal {{
            let mut open = true;
            let mut close_btn = false;
            let mut cols_changed = false;
            egui::Window::new("⚙ Columns — Add, Reorder & Resize")
                .open(&mut open)
                .resizable(true)
                .default_width(480.0)
                .show(ui.ctx(), |ui| {{
                    ui.label("Changes apply immediately to the live table and persist across restarts.");
                    ui.separator();
                    let total = self.layout.columns.len();
                    let mut swap_indices: Option<(usize, usize)> = None;
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {{
                        for i in 0..total {{
                            let field = self.layout.columns[i].field;
                            ui.horizontal(|ui| {{
                                if ui.checkbox(&mut self.layout.columns[i].visible, "").changed() {{
                                    cols_changed = true;
                                }}
                                ui.label(RichText::new(field.label()).strong());
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut self.layout.columns[i].width)
                                            .range(60.0..=480.0)
                                            .speed(2.0)
                                            .suffix(" px"),
                                    )
                                    .changed()
                                {{
                                    cols_changed = true;
                                }}
                                if i > 0 && ui.button("▲").clicked() {{
                                    swap_indices = Some((i, i - 1));
                                }}
                                if i + 1 < total && ui.button("▼").clicked() {{
                                    swap_indices = Some((i, i + 1));
                                }}
                            }});
                        }}
                    }});
                    if let Some((a, b)) = swap_indices {{
                        self.layout.columns.swap(a, b);
                        cols_changed = true;
                    }}
                    ui.separator();
                    ui.horizontal(|ui| {{
                        if ui.button("Show All").clicked() {{
                            for c in &mut self.layout.columns {{
                                c.visible = true;
                            }}
                            cols_changed = true;
                        }}
                        if ui.button("Done").clicked() {{
                            close_btn = true;
                        }}
                    }});
                }});
            if cols_changed {{
                self.table_epoch = self.table_epoch.wrapping_add(1);
            }}
            self.show_columns_modal = open && !close_btn;
        }}

        // Live Adapt Filters Modal
        if self.show_filters_modal {{
            let mut open = true;
            let mut close_btn = false;
            egui::Window::new("⚙ Adapt FilterBar Fields")
                .open(&mut open)
                .resizable(true)
                .default_width(360.0)
                .show(ui.ctx(), |ui| {{
                    ui.label("Select which strongly-typed fields appear in the FilterBar:");
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {{
                        for flt in &mut self.layout.filters {{
                            ui.checkbox(
                                &mut flt.enabled,
                                format!("{{}} ({{}})", flt.field.label(), flt.field.edm_name()),
                            );
                        }}
                    }});
                    ui.separator();
                    if ui.button("Done").clicked() {{
                        close_btn = true;
                    }}
                }});
            self.show_filters_modal = open && !close_btn;
        }}

        // Live Rules & Actions Modal (Hide Buttons + When -> Then Data Action Rules)
        if self.show_rules_modal {{
            let mut open = true;
            let mut close_btn = false;
            egui::Window::new("⚙ Dynamic Button & Data-Action Rules")
                .open(&mut open)
                .resizable(true)
                .default_width(640.0)
                .show(ui.ctx(), |ui| {{
                    egui::ScrollArea::vertical().max_height(480.0).show(ui, |ui| {{
                        ui.heading("1. Button Visibility & Enablement Rules");
                        for action in ActionId::ALL {{
                            let rule = self.layout.ensure_button_rule(*action);
                            ui.group(|ui| {{
                                ui.horizontal(|ui| {{
                                    ui.strong(action.label());
                                    ui.checkbox(&mut rule.always_hidden, "Always Hide");
                                }});

                                let mut has_hide_cond = rule.hide_when.is_some();
                                if ui.checkbox(&mut has_hide_cond, "Hide when condition matches:").changed() {{
                                    rule.hide_when = if has_hide_cond {{
                                        Some(FieldCondition {{
                                            field: FieldId::ALL[0],
                                            op: CompareOp::Eq,
                                            value: String::new(),
                                        }})
                                    }} else {{
                                        None
                                    }};
                                }}
                                if let Some(cond) = &mut rule.hide_when {{
                                    render_condition_editor(ui, format!("hide_{{action:?}}"), cond);
                                }}

                                let mut has_dis_cond = rule.disable_when.is_some();
                                if ui.checkbox(&mut has_dis_cond, "Disable when condition matches:").changed() {{
                                    rule.disable_when = if has_dis_cond {{
                                        Some(FieldCondition {{
                                            field: FieldId::ALL[0],
                                            op: CompareOp::Eq,
                                            value: String::new(),
                                        }})
                                    }} else {{
                                        None
                                    }};
                                }}
                                if let Some(cond) = &mut rule.disable_when {{
                                    render_condition_editor(ui, format!("dis_{{action:?}}"), cond);
                                }}
                            }});
                        }}

                        ui.add_space(8.0);
                        ui.heading("2. Data-Driven Action Rules (When -> Then)");
                        let mut remove_idx: Option<usize> = None;
                        for (idx, dr) in self.layout.data_rules.iter_mut().enumerate() {{
                            ui.group(|ui| {{
                                ui.horizontal(|ui| {{
                                    ui.checkbox(&mut dr.enabled, "");
                                    ui.strong(&dr.name);
                                    ui.checkbox(&mut dr.auto_apply, "Auto-apply on load");
                                    if ui.button("Delete").clicked() {{
                                        remove_idx = Some(idx);
                                    }}
                                }});
                                let eff_label = match &dr.effect {{
                                    ActionEffect::SetField {{ field, value }} => {{
                                        format!("Set {{}} = '{{}}'", field.label(), value)
                                    }}
                                    ActionEffect::RunODataAction {{ action }} => {{
                                        format!("Run Action '{{}}'", action.label())
                                    }}
                                    ActionEffect::FlagMessage {{ message }} => {{
                                        format!("Banner '{{}}'", message)
                                    }}
                                }};
                                ui.label(format!(
                                    "WHEN {{}} {{}} '{{}}'  -->  THEN {{}}",
                                    dr.condition.field.label(),
                                    dr.condition.op.label(),
                                    dr.condition.value,
                                    eff_label
                                ));
                            }});
                        }}
                        if let Some(i) = remove_idx {{
                            self.layout.data_rules.remove(i);
                        }}

                        ui.add_space(6.0);
                        ui.group(|ui| {{
                            ui.strong("+ Add New Data Rule");
                            ui.horizontal(|ui| {{
                                ui.label("Name:");
                                ui.text_edit_singleline(&mut self.rule_draft.name);
                            }});
                            let draft_cond_id = "draft_cond".to_owned();
                            ui.horizontal_wrapped(|ui| {{
                                ui.label("WHEN:");
                                egui::ComboBox::from_id_salt(&draft_cond_id)
                                    .selected_text(self.rule_draft.cond_field.label())
                                    .show_ui(ui, |ui| {{
                                        for f in FieldId::ALL {{
                                            ui.selectable_value(&mut self.rule_draft.cond_field, *f, f.label());
                                        }}
                                    }});
                                egui::ComboBox::from_id_salt("draft_op")
                                    .selected_text(self.rule_draft.cond_op.label())
                                    .show_ui(ui, |ui| {{
                                        for op in CompareOp::ALL {{
                                            ui.selectable_value(&mut self.rule_draft.cond_op, *op, op.label());
                                        }}
                                    }});
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.rule_draft.cond_value)
                                        .hint_text("Value")
                                        .desired_width(120.0),
                                );
                            }});
                            ui.horizontal_wrapped(|ui| {{
                                ui.label("THEN:");
                                ui.selectable_value(&mut self.rule_draft.effect_kind, 0, "Set Field");
                                ui.selectable_value(&mut self.rule_draft.effect_kind, 1, "Flag Message");
                                if self.rule_draft.effect_kind == 0 {{
                                    egui::ComboBox::from_id_salt("draft_target")
                                        .selected_text(self.rule_draft.target_field.label())
                                        .show_ui(ui, |ui| {{
                                            for f in FieldId::ALL {{
                                                ui.selectable_value(&mut self.rule_draft.target_field, *f, f.label());
                                            }}
                                        }});
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.rule_draft.target_value)
                                            .hint_text("New value")
                                            .desired_width(120.0),
                                    );
                                }} else {{
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.rule_draft.flag_message)
                                            .hint_text("Banner message")
                                            .desired_width(220.0),
                                    );
                                }}
                                ui.checkbox(&mut self.rule_draft.auto_apply, "Auto-apply");
                            }});
                            if ui.button("Add Rule").clicked() {{
                                let effect = if self.rule_draft.effect_kind == 0 {{
                                    ActionEffect::SetField {{
                                        field: self.rule_draft.target_field,
                                        value: self.rule_draft.target_value.clone(),
                                    }}
                                }} else {{
                                    ActionEffect::FlagMessage {{
                                        message: self.rule_draft.flag_message.clone(),
                                    }}
                                }};
                                self.layout.data_rules.push(DataActionRule {{
                                    name: self.rule_draft.name.clone(),
                                    enabled: true,
                                    condition: FieldCondition {{
                                        field: self.rule_draft.cond_field,
                                        op: self.rule_draft.cond_op,
                                        value: self.rule_draft.cond_value.clone(),
                                    }},
                                    effect,
                                    auto_apply: self.rule_draft.auto_apply,
                                }});
                                self.status_banner = format!("Added rule '{{}}'", self.rule_draft.name);
                            }}
                        }});
                    }});

                    ui.separator();
                    ui.horizontal(|ui| {{
                        if ui.button("▶ Run Enabled Rules Now").clicked() {{
                            self.execute_all_data_rules();
                        }}
                        if ui.button("Done").clicked() {{
                            close_btn = true;
                        }}
                    }});
                }});
            self.show_rules_modal = open && !close_btn;
        }}

        // Variant JSON Export / Hot-Import Modal
        if self.show_json_modal {{
            let mut open = true;
            let mut close_btn = false;
            egui::Window::new("💾 Variant JSON (Export / Hot-Import)")
                .open(&mut open)
                .resizable(true)
                .default_width(560.0)
                .show(ui.ctx(), |ui| {{
                    ui.label("Share, edit, or hot-swap columns, filters, and data-action rules as JSON:");
                    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {{
                        ui.add(
                            egui::TextEdit::multiline(&mut self.json_editor)
                                .code_editor()
                                .desired_width(f32::INFINITY)
                                .desired_rows(16),
                        );
                    }});
                    ui.separator();
                    ui.horizontal(|ui| {{
                        if ui.button("Apply JSON to Running App").clicked() {{
                            match RuntimeLayoutConfig::from_json(&self.json_editor) {{
                                Ok(next) => {{
                                    self.layout = next;
                                    self.table_epoch = self.table_epoch.wrapping_add(1);
                                    self.status_banner = "Applied imported JSON variant config cleanly!".to_owned();
                                }}
                                Err(err) => {{
                                    self.status_banner = format!("Invalid JSON config: {{err}}");
                                }}
                            }}
                        }}
                        if ui.button("Close").clicked() {{
                            close_btn = true;
                        }}
                    }});
                }});
            self.show_json_modal = open && !close_btn;
        }}
    }}
}}

fn render_condition_editor(ui: &mut egui::Ui, id_prefix: String, cond: &mut FieldCondition) {{
    ui.horizontal_wrapped(|ui| {{
        egui::ComboBox::from_id_salt(format!("{{id_prefix}}_f"))
            .selected_text(cond.field.label())
            .show_ui(ui, |ui| {{
                for f in FieldId::ALL {{
                    ui.selectable_value(&mut cond.field, *f, f.label());
                }}
            }});
        egui::ComboBox::from_id_salt(format!("{{id_prefix}}_op"))
            .selected_text(cond.op.label())
            .show_ui(ui, |ui| {{
                for op in CompareOp::ALL {{
                    ui.selectable_value(&mut cond.op, *op, op.label());
                }}
            }});
        ui.add(egui::TextEdit::singleline(&mut cond.value).desired_width(120.0));
    }});
}}

fn install_horizon_themes(ctx: &egui::Context) {{
    let mut light = egui::Visuals::light();
    light.panel_fill = Color32::from_rgb(245, 246, 247);
    light.window_fill = Color32::WHITE;
    light.hyperlink_color = Color32::from_rgb(0, 112, 242);
    light.selection.bg_fill = Color32::from_rgb(209, 232, 255);
    light.selection.stroke = Stroke::new(1.0, Color32::from_rgb(0, 112, 242));
    light.widgets.inactive.corner_radius = CornerRadius::same(6);
    light.widgets.hovered.corner_radius = CornerRadius::same(6);
    light.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals_of(egui::Theme::Light, light);

    let mut dark = egui::Visuals::dark();
    dark.panel_fill = Color32::from_rgb(18, 23, 28);
    dark.window_fill = Color32::from_rgb(28, 34, 41);
    dark.hyperlink_color = Color32::from_rgb(77, 177, 255);
    dark.selection.bg_fill = Color32::from_rgb(18, 59, 98);
    dark.selection.stroke = Stroke::new(1.0, Color32::from_rgb(77, 177, 255));
    dark.widgets.inactive.corner_radius = CornerRadius::same(6);
    dark.widgets.hovered.corner_radius = CornerRadius::same(6);
    dark.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals_of(egui::Theme::Dark, dark);
}}
"##,
        app_title = report.app_title,
        entity_set = entity.entity_set,
    )
}

fn normalize_fields(
    entity: &EntityAppSpec,
    width_hints: &BTreeMap<String, f32>,
) -> Vec<NormalizedField> {
    let mut used_variants = BTreeSet::new();
    let mut used_snakes = BTreeSet::new();
    let mut out = Vec::with_capacity(entity.all_fields.len());

    for f in &entity.all_fields {
        let base_variant = to_pascal_case(&f.property);
        let variant_name = make_unique(&base_variant, &mut used_variants);

        let mut base_snake = to_snake_case(&f.property);
        if is_rust_keyword(&base_snake) {
            base_snake.push_str("_field");
        }
        let snake_name = make_unique(&base_snake, &mut used_snakes);

        let width = width_hints
            .get(&f.property)
            .copied()
            .unwrap_or_else(|| infer_default_width(f));

        out.push(NormalizedField {
            raw_name: f.property.clone(),
            label: f.label.clone(),
            variant_name,
            snake_name,
            edm_type: f.edm_type.clone(),
            is_key: f.is_key,
            width,
        });
    }
    out
}

fn normalize_actions(entity: &EntityAppSpec, report: &InspectionReport) -> Vec<NormalizedAction> {
    let mut used_variants = BTreeSet::new();
    let mut out = Vec::new();
    let mut seen_ops = BTreeSet::new();

    for act in entity
        .list
        .actions
        .iter()
        .chain(entity.object.actions.iter())
    {
        if seen_ops.insert(act.short_name.clone()) {
            push_action(&mut out, &mut used_variants, act);
        }
    }

    // Include meaningful XML `<Button>` actions if CSDL had none or additional custom actions exist.
    if let Some(summary) = &report.ui5_summary {
        for view in &summary.views {
            for btn in &view.buttons {
                let handler = btn.press_handler.as_deref().unwrap_or(&btn.text);
                let lower = handler.to_ascii_lowercase();
                if lower.contains("search")
                    || lower.contains("filter")
                    || lower.contains("column")
                    || lower.contains("close")
                    || lower.contains("nav")
                {
                    continue;
                }
                let clean_op = handler.trim_start_matches("on").to_owned();
                let op_name = if clean_op.is_empty() {
                    handler.to_owned()
                } else {
                    clean_op
                };
                if seen_ops.insert(op_name.clone()) {
                    let variant_name = make_unique(&to_pascal_case(&op_name), &mut used_variants);
                    out.push(NormalizedAction {
                        variant_name,
                        label: btn.text.clone(),
                        operation_name: op_name,
                        is_bound: true,
                    });
                }
            }
        }
    }

    if out.is_empty() {
        out.push(NormalizedAction {
            variant_name: "MarkReviewed".to_owned(),
            label: "Mark Reviewed".to_owned(),
            operation_name: "MarkReviewed".to_owned(),
            is_bound: true,
        });
    }

    out
}

fn push_action(out: &mut Vec<NormalizedAction>, used: &mut BTreeSet<String>, act: &ActionSpec) {
    let variant_name = make_unique(&to_pascal_case(&act.short_name), used);
    out.push(NormalizedAction {
        variant_name,
        label: act.label.clone(),
        operation_name: act.short_name.clone(),
        is_bound: act.is_bound,
    });
}

fn match_action_for_name<'a>(
    name: &str,
    actions: &'a [NormalizedAction],
) -> Option<&'a NormalizedAction> {
    let clean = name.trim().trim_start_matches('.').to_ascii_lowercase();
    actions.iter().find(|a| {
        a.operation_name.to_ascii_lowercase() == clean
            || a.label.to_ascii_lowercase() == clean
            || format!("on{}", a.operation_name.to_ascii_lowercase()) == clean
    })
}

fn render_condition_literal(
    cond: &GeneratedCondition,
    fields: &[NormalizedField],
) -> Option<String> {
    let nf = fields
        .iter()
        .find(|f| f.raw_name.eq_ignore_ascii_case(&cond.field))?;
    let op = match cond.op.trim() {
        "==" | "===" => "CompareOp::Eq",
        "!=" | "!==" => "CompareOp::NotEq",
        "contains" => "CompareOp::Contains",
        ">" => "CompareOp::Gt",
        ">=" => "CompareOp::Gte",
        "<" => "CompareOp::Lt",
        "<=" => "CompareOp::Lte",
        "empty" => "CompareOp::IsEmpty",
        "!empty" => "CompareOp::IsNotEmpty",
        _ => "CompareOp::Eq",
    };
    Some(format!(
        "FieldCondition {{ field: FieldId::{}, op: {}, value: {:?}.to_owned() }}",
        nf.variant_name, op, cond.value
    ))
}

fn render_field_literal(field: &NormalizedField, val: Option<&serde_json::Value>) -> String {
    match field.edm_type {
        EdmType::Boolean => {
            let b = val.and_then(|v| v.as_bool()).unwrap_or(false);
            b.to_string()
        }
        EdmType::Int32 => {
            let n = val.and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            format!("{n}_i32")
        }
        EdmType::Int64 => {
            let n = val.and_then(|v| v.as_i64()).unwrap_or(0);
            format!("{n}_i64")
        }
        EdmType::Decimal | EdmType::Double => {
            let f = val
                .and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                })
                .unwrap_or(0.0);
            format!("{f:?}_f64")
        }
        _ => {
            let text = val
                .and_then(|v| {
                    v.as_str().map(ToOwned::to_owned).or_else(|| {
                        if v.is_null() {
                            None
                        } else {
                            Some(v.to_string())
                        }
                    })
                })
                .unwrap_or_default();
            format!("{text:?}.to_owned()")
        }
    }
}

fn rust_type_for(edm_type: &EdmType) -> &'static str {
    match edm_type {
        EdmType::Boolean => "bool",
        EdmType::Int32 => "i32",
        EdmType::Int64 => "i64",
        EdmType::Decimal | EdmType::Double => "f64",
        _ => "String",
    }
}

fn infer_default_width(f: &FieldSpec) -> f32 {
    if f.is_key {
        return 130.0;
    }
    match f.edm_type {
        EdmType::Boolean => 90.0,
        EdmType::Int32 | EdmType::Int64 | EdmType::Decimal | EdmType::Double => 110.0,
        _ => match f.max_length {
            Some(l) if l <= 8 => 95.0,
            Some(l) if l <= 24 => 145.0,
            _ => 190.0,
        },
    }
}

fn sanitize_package_name(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "fiori-generated-app".to_owned()
    } else if trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        format!("app-{trimmed}")
    } else {
        trimmed
    }
}

fn to_pascal_case(raw: &str) -> String {
    let mut out = String::new();
    let mut upper_next = true;
    for ch in raw.chars() {
        if !ch.is_ascii_alphanumeric() {
            upper_next = true;
            continue;
        }
        if upper_next {
            out.push(ch.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "Field".to_owned()
    } else if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("F{out}")
    } else {
        out
    }
}

fn to_snake_case(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for (idx, ch) in raw.chars().enumerate() {
        if !ch.is_ascii_alphanumeric() {
            if !prev_underscore && !out.is_empty() {
                out.push('_');
                prev_underscore = true;
            }
            continue;
        }
        if ch.is_ascii_uppercase() && idx > 0 && !prev_underscore {
            out.push('_');
        }
        out.push(ch.to_ascii_lowercase());
        prev_underscore = false;
    }
    let clean = out.trim_matches('_').to_owned();
    if clean.is_empty() {
        "field".to_owned()
    } else if clean.starts_with(|c: char| c.is_ascii_digit()) {
        format!("f_{clean}")
    } else {
        clean
    }
}

fn make_unique(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn is_rust_keyword(s: &str) -> bool {
    matches!(
        s,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "gen"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}

pub fn generated_project_readme(proj: &GeneratedProject, target_dir: &Path) -> String {
    format!(
        "# {} ({})\n\nGenerated in `{}` for entity set `{}` ({} typed fields, {} actions).\n",
        proj.package_name,
        proj.lib_name,
        target_dir.display(),
        proj.entity_set,
        proj.field_count,
        proj.action_count
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gemini::deterministic_defaults;
    use crate::inspector::{ArtifactOverrides, SourceKind, inspect_source};

    #[test]
    fn generates_project_from_f2358_and_custom_qm_worklist() {
        let report_f2358 = inspect_source(
            &SourceKind::FioriLibrary {
                reference: "https://fioriappslibrary.hana.ondemand.com/sap/fix/externalViewer/#/detail/Apps('F2358')".to_owned(),
            },
            &ArtifactOverrides::default(),
        )
        .expect("inspect F2358");
        assert!(report_f2358.has_all_required());
        let enh_f2358 = deterministic_defaults(&report_f2358, None);

        let tmp1 = std::env::temp_dir().join("test_gen_f2358");
        let _ = fs::remove_dir_all(&tmp1);
        let proj1 = generate_rust_project(
            &report_f2358,
            &enh_f2358,
            &GenerateOptions {
                output_dir: tmp1.clone(),
                ..Default::default()
            },
        )
        .expect("generate F2358");
        assert!(tmp1.join("Cargo.toml").exists());
        assert!(tmp1.join("src/domain.rs").exists());
        assert!(tmp1.join("src/rules.rs").exists());
        assert!(tmp1.join("src/app.rs").exists());
        assert!(proj1.field_count >= 10);
        let _ = fs::remove_dir_all(&tmp1);

        let sample_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/samples/custom_qm_worklist");
        let report_qm = inspect_source(
            &SourceKind::CustomDir { path: sample_dir },
            &ArtifactOverrides::default(),
        )
        .expect("inspect custom_qm_worklist");
        assert!(report_qm.has_all_required());
        let enh_qm = deterministic_defaults(&report_qm, None);

        let tmp2 = std::env::temp_dir().join("test_gen_qm");
        let _ = fs::remove_dir_all(&tmp2);
        let proj2 = generate_rust_project(
            &report_qm,
            &enh_qm,
            &GenerateOptions {
                output_dir: tmp2.clone(),
                ..Default::default()
            },
        )
        .expect("generate custom_qm_worklist");
        assert!(proj2.field_count >= 5);
        assert!(proj2.action_count >= 1);
        let rules_src = fs::read_to_string(tmp2.join("src/rules.rs")).expect("rules.rs");
        assert!(rules_src.contains("button_rules"));
        let _ = fs::remove_dir_all(&tmp2);
    }
}
