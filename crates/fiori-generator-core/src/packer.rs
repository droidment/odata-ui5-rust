use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use fiori_pack::{
    FieldKind, PackedActionSpec, PackedAppSpec, PackedButtonRule, PackedCondition, PackedDataRule,
    PackedFieldSpec, inject_wasm_index_html, pack_pe_overlay,
};
use odata_csdl::EdmType;
use ui5_ingest::Ui5Bundle;

use crate::GeneratorError;
use crate::builder::BuildOutcome;
use crate::gemini::RuleEnhancementSpec;
use crate::inspector::InspectionReport;

#[cfg(has_embedded_runtime_stubs)]
const EMBEDDED_STUBS_ZIP: Option<&[u8]> = Some(include_bytes!(env!("FIORI_RUNTIME_STUBS_ZIP")));

#[cfg(not(has_embedded_runtime_stubs))]
const EMBEDDED_STUBS_ZIP: Option<&[u8]> = None;

pub fn has_runtime_stubs() -> bool {
    if EMBEDDED_STUBS_ZIP.is_some() {
        return true;
    }
    std::env::var("FIORI_RUNTIME_STUBS_ZIP")
        .ok()
        .is_some_and(|p| Path::new(p.trim()).is_file())
}

fn load_stubs_zip_bytes() -> Result<Cow<'static, [u8]>, GeneratorError> {
    if let Some(embedded) = EMBEDDED_STUBS_ZIP {
        return Ok(Cow::Borrowed(embedded));
    }
    if let Ok(path) = std::env::var("FIORI_RUNTIME_STUBS_ZIP") {
        let trimmed = path.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return Ok(Cow::Owned(fs::read(trimmed)?));
        }
    }
    Err(GeneratorError::MissingArtifact(
        "embedded runtime stubs not present (and FIORI_RUNTIME_STUBS_ZIP env var not set)"
            .to_owned(),
    ))
}

pub fn build_packed_app_spec(
    report: &InspectionReport,
    enhancement: &RuleEnhancementSpec,
    service_url_override: Option<&str>,
) -> Result<PackedAppSpec, GeneratorError> {
    let entity = report.primary_entity().ok_or_else(|| {
        GeneratorError::MissingArtifact(
            "cannot pack app: no entity set found in $metadata".to_owned(),
        )
    })?;

    let service_url = service_url_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&report.service_url)
        .to_owned();

    let mut fields = Vec::with_capacity(entity.all_fields.len());
    for f in &entity.all_fields {
        let width = report
            .column_width_hints
            .get(&f.property)
            .copied()
            .unwrap_or(if f.is_key {
                130.0
            } else {
                match f.edm_type {
                    EdmType::Boolean => 90.0,
                    EdmType::Int32 | EdmType::Int64 | EdmType::Decimal | EdmType::Double => 110.0,
                    _ => match f.max_length {
                        Some(l) if l <= 8 => 95.0,
                        Some(l) if l <= 24 => 145.0,
                        _ => 190.0,
                    },
                }
            });
        let kind = match f.edm_type {
            EdmType::Boolean => FieldKind::Bool,
            EdmType::Int32 => FieldKind::Int32,
            EdmType::Int64 => FieldKind::Int64,
            EdmType::Decimal | EdmType::Double => FieldKind::Float64,
            _ => FieldKind::String,
        };
        fields.push(PackedFieldSpec {
            edm_name: f.property.clone(),
            label: f.label.clone(),
            kind,
            is_key: f.is_key,
            max_length: f.max_length,
            default_width: width,
        });
    }

    let mut seen_ops = BTreeSet::new();
    let mut actions = Vec::new();
    for act in entity
        .list
        .actions
        .iter()
        .chain(entity.object.actions.iter())
    {
        if seen_ops.insert(act.short_name.clone()) {
            actions.push(PackedActionSpec {
                operation_name: act.short_name.clone(),
                label: act.label.clone(),
                is_bound: act.is_bound,
            });
        }
    }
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
                let clean_op = handler.trim_start_matches("on");
                let op_name = if clean_op.is_empty() {
                    handler.to_owned()
                } else {
                    clean_op.to_owned()
                };
                if seen_ops.insert(op_name.clone()) {
                    actions.push(PackedActionSpec {
                        operation_name: op_name,
                        label: btn.text.clone(),
                        is_bound: true,
                    });
                }
            }
        }
    }
    if actions.is_empty() {
        actions.push(PackedActionSpec {
            operation_name: "MarkReviewed".to_owned(),
            label: "Mark Reviewed".to_owned(),
            is_bound: true,
        });
    }

    let initial_col_names: BTreeSet<&str> = entity
        .list
        .columns
        .iter()
        .map(|c| c.property.as_str())
        .collect();
    let mut initial_columns: Vec<(String, bool, f32)> = Vec::new();
    for col in &entity.list.columns {
        if let Some(pf) = fields.iter().find(|f| f.edm_name == col.property)
            && !initial_columns.iter().any(|(n, _, _)| n == &pf.edm_name)
        {
            initial_columns.push((pf.edm_name.clone(), true, pf.default_width));
        }
    }
    for pf in &fields {
        if !initial_columns.iter().any(|(n, _, _)| n == &pf.edm_name) {
            let vis = initial_col_names.is_empty() && initial_columns.len() < 7;
            initial_columns.push((pf.edm_name.clone(), vis, pf.default_width));
        }
    }

    let initial_filter_names: BTreeSet<&str> = entity
        .list
        .selection_fields
        .iter()
        .map(|f| f.property.as_str())
        .collect();
    let initial_filters = fields
        .iter()
        .map(|pf| {
            (
                pf.edm_name.clone(),
                initial_filter_names.contains(pf.edm_name.as_str()),
            )
        })
        .collect();

    let button_rules = enhancement
        .button_rules
        .iter()
        .filter_map(|br| {
            let needle = br
                .action_name
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase();
            let act = actions.iter().find(|a| {
                a.operation_name.to_ascii_lowercase() == needle
                    || a.label.to_ascii_lowercase() == needle
                    || format!("on{}", a.operation_name.to_ascii_lowercase()) == needle
            })?;
            Some(PackedButtonRule {
                action_name: act.operation_name.clone(),
                always_hidden: false,
                hide_when: br.hide_when.as_ref().map(|c| PackedCondition {
                    field: c.field.clone(),
                    op: c.op.clone(),
                    value: c.value.clone(),
                }),
                disable_when: br.disable_when.as_ref().map(|c| PackedCondition {
                    field: c.field.clone(),
                    op: c.op.clone(),
                    value: c.value.clone(),
                }),
            })
        })
        .collect();

    let data_rules = enhancement
        .data_action_rules
        .iter()
        .map(|dr| PackedDataRule {
            name: dr.name.clone(),
            enabled: true,
            condition: PackedCondition {
                field: dr.condition.field.clone(),
                op: dr.condition.op.clone(),
                value: dr.condition.value.clone(),
            },
            target_field: dr.target_field.clone(),
            set_value: dr.set_value.clone(),
            auto_apply: dr.auto_apply,
        })
        .collect();

    Ok(PackedAppSpec {
        app_id: report.app_id.clone(),
        app_title: report.app_title.clone(),
        odata_version: report.odata_version.clone(),
        service_url,
        entity_set: entity.entity_set.clone(),
        fields,
        actions,
        initial_columns,
        initial_filters,
        button_rules,
        data_rules,
        seed_rows: enhancement.seed_rows.clone(),
    })
}

pub fn pack_generated_project<F: FnMut(&str)>(
    spec: &PackedAppSpec,
    project_dir: &Path,
    package_name: &str,
    build_windows_exe: bool,
    build_web: bool,
    mut on_log: F,
) -> Result<BuildOutcome, GeneratorError> {
    let stub_zip = load_stubs_zip_bytes()?;
    let bundle = Ui5Bundle::from_zip_bytes("runtime-stubs.zip", stub_zip.as_ref())?;
    let dist_dir = project_dir.join("dist");
    fs::create_dir_all(&dist_dir)?;

    let mut outcome = BuildOutcome::default();

    if build_windows_exe {
        let (_, runner_bytes) = bundle
            .find_file_ending_with("fiori-tauri-runtime.exe")
            .or_else(|| bundle.find_file_ending_with("fiori-runtime-runner.exe"))
            .ok_or_else(|| {
                GeneratorError::MissingArtifact(
                    "runtime stubs zip missing 'fiori-tauri-runtime.exe'".to_owned(),
                )
            })?;
        let packed = pack_pe_overlay(runner_bytes, spec)
            .map_err(|e| GeneratorError::BuildFailed(format!("PE pack error: {e}")))?;
        let out_exe = dist_dir.join(format!("{package_name}.exe"));
        fs::write(&out_exe, &packed)?;
        on_log(&format!(
            "⚡ Instant-packed standalone Tauri + shadcn/ui Windows .exe ({:.1} MiB, zero-toolchain FIORIPAK) -> {}",
            (packed.len() as f64) / (1024.0 * 1024.0),
            out_exe.display()
        ));
        outcome.windows_exe_path = Some(out_exe);
    }

    if build_web {
        let web_dir = dist_dir.join("web");
        fs::create_dir_all(&web_dir)?;
        let mut template_html: Option<String> = None;
        for (rel_path, bytes) in &bundle.files {
            let sub_opt = rel_path
                .strip_prefix("web/")
                .or_else(|| rel_path.strip_prefix("wasm/"));
            if let Some(sub) = sub_opt {
                if sub == "index.html" {
                    template_html = Some(String::from_utf8_lossy(bytes).into_owned());
                } else {
                    let target = web_dir.join(sub);
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&target, bytes)?;
                }
            }
        }
        let html_tpl = template_html.ok_or_else(|| {
            GeneratorError::MissingArtifact("runtime stubs zip missing 'web/index.html'".to_owned())
        })?;
        let final_html = inject_wasm_index_html(&html_tpl, spec)
            .map_err(|e| GeneratorError::BuildFailed(format!("Web bundle pack error: {e}")))?;
        fs::write(web_dir.join("index.html"), final_html)?;
        on_log(&format!(
            "⚡ Instant-packed standalone shadcn/ui Web bundle -> {}",
            web_dir.display()
        ));
        outcome.wasm_dist_dir = Some(web_dir);
    }

    Ok(outcome)
}

pub fn bundle_runtime_stubs_zip(
    runner_exe: &Path,
    web_dist_dir: &Path,
    out_zip: &Path,
) -> Result<PathBuf, GeneratorError> {
    if !runner_exe.is_file() {
        return Err(GeneratorError::MissingArtifact(format!(
            "runner exe not found: {}",
            runner_exe.display()
        )));
    }
    let index_path = web_dist_dir.join("index.html");
    if !index_path.is_file() {
        return Err(GeneratorError::MissingArtifact(format!(
            "Web dist index.html not found: {}",
            index_path.display()
        )));
    }

    let mut files = BTreeMap::new();
    files.insert("fiori-tauri-runtime.exe".to_owned(), fs::read(runner_exe)?);
    collect_web_dir_recursive(web_dist_dir, web_dist_dir, &mut files)?;

    let zip_bytes = Ui5Bundle::write_zip_bytes(&files)?;
    if let Some(parent) = out_zip.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out_zip, zip_bytes)?;
    Ok(out_zip.to_path_buf())
}

fn collect_web_dir_recursive(
    root: &Path,
    current: &Path,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), GeneratorError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(current)?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_web_dir_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(format!("web/{rel}"), fs::read(&path)?);
        }
    }
    Ok(())
}
