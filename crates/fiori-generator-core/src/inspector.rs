use std::collections::BTreeMap;
use std::path::PathBuf;

use odata_csdl::CsdlDocument;
use odata_ui_ir::{AppBlueprint, EntityAppSpec, FieldSpec, compile_blueprint};
use serde::{Deserialize, Serialize};
use ui5_ingest::{SimpleBindingRule, Ui5Bundle, Ui5WorkspaceSummary};

use crate::GeneratorError;
use crate::catalog::{extract_fiori_app_id, lookup_fiori_template};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceKind {
    FioriLibrary { reference: String },
    CustomZip { path: PathBuf },
    CustomDir { path: PathBuf },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ArtifactRequirement {
    Required,
    Recommended,
    Optional,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ArtifactStatus {
    Present,
    Missing,
    SynthesizedByLlm,
    UserProvided,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArtifactSlot {
    pub key: String,
    pub label: String,
    pub requirement: ArtifactRequirement,
    pub status: ArtifactStatus,
    pub detail: String,
    pub prompt_hint: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtifactOverrides {
    pub metadata_xml: Option<String>,
    pub metadata_synthesized_by_llm: bool,
    pub annotation_xml: Option<String>,
    pub odata_service_url: Option<String>,
    pub seed_json: Option<String>,
    pub app_title: Option<String>,
    pub primary_entity_set: Option<String>,
    pub gemini_api_key_supplied: bool,
    pub custom_rules_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExtractedButtonBinding {
    pub button_text: String,
    pub handler_name: Option<String>,
    pub visible_rule: Option<SimpleBindingRule>,
    pub enabled_rule: Option<SimpleBindingRule>,
}

#[derive(Debug, Clone)]
pub struct InspectionReport {
    pub source: SourceKind,
    pub app_id: String,
    pub app_title: String,
    pub odata_version: String,
    pub service_url: String,
    pub primary_entity_set: Option<String>,
    pub csdl: Option<CsdlDocument>,
    pub blueprint: Option<AppBlueprint>,
    pub ui5_summary: Option<Ui5WorkspaceSummary>,
    pub column_width_hints: BTreeMap<String, f32>,
    pub extracted_buttons: Vec<ExtractedButtonBinding>,
    pub slots: Vec<ArtifactSlot>,
    pub resolved_fiori_id: Option<String>,
}

impl InspectionReport {
    pub fn has_all_required(&self) -> bool {
        self.slots
            .iter()
            .filter(|s| s.requirement == ArtifactRequirement::Required)
            .all(|s| s.status != ArtifactStatus::Missing)
    }

    pub fn missing_required(&self) -> Vec<&ArtifactSlot> {
        self.slots
            .iter()
            .filter(|s| {
                s.requirement == ArtifactRequirement::Required
                    && s.status == ArtifactStatus::Missing
            })
            .collect()
    }

    pub fn missing_or_recommended(&self) -> Vec<&ArtifactSlot> {
        self.slots
            .iter()
            .filter(|s| {
                s.status == ArtifactStatus::Missing
                    && matches!(
                        s.requirement,
                        ArtifactRequirement::Required | ArtifactRequirement::Recommended
                    )
            })
            .collect()
    }

    pub fn primary_entity(&self) -> Option<&EntityAppSpec> {
        let bp = self.blueprint.as_ref()?;
        if let Some(target) = &self.primary_entity_set
            && let Some(found) = bp.entity(target)
        {
            return Some(found);
        }
        bp.entities
            .iter()
            .find(|e| !e.entity_set.to_ascii_lowercase().contains("help"))
            .or_else(|| bp.entities.first())
    }
}

pub fn inspect_source(
    source: &SourceKind,
    overrides: &ArtifactOverrides,
) -> Result<InspectionReport, GeneratorError> {
    match source {
        SourceKind::FioriLibrary { reference } => inspect_fiori_library(reference, overrides),
        SourceKind::CustomZip { path } => {
            let bundle = Ui5Bundle::from_zip_file(path)?;
            inspect_ui5_bundle(source.clone(), &bundle, overrides)
        }
        SourceKind::CustomDir { path } => {
            let bundle = Ui5Bundle::from_dir(path)?;
            inspect_ui5_bundle(source.clone(), &bundle, overrides)
        }
    }
}

fn inspect_fiori_library(
    reference: &str,
    overrides: &ArtifactOverrides,
) -> Result<InspectionReport, GeneratorError> {
    let extracted_id = extract_fiori_app_id(reference);
    let template_opt = lookup_fiori_template(reference);

    let (
        mut app_id,
        mut app_title,
        mut odata_version,
        mut default_url,
        mut primary_entity,
        template_meta,
    ) = if let Some(resolved) = template_opt {
        (
            format!("sap.fiori.{}", resolved.template.id.to_ascii_lowercase()),
            resolved.template.title,
            resolved.template.odata_version,
            resolved.template.default_service_url,
            Some(resolved.template.primary_entity_set),
            resolved.metadata_xml,
        )
    } else {
        (
            format!(
                "sap.fiori.{}",
                if extracted_id.is_empty() {
                    "custom".to_owned()
                } else {
                    extracted_id.to_ascii_lowercase()
                }
            ),
            if extracted_id.is_empty() {
                "SAP Fiori App".to_owned()
            } else {
                format!("SAP Fiori App {extracted_id}")
            },
            "V4".to_owned(),
            "https://sap-gateway.example.corp/sap/opu/odata4/sap/custom_srv/0001/".to_owned(),
            None,
            None,
        )
    };

    if let Some(title) = overrides
        .app_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        app_title = title.to_owned();
    }
    if let Some(url) = overrides
        .odata_service_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        default_url = url.to_owned();
    } else if overrides.odata_service_url.is_none() {
        // Keep template default URL cleanly.
    }
    if let Some(es) = overrides
        .primary_entity_set
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        primary_entity = Some(es.to_owned());
    }

    let (metadata_xml, meta_status, meta_detail) = if let Some(user_meta) = overrides
        .metadata_xml
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if overrides.metadata_synthesized_by_llm {
            (
                Some(user_meta.to_owned()),
                ArtifactStatus::SynthesizedByLlm,
                "Generated & validated OData $metadata XML via Google Gemini".to_owned(),
            )
        } else {
            (
                Some(user_meta.to_owned()),
                ArtifactStatus::UserProvided,
                "Supplied by user ($metadata XML)".to_owned(),
            )
        }
    } else if let Some(bundled) = template_meta {
        (
            Some(bundled),
            ArtifactStatus::Present,
            format!("Resolved from built-in Fiori Library catalog ({extracted_id})"),
        )
    } else {
        (
            None,
            ArtifactStatus::Missing,
            format!(
                "No bundled $metadata for Fiori ID '{extracted_id}'. Upload $metadata.xml or generate starter CSDL with Gemini."
            ),
        )
    };

    let combined_xml = match (&metadata_xml, &overrides.annotation_xml) {
        (Some(meta), Some(ann)) if !ann.trim().is_empty() => Some(merge_annotation_schemas(
            meta,
            &[("user_annotations.xml".to_owned(), ann.clone())],
        )),
        (Some(meta), _) => Some(meta.clone()),
        (None, _) => None,
    };

    let (csdl, mut blueprint) = if let Some(xml) = &combined_xml {
        let doc = CsdlDocument::parse_edmx(xml)?;
        if doc.edmx_version.starts_with('1')
            || doc.edmx_version.starts_with('2')
            || xml.contains("Version=\"1.0\"")
        {
            odata_version = "V2".to_owned();
        }
        let bp = compile_blueprint(&doc);
        (Some(doc), Some(bp))
    } else {
        (None, None)
    };

    if primary_entity.is_none() {
        primary_entity = blueprint.as_ref().and_then(|bp| {
            bp.entities
                .iter()
                .find(|e| !e.entity_set.to_ascii_lowercase().contains("help"))
                .or_else(|| bp.entities.first())
                .map(|e| e.entity_set.clone())
        });
    }

    if let (Some(bp), Some(es)) = (&mut blueprint, &primary_entity) {
        normalize_primary_entity(bp, es);
    }

    let has_annotations = combined_xml
        .as_deref()
        .is_some_and(|x| x.contains("<Annotations"));
    let ann_status = if overrides
        .annotation_xml
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        ArtifactStatus::UserProvided
    } else if has_annotations {
        ArtifactStatus::Present
    } else {
        ArtifactStatus::Missing
    };

    let url_status = if overrides
        .odata_service_url
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        ArtifactStatus::UserProvided
    } else if metadata_xml.is_some() {
        ArtifactStatus::Present
    } else {
        ArtifactStatus::Missing
    };

    let seed_status = if overrides
        .seed_json
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        ArtifactStatus::UserProvided
    } else {
        ArtifactStatus::Missing
    };

    let slots = vec![
        ArtifactSlot {
            key: "metadata_xml".to_owned(),
            label: "OData $metadata XML".to_owned(),
            requirement: ArtifactRequirement::Required,
            status: meta_status,
            detail: meta_detail,
            prompt_hint: "Upload SAP /sap/opu/odata*/$metadata XML file or synthesize via Gemini."
                .to_owned(),
        },
        ArtifactSlot {
            key: "annotation_xml".to_owned(),
            label: "UI Vocabulary Annotations".to_owned(),
            requirement: ArtifactRequirement::Recommended,
            status: ann_status,
            detail: if ann_status == ArtifactStatus::Missing {
                "No UI.LineItem/SelectionFields found; generator will infer columns from properties."
                    .to_owned()
            } else {
                "UI Vocabulary annotations available".to_owned()
            },
            prompt_hint: "Optional external localService/annotation.xml file.".to_owned(),
        },
        ArtifactSlot {
            key: "service_url".to_owned(),
            label: "SAP OData Service Base URL".to_owned(),
            requirement: ArtifactRequirement::Recommended,
            status: url_status,
            detail: default_url.clone(),
            prompt_hint:
                "Enter live SAP Gateway/S4HANA service URL (app includes Demo Seed mode too)."
                    .to_owned(),
        },
        ArtifactSlot {
            key: "seed_data".to_owned(),
            label: "Offline / Mock Seed Rows (JSON)".to_owned(),
            requirement: ArtifactRequirement::Optional,
            status: seed_status,
            detail: if seed_status == ArtifactStatus::UserProvided {
                "Custom JSON mock rows provided".to_owned()
            } else {
                "Will synthesize type-safe realistic sample records automatically".to_owned()
            },
            prompt_hint: "Optional JSON array of entity records for instant offline .exe preview."
                .to_owned(),
        },
        ArtifactSlot {
            key: "gemini_api_key".to_owned(),
            label: "Google Gemini API Key".to_owned(),
            requirement: ArtifactRequirement::Optional,
            status: if overrides.gemini_api_key_supplied {
                ArtifactStatus::UserProvided
            } else {
                ArtifactStatus::Missing
            },
            detail: if overrides.gemini_api_key_supplied {
                "Gemini API key supplied in memory (header x-goog-api-key only)".to_owned()
            } else {
                "Optional — needed only to synthesize missing $metadata or smart business rules"
                    .to_owned()
            },
            prompt_hint: "Paste GEMINI_API_KEY (never saved inside generated Rust binaries)."
                .to_owned(),
        },
    ];

    app_id.shrink_to_fit();

    Ok(InspectionReport {
        source: SourceKind::FioriLibrary {
            reference: reference.to_owned(),
        },
        app_id,
        app_title,
        odata_version,
        service_url: default_url,
        primary_entity_set: primary_entity,
        csdl,
        blueprint,
        ui5_summary: None,
        column_width_hints: BTreeMap::new(),
        extracted_buttons: Vec::new(),
        slots,
        resolved_fiori_id: Some(extracted_id),
    })
}

fn inspect_ui5_bundle(
    source: SourceKind,
    bundle: &Ui5Bundle,
    overrides: &ArtifactOverrides,
) -> Result<InspectionReport, GeneratorError> {
    let summary = bundle.inspect_workspace()?;
    let manifest = summary.manifest.as_ref();

    let app_id = manifest
        .map(|m| m.app_id.clone())
        .unwrap_or_else(|| "sap.custom.worklist".to_owned());

    let mut app_title = manifest
        .and_then(|m| m.title.as_deref())
        .map(|raw| summary.i18n.resolve(raw))
        .or_else(|| summary.views.iter().find_map(|v| v.title.clone()))
        .unwrap_or_else(|| app_id.clone());
    if let Some(custom_title) = overrides
        .app_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        app_title = custom_title.to_owned();
    }

    let mut odata_version = manifest
        .and_then(|m| m.odata_version.clone())
        .map(|v| {
            if v.starts_with('2') {
                "V2".to_owned()
            } else {
                "V4".to_owned()
            }
        })
        .unwrap_or_else(|| "V4".to_owned());

    let service_url = overrides
        .odata_service_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| manifest.and_then(|m| m.main_service_uri.clone()))
        .unwrap_or_else(|| "/sap/opu/odata/sap/CUSTOM_SRV/".to_owned());

    let (metadata_xml, meta_status, meta_detail) = if let Some(user_meta) = overrides
        .metadata_xml
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if overrides.metadata_synthesized_by_llm {
            (
                Some(user_meta.to_owned()),
                ArtifactStatus::SynthesizedByLlm,
                "Generated & validated OData $metadata XML via Google Gemini".to_owned(),
            )
        } else {
            (
                Some(user_meta.to_owned()),
                ArtifactStatus::UserProvided,
                "User-supplied $metadata XML override".to_owned(),
            )
        }
    } else if let Some(bundle_meta) = &summary.metadata_xml {
        (
            Some(bundle_meta.clone()),
            ArtifactStatus::Present,
            format!(
                "Found {}",
                summary.metadata_path.as_deref().unwrap_or("metadata.xml")
            ),
        )
    } else {
        (
            None,
            ArtifactStatus::Missing,
            "No localService/metadata.xml found in bundle. Upload $metadata XML or generate via Gemini."
                .to_owned(),
        )
    };

    let mut ann_files = summary.annotation_files.clone();
    if let Some(user_ann) = overrides
        .annotation_xml
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        ann_files.push(("user_annotations.xml".to_owned(), user_ann.to_owned()));
    }

    let combined_xml = metadata_xml.as_ref().map(|meta| {
        if ann_files.is_empty() {
            meta.clone()
        } else {
            merge_annotation_schemas(meta, &ann_files)
        }
    });

    let (csdl, mut blueprint) = if let Some(xml) = &combined_xml {
        let doc = CsdlDocument::parse_edmx(xml)?;
        if doc.edmx_version.starts_with('1')
            || doc.edmx_version.starts_with('2')
            || xml.contains("Version=\"1.0\"")
        {
            odata_version = "V2".to_owned();
        }
        let bp = compile_blueprint(&doc);
        (Some(doc), Some(bp))
    } else {
        (None, None)
    };

    let mut primary_entity = overrides
        .primary_entity_set
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| manifest.and_then(|m| m.main_entity_set.clone()))
        .or_else(|| summary.views.iter().find_map(|v| v.entity_set_hint.clone()));

    if let Some(bp) = &blueprint {
        if let Some(ref candidate) = primary_entity {
            if bp.entity(candidate).is_none() {
                primary_entity = bp
                    .entities
                    .iter()
                    .find(|e| !e.entity_set.to_ascii_lowercase().contains("help"))
                    .or_else(|| bp.entities.first())
                    .map(|e| e.entity_set.clone());
            }
        } else {
            primary_entity = bp
                .entities
                .iter()
                .find(|e| !e.entity_set.to_ascii_lowercase().contains("help"))
                .or_else(|| bp.entities.first())
                .map(|e| e.entity_set.clone());
        }
    }

    let mut column_width_hints = BTreeMap::new();
    let mut extracted_buttons = Vec::new();
    for view in &summary.views {
        for btn in &view.buttons {
            extracted_buttons.push(ExtractedButtonBinding {
                button_text: btn.text.clone(),
                handler_name: btn.press_handler.clone(),
                visible_rule: btn.visible_rule.clone(),
                enabled_rule: btn.enabled_rule.clone(),
            });
        }
    }

    if let (Some(bp), Some(es)) = (&mut blueprint, &primary_entity) {
        enrich_blueprint_from_ui5(bp, es, &summary, &mut column_width_hints);
    }

    let has_xml_annotations = combined_xml
        .as_deref()
        .is_some_and(|x| x.contains("<Annotations"));
    let ann_status = if overrides
        .annotation_xml
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        ArtifactStatus::UserProvided
    } else if !summary.annotation_files.is_empty() || has_xml_annotations {
        ArtifactStatus::Present
    } else {
        ArtifactStatus::Missing
    };

    let url_status = if overrides
        .odata_service_url
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        ArtifactStatus::UserProvided
    } else if manifest.and_then(|m| m.main_service_uri.as_ref()).is_some() {
        ArtifactStatus::Present
    } else {
        ArtifactStatus::Missing
    };

    let seed_status = if overrides
        .seed_json
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        ArtifactStatus::UserProvided
    } else if !summary.mockdata_files.is_empty() {
        ArtifactStatus::Present
    } else {
        ArtifactStatus::Missing
    };

    let slots = vec![
        ArtifactSlot {
            key: "metadata_xml".to_owned(),
            label: "OData $metadata XML".to_owned(),
            requirement: ArtifactRequirement::Required,
            status: meta_status,
            detail: meta_detail,
            prompt_hint: "Upload SAP $metadata.xml or generate starter CSDL via Gemini.".to_owned(),
        },
        ArtifactSlot {
            key: "manifest_json".to_owned(),
            label: "SAPUI5 manifest.json".to_owned(),
            requirement: ArtifactRequirement::Recommended,
            status: if summary.manifest.is_some() {
                ArtifactStatus::Present
            } else {
                ArtifactStatus::Missing
            },
            detail: summary
                .manifest
                .as_ref()
                .map(|m| format!("App ID: {} (OData {})", m.app_id, odata_version))
                .unwrap_or_else(|| "manifest.json missing; using bundle heuristics".to_owned()),
            prompt_hint: "Include webapp/manifest.json inside your SAPUI5 .zip.".to_owned(),
        },
        ArtifactSlot {
            key: "ui5_views".to_owned(),
            label: "SAPUI5 XML Views / Fragments".to_owned(),
            requirement: ArtifactRequirement::Recommended,
            status: if summary.views.is_empty() {
                ArtifactStatus::Missing
            } else {
                ArtifactStatus::Present
            },
            detail: format!("{} view/fragment file(s) parsed", summary.views.len()),
            prompt_hint:
                "XML views supply custom Worklist columns, FilterBar & button expressions."
                    .to_owned(),
        },
        ArtifactSlot {
            key: "annotation_xml".to_owned(),
            label: "UI Annotations (LineItem / SelectionFields)".to_owned(),
            requirement: ArtifactRequirement::Recommended,
            status: ann_status,
            detail: if !summary.annotation_files.is_empty() {
                format!(
                    "{} annotation file(s) merged",
                    summary.annotation_files.len()
                )
            } else if has_xml_annotations {
                "Embedded in $metadata".to_owned()
            } else if !summary.views.is_empty() {
                "Inferred layout from SAPUI5 XML Views".to_owned()
            } else {
                "No annotation file; property heuristics apply".to_owned()
            },
            prompt_hint: "Optional annotation.xml if annotations live outside $metadata."
                .to_owned(),
        },
        ArtifactSlot {
            key: "ui5_controllers".to_owned(),
            label: "SAPUI5 JS/TS Controllers".to_owned(),
            requirement: ArtifactRequirement::Optional,
            status: if summary.controllers.is_empty() {
                ArtifactStatus::Missing
            } else {
                ArtifactStatus::Present
            },
            detail: format!("{} controller file(s) analyzed", summary.controllers.len()),
            prompt_hint: "Controller handlers & callFunction(...) names inform Rust action stubs."
                .to_owned(),
        },
        ArtifactSlot {
            key: "i18n".to_owned(),
            label: "i18n.properties Translations".to_owned(),
            requirement: ArtifactRequirement::Optional,
            status: if summary.i18n.entries.is_empty() {
                ArtifactStatus::Missing
            } else {
                ArtifactStatus::Present
            },
            detail: format!("{} i18n label key(s) resolved", summary.i18n.entries.len()),
            prompt_hint: "Resolves {i18n>...} labels into human-friendly Rust UI strings."
                .to_owned(),
        },
        ArtifactSlot {
            key: "service_url".to_owned(),
            label: "SAP OData Service Base URL".to_owned(),
            requirement: ArtifactRequirement::Recommended,
            status: url_status,
            detail: service_url.clone(),
            prompt_hint: "Live Gateway/CAP URL used when toggling out of Demo Seed mode."
                .to_owned(),
        },
        ArtifactSlot {
            key: "seed_data".to_owned(),
            label: "Mock / Demo Seed Rows".to_owned(),
            requirement: ArtifactRequirement::Optional,
            status: seed_status,
            detail: if !summary.mockdata_files.is_empty() {
                format!(
                    "{} localService mockdata JSON file(s)",
                    summary.mockdata_files.len()
                )
            } else if overrides
                .seed_json
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            {
                "Custom JSON mock rows supplied".to_owned()
            } else {
                "Generator will create type-safe demo seed rows (or enrich with Gemini)".to_owned()
            },
            prompt_hint: "Optional JSON seed array for offline .exe testing.".to_owned(),
        },
        ArtifactSlot {
            key: "gemini_api_key".to_owned(),
            label: "Google Gemini API Key".to_owned(),
            requirement: ArtifactRequirement::Optional,
            status: if overrides.gemini_api_key_supplied {
                ArtifactStatus::UserProvided
            } else {
                ArtifactStatus::Missing
            },
            detail: if overrides.gemini_api_key_supplied {
                "Gemini API key supplied in memory (header x-goog-api-key only)".to_owned()
            } else {
                "Optional — translates JS controller handlers/expressions & custom rules".to_owned()
            },
            prompt_hint: "Paste GEMINI_API_KEY (never embedded in generated binaries).".to_owned(),
        },
    ];

    Ok(InspectionReport {
        source,
        app_id,
        app_title,
        odata_version,
        service_url,
        primary_entity_set: primary_entity,
        csdl,
        blueprint,
        ui5_summary: Some(summary),
        column_width_hints,
        extracted_buttons,
        slots,
        resolved_fiori_id: None,
    })
}

fn merge_annotation_schemas(base_metadata: &str, annotation_files: &[(String, String)]) -> String {
    let mut extra_blocks = String::new();
    for (_path, content) in annotation_files {
        if let Some(start) = content.find("<Schema")
            && let Some(end) = content.rfind("</Schema>")
        {
            extra_blocks.push('\n');
            extra_blocks.push_str(&content[start..end + "</Schema>".len()]);
        }
    }
    if extra_blocks.is_empty() {
        return base_metadata.to_owned();
    }
    if let Some(close_pos) = base_metadata.rfind("</edmx:DataServices>") {
        let mut combined = String::with_capacity(base_metadata.len() + extra_blocks.len());
        combined.push_str(&base_metadata[..close_pos]);
        combined.push_str(&extra_blocks);
        combined.push('\n');
        combined.push_str(&base_metadata[close_pos..]);
        combined
    } else if let Some(close_pos) = base_metadata.rfind("</DataServices>") {
        let mut combined = String::with_capacity(base_metadata.len() + extra_blocks.len());
        combined.push_str(&base_metadata[..close_pos]);
        combined.push_str(&extra_blocks);
        combined.push('\n');
        combined.push_str(&base_metadata[close_pos..]);
        combined
    } else {
        base_metadata.to_owned()
    }
}

fn normalize_primary_entity(bp: &mut AppBlueprint, primary_entity: &str) {
    if let Some(idx) = bp
        .entities
        .iter()
        .position(|e| e.entity_set == primary_entity)
        && idx > 0
    {
        let item = bp.entities.remove(idx);
        bp.entities.insert(0, item);
    }
}

fn enrich_blueprint_from_ui5(
    bp: &mut AppBlueprint,
    primary_entity: &str,
    summary: &Ui5WorkspaceSummary,
    column_width_hints: &mut BTreeMap<String, f32>,
) {
    normalize_primary_entity(bp, primary_entity);

    let Some(entity) = bp
        .entities
        .iter_mut()
        .find(|e| e.entity_set == primary_entity)
    else {
        return;
    };

    // Map property -> friendly label from XML views and forms.
    let mut xml_labels: BTreeMap<String, String> = BTreeMap::new();
    let mut xml_cols: Vec<(String, String, Option<f32>)> = Vec::new();
    let mut xml_filters: Vec<(String, String)> = Vec::new();

    for view in &summary.views {
        for col in &view.columns {
            if let Some(prop) = &col.property_hint {
                let px_width = col.width.as_deref().and_then(parse_ui5_width_px);
                if let Some(w) = px_width {
                    column_width_hints.insert(prop.clone(), w);
                }
                xml_labels
                    .entry(prop.clone())
                    .or_insert_with(|| col.header.clone());
                if !xml_cols.iter().any(|(p, _, _)| p == prop) {
                    xml_cols.push((prop.clone(), col.header.clone(), px_width));
                }
            }
        }
        for flt in &view.filters {
            xml_labels
                .entry(flt.property.clone())
                .or_insert_with(|| flt.label.clone());
            if !xml_filters.iter().any(|(p, _)| p == &flt.property) {
                xml_filters.push((flt.property.clone(), flt.label.clone()));
            }
        }
        for ff in &view.form_fields {
            if let Some(prop) = &ff.property_hint {
                xml_labels
                    .entry(prop.clone())
                    .or_insert_with(|| ff.label.clone());
            }
        }
    }

    // Apply friendly labels to all_fields, columns, and selection_fields.
    let apply_label = |field: &mut FieldSpec| {
        if let Some(lbl) = xml_labels.get(&field.property) {
            field.label = lbl.clone();
        } else {
            // Check i18n keys matching property name heuristically.
            for (k, v) in &summary.i18n.entries {
                if k.eq_ignore_ascii_case(&field.property)
                    || k.eq_ignore_ascii_case(&format!("col{}", field.property))
                    || k.eq_ignore_ascii_case(&format!("lbl{}", field.property))
                {
                    field.label = v.clone();
                    break;
                }
            }
        }
    };

    for f in &mut entity.all_fields {
        apply_label(f);
    }
    for f in &mut entity.list.columns {
        apply_label(f);
    }
    for f in &mut entity.list.selection_fields {
        apply_label(f);
    }
    for facet in &mut entity.object.facets {
        for f in &mut facet.fields {
            apply_label(f);
        }
    }

    // Order / construct table columns from XML `<Table>` if views specified columns matching entity properties.
    let mut matched_cols = Vec::new();
    for (prop, header, _) in &xml_cols {
        if let Some(mut field) = entity
            .all_fields
            .iter()
            .find(|f| f.property == *prop)
            .cloned()
        {
            field.label = header.clone();
            matched_cols.push(field);
        }
    }
    if !matched_cols.is_empty() {
        entity.list.columns = matched_cols;
    }

    // Order / construct FilterBar selection fields if XML `<FilterBar>` specified them.
    let mut matched_filters = Vec::new();
    for (prop, label) in &xml_filters {
        if let Some(mut field) = entity
            .all_fields
            .iter()
            .find(|f| f.property == *prop)
            .cloned()
        {
            field.label = label.clone();
            matched_filters.push(field);
        }
    }
    if !matched_filters.is_empty() {
        entity.list.selection_fields = matched_filters;
    }
}

fn parse_ui5_width_px(raw: &str) -> Option<f32> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(rem) = trimmed.strip_suffix("rem") {
        let val: f32 = rem.trim().parse().ok()?;
        return Some((val * 16.0).clamp(64.0, 420.0));
    }
    if let Some(px) = trimmed.strip_suffix("px") {
        let val: f32 = px.trim().parse().ok()?;
        return Some(val.clamp(64.0, 420.0));
    }
    None
}
