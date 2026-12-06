#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::{Path, PathBuf};

use fiori_generator_core::builder::{
    BuildBackend, BuildOptions, BuildOutcome, ToolchainStatus, build_generated_project,
    install_rustup_windows, run_generated_tests,
};
use fiori_generator_core::catalog::{FioriTemplate, builtin_templates, export_sample_custom_zip};
use fiori_generator_core::codegen::{
    GenerateOptions, generate_rust_project, generated_project_readme,
};
use fiori_generator_core::gemini::{
    GeminiConfig, RuleEnhancementSpec, deterministic_defaults, enhance_app_with_gemini,
    synthesize_fiori_metadata_xml,
};
use fiori_generator_core::inspector::{
    ArtifactOverrides, ArtifactSlot, SourceKind, inspect_source,
};
use fiori_generator_core::packer::{build_packed_app_spec, has_runtime_stubs};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Serialize)]
struct BootstrapInfo {
    templates: Vec<FioriTemplate>,
    toolchain: ToolchainStatus,
    has_runtime_stubs: bool,
    default_output_dir: String,
    has_env_gemini_key: bool,
    is_windows: bool,
}

#[derive(Debug, Deserialize)]
struct InspectReq {
    source_mode: String,
    source_value: String,
    metadata_path: Option<String>,
    metadata_xml: Option<String>,
    metadata_synthesized_by_llm: bool,
    annotations_path: Option<String>,
    seed_path: Option<String>,
    app_title: Option<String>,
    service_url: Option<String>,
    entity_set: Option<String>,
    gemini_api_key_supplied: bool,
}

#[derive(Debug, Serialize)]
struct InspectionView {
    app_id: String,
    app_title: String,
    odata_version: String,
    service_url: String,
    primary_entity_set: Option<String>,
    field_count: usize,
    column_count: usize,
    filter_count: usize,
    action_count: usize,
    has_all_required: bool,
    slots: Vec<ArtifactSlot>,
    enhancement: RuleEnhancementSpec,
}

#[derive(Debug, Deserialize)]
struct SynthMetadataReq {
    api_key: String,
    model: String,
    app_ref: String,
    notes: String,
}

#[derive(Debug, Deserialize)]
struct EnhanceRulesReq {
    source_mode: String,
    source_value: String,
    metadata_path: Option<String>,
    metadata_xml: Option<String>,
    metadata_synthesized_by_llm: bool,
    annotations_path: Option<String>,
    seed_path: Option<String>,
    app_title: Option<String>,
    service_url: Option<String>,
    entity_set: Option<String>,
    api_key: String,
    model: String,
    instructions: String,
    base_enhancement: RuleEnhancementSpec,
}

#[derive(Debug, Deserialize)]
struct GenerateAndBuildReq {
    source_mode: String,
    source_value: String,
    metadata_path: Option<String>,
    metadata_xml: Option<String>,
    metadata_synthesized_by_llm: bool,
    annotations_path: Option<String>,
    seed_path: Option<String>,
    app_title: Option<String>,
    service_url: Option<String>,
    entity_set: Option<String>,
    enhancement: RuleEnhancementSpec,
    output_dir: String,
    package_name: Option<String>,
    target_cache_dir: Option<String>,
    backend: BuildBackend,
    build_windows_exe: bool,
    build_web: bool,
    release_mode: bool,
    run_tests: bool,
}

#[derive(Debug, Serialize)]
struct GenerateResult {
    output_dir: String,
    package_name: String,
    entity_set: String,
    field_count: usize,
    action_count: usize,
    files_count: usize,
    outcome: Option<BuildOutcome>,
}

fn parse_source(mode: &str, value: &str) -> Result<SourceKind, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("source path or Fiori reference is empty".to_owned());
    }
    match mode {
        "fiori" => Ok(SourceKind::FioriLibrary {
            reference: trimmed.to_owned(),
        }),
        "zip" => Ok(SourceKind::CustomZip {
            path: PathBuf::from(trimmed),
        }),
        "dir" => Ok(SourceKind::CustomDir {
            path: PathBuf::from(trimmed),
        }),
        other => Err(format!("unknown source_mode '{other}'")),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_overrides(
    metadata_path: Option<&str>,
    metadata_xml: Option<&str>,
    metadata_synthesized_by_llm: bool,
    annotations_path: Option<&str>,
    seed_path: Option<&str>,
    app_title: Option<&str>,
    service_url: Option<&str>,
    entity_set: Option<&str>,
    gemini_api_key_supplied: bool,
) -> Result<ArtifactOverrides, String> {
    let resolved_meta = if let Some(xml) = metadata_xml.filter(|s| !s.trim().is_empty()) {
        Some(xml.to_owned())
    } else if let Some(p) = metadata_path.filter(|s| !s.trim().is_empty()) {
        Some(fs::read_to_string(p).map_err(|e| format!("failed to read $metadata: {e}"))?)
    } else {
        None
    };

    let annotation_xml = annotations_path
        .filter(|s| !s.trim().is_empty())
        .map(|p| fs::read_to_string(p).map_err(|e| format!("failed to read annotations: {e}")))
        .transpose()?;

    let seed_json = seed_path
        .filter(|s| !s.trim().is_empty())
        .map(|p| fs::read_to_string(p).map_err(|e| format!("failed to read seed JSON: {e}")))
        .transpose()?;

    Ok(ArtifactOverrides {
        metadata_xml: resolved_meta,
        metadata_synthesized_by_llm,
        annotation_xml,
        odata_service_url: service_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        seed_json,
        app_title: app_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        primary_entity_set: entity_set
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        gemini_api_key_supplied,
        custom_rules_prompt: None,
    })
}

fn resolve_gemini_key(provided: &str) -> String {
    let t = provided.trim();
    if !t.is_empty() {
        return t.to_owned();
    }
    std::env::var("GEMINI_API_KEY")
        .unwrap_or_default()
        .trim()
        .to_owned()
}

#[tauri::command]
fn get_bootstrap_info() -> BootstrapInfo {
    let default_output_dir = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("generated-fiori-app")
        .display()
        .to_string();
    let has_env_gemini_key = std::env::var("GEMINI_API_KEY")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);

    BootstrapInfo {
        templates: builtin_templates(),
        toolchain: ToolchainStatus::detect(),
        has_runtime_stubs: has_runtime_stubs(),
        default_output_dir,
        has_env_gemini_key,
        is_windows: cfg!(windows),
    }
}

#[tauri::command]
fn inspect_source_cmd(req: InspectReq) -> Result<InspectionView, String> {
    let source = parse_source(&req.source_mode, &req.source_value)?;
    let overrides = build_overrides(
        req.metadata_path.as_deref(),
        req.metadata_xml.as_deref(),
        req.metadata_synthesized_by_llm,
        req.annotations_path.as_deref(),
        req.seed_path.as_deref(),
        req.app_title.as_deref(),
        req.service_url.as_deref(),
        req.entity_set.as_deref(),
        req.gemini_api_key_supplied,
    )?;
    let report = inspect_source(&source, &overrides).map_err(|e| e.to_string())?;
    let enhancement = deterministic_defaults(&report, overrides.seed_json.as_deref());

    let (field_count, column_count, filter_count, action_count) =
        if let Some(ent) = report.primary_entity() {
            (
                ent.all_fields.len(),
                ent.list.columns.len(),
                ent.list.selection_fields.len(),
                ent.list.actions.len() + ent.object.actions.len(),
            )
        } else {
            (0, 0, 0, 0)
        };

    Ok(InspectionView {
        app_id: report.app_id.clone(),
        app_title: report.app_title.clone(),
        odata_version: report.odata_version.clone(),
        service_url: report.service_url.clone(),
        primary_entity_set: report.primary_entity_set.clone(),
        field_count,
        column_count,
        filter_count,
        action_count,
        has_all_required: report.has_all_required(),
        slots: report.slots,
        enhancement,
    })
}

#[tauri::command]
fn export_sample_zip_cmd(out_zip: String) -> Result<String, String> {
    let path = export_sample_custom_zip(Path::new(out_zip.trim())).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

#[tauri::command]
async fn synthesize_metadata_cmd(req: SynthMetadataReq) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let cfg = GeminiConfig {
            api_key: resolve_gemini_key(&req.api_key),
            model: req.model,
        };
        synthesize_fiori_metadata_xml(&cfg, &req.app_ref, &req.notes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn enhance_rules_cmd(req: EnhanceRulesReq) -> Result<RuleEnhancementSpec, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source = parse_source(&req.source_mode, &req.source_value)?;
        let api_key = resolve_gemini_key(&req.api_key);
        let overrides = build_overrides(
            req.metadata_path.as_deref(),
            req.metadata_xml.as_deref(),
            req.metadata_synthesized_by_llm,
            req.annotations_path.as_deref(),
            req.seed_path.as_deref(),
            req.app_title.as_deref(),
            req.service_url.as_deref(),
            req.entity_set.as_deref(),
            !api_key.is_empty(),
        )?;
        let report = inspect_source(&source, &overrides).map_err(|e| e.to_string())?;
        let cfg = GeminiConfig {
            api_key,
            model: req.model,
        };
        enhance_app_with_gemini(&cfg, &report, &req.instructions, req.base_enhancement)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn generate_and_build_cmd(
    app: AppHandle,
    req: GenerateAndBuildReq,
) -> Result<GenerateResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let source = parse_source(&req.source_mode, &req.source_value)?;
        let overrides = build_overrides(
            req.metadata_path.as_deref(),
            req.metadata_xml.as_deref(),
            req.metadata_synthesized_by_llm,
            req.annotations_path.as_deref(),
            req.seed_path.as_deref(),
            req.app_title.as_deref(),
            req.service_url.as_deref(),
            req.entity_set.as_deref(),
            false,
        )?;
        let report = inspect_source(&source, &overrides).map_err(|e| e.to_string())?;

        let out_dir = PathBuf::from(req.output_dir.trim());
        let proj = generate_rust_project(
            &report,
            &req.enhancement,
            &GenerateOptions {
                output_dir: out_dir,
                package_name: req.package_name.clone(),
                service_url_override: overrides.odata_service_url.clone(),
            },
        )
        .map_err(|e| e.to_string())?;

        let readme = generated_project_readme(&proj, &proj.output_dir);
        let _ = fs::write(proj.output_dir.join("README.md"), readme);
        let _ = app.emit(
            "build-log",
            format!(
                "Generated typed Rust source crate '{}' at {} ({} files)",
                proj.package_name,
                proj.output_dir.display(),
                proj.files_written.len()
            ),
        );

        let target_cache = req
            .target_cache_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);

        let tc = ToolchainStatus::detect();
        if req.backend == BuildBackend::CargoCompile && req.run_tests && tc.cargo_version.is_some()
        {
            run_generated_tests(&proj.output_dir, target_cache.as_deref(), |line| {
                let _ = app.emit("build-log", line.to_owned());
            })
            .map_err(|e| e.to_string())?;
        }

        let outcome = if req.build_windows_exe || req.build_web {
            let packed_spec = build_packed_app_spec(
                &report,
                &req.enhancement,
                overrides.odata_service_url.as_deref(),
            )
            .map_err(|e| e.to_string())?;

            let res = build_generated_project(
                &BuildOptions {
                    project_dir: proj.output_dir.clone(),
                    package_name: proj.package_name.clone(),
                    target_cache_dir: target_cache,
                    build_native: false,
                    build_windows_exe: req.build_windows_exe,
                    build_wasm: req.build_web,
                    release_mode: req.release_mode,
                    backend: req.backend,
                    packed_spec: Some(packed_spec),
                },
                |line| {
                    let _ = app.emit("build-log", line.to_owned());
                },
            )
            .map_err(|e| e.to_string())?;
            Some(res)
        } else {
            None
        };

        Ok(GenerateResult {
            output_dir: proj.output_dir.display().to_string(),
            package_name: proj.package_name,
            entity_set: proj.entity_set,
            field_count: proj.field_count,
            action_count: proj.action_count,
            files_count: proj.files_written.len(),
            outcome,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn install_rustup_cmd(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        install_rustup_windows(|line| {
            let _ = app.emit("build-log", line.to_owned());
        })
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn launch_exe_cmd(path: String) -> Result<(), String> {
    std::process::Command::new(path.trim())
        .spawn()
        .map_err(|e| format!("failed to launch executable: {e}"))?;
    Ok(())
}

#[tauri::command]
fn open_folder_cmd(path: String) -> Result<(), String> {
    let p = Path::new(path.trim());
    let folder = if p.is_file() {
        p.parent().unwrap_or(p)
    } else {
        p
    };
    let opener = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(folder)
        .spawn()
        .map_err(|e| format!("failed to open folder: {e}"))?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_info,
            inspect_source_cmd,
            export_sample_zip_cmd,
            synthesize_metadata_cmd,
            enhance_rules_cmd,
            generate_and_build_cmd,
            install_rustup_cmd,
            launch_exe_cmd,
            open_folder_cmd
        ])
        .run(tauri::generate_context!())
        .expect("error while running Rust Fiori Generator");
}
