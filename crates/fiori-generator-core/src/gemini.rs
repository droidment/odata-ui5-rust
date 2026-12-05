use std::collections::BTreeMap;
use std::time::Duration;

use odata_csdl::{CsdlDocument, EdmType};
use odata_ui_ir::EntityAppSpec;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use ui5_ingest::SimpleBindingRule;

use crate::GeneratorError;
use crate::inspector::InspectionReport;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeminiConfig {
    pub api_key: String,
    pub model: String,
}

impl Default for GeminiConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "gemini-2.5-flash".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedCondition {
    pub field: String,
    pub op: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedButtonRule {
    pub action_name: String,
    pub hide_when: Option<GeneratedCondition>,
    pub disable_when: Option<GeneratedCondition>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeneratedDataRule {
    pub name: String,
    pub condition: GeneratedCondition,
    pub target_field: String,
    pub set_value: String,
    pub auto_apply: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuleEnhancementSpec {
    pub button_rules: Vec<GeneratedButtonRule>,
    pub data_action_rules: Vec<GeneratedDataRule>,
    pub seed_rows: Vec<BTreeMap<String, serde_json::Value>>,
    pub notes: Vec<String>,
}

pub fn deterministic_defaults(
    report: &InspectionReport,
    overrides_seed_json: Option<&str>,
) -> RuleEnhancementSpec {
    let mut spec = RuleEnhancementSpec::default();

    // 1. Convert XML view `{= ${Prop} op val }` bindings into button rules.
    for btn in &report.extracted_buttons {
        let action_name = btn
            .handler_name
            .clone()
            .unwrap_or_else(|| btn.button_text.clone());
        let hide_when = btn.visible_rule.as_ref().map(negate_binding_to_condition);
        let disable_when = btn.enabled_rule.as_ref().map(negate_binding_to_condition);
        if hide_when.is_some() || disable_when.is_some() {
            spec.button_rules.push(GeneratedButtonRule {
                action_name,
                hide_when,
                disable_when,
            });
        }
    }

    // 2. Parse user-supplied seed JSON or localService/mockdata/*.json if present.
    if let Some(raw_seed) = overrides_seed_json.filter(|s| !s.trim().is_empty())
        && let Ok(rows) = parse_seed_rows_json(raw_seed)
        && !rows.is_empty()
    {
        spec.seed_rows = rows;
        spec.notes
            .push("Loaded seed rows from user JSON input.".to_owned());
    }
    if spec.seed_rows.is_empty()
        && let Some(summary) = &report.ui5_summary
    {
        for (_path, json_str) in &summary.mockdata_files {
            if let Ok(rows) = parse_seed_rows_json(json_str)
                && !rows.is_empty()
            {
                spec.seed_rows = rows;
                spec.notes
                    .push("Loaded seed rows from bundle localService mockdata.".to_owned());
                break;
            }
        }
    }

    // 3. Synthesize varied strongly-typed seed records & starter rule for the primary entity.
    if let Some(entity) = report.primary_entity() {
        if spec.seed_rows.is_empty() {
            spec.seed_rows = synthesize_seed_rows_for_entity(entity);
            spec.notes.push(format!(
                "Synthesized {} starter records for entity set {}.",
                spec.seed_rows.len(),
                entity.entity_set
            ));
        }

        if let Some(rule) = synthesize_starter_data_rule(entity) {
            spec.data_action_rules.push(rule);
        }
    }

    spec
}

pub fn synthesize_fiori_metadata_xml(
    cfg: &GeminiConfig,
    app_ref: &str,
    user_notes: &str,
) -> Result<String, GeneratorError> {
    if cfg.api_key.trim().is_empty() {
        return Err(GeneratorError::Llm(
            "Gemini API key is required to synthesize missing $metadata".to_owned(),
        ));
    }

    let prompt = format!(
        "Generate a clean, valid SAP OData V4 EDMX $metadata XML document for SAP Fiori app '{app_ref}'. \
         Extra user guidance: '{user_notes}'. \
         Requirements: \
         1) Output ONLY raw XML starting with <?xml version=\"1.0\" encoding=\"utf-8\"?> and <edmx:Edmx Version=\"4.0\" xmlns:edmx=\"http://docs.oasis-open.org/odata/ns/edmx\">. \
         2) Include one <Schema> with a main <EntityType>, a <Key>, 6-10 realistic typed properties (Edm.String, Edm.Int32, Edm.Decimal, Edm.Boolean), 2 bound <Action Name=\"...\" IsBound=\"true\"> definitions, an <EntityContainer Name=\"Container\"> with an <EntitySet>, and <Annotations> with UI.HeaderInfo, UI.SelectionFields, UI.LineItem, and Common.Label. \
         3) No markdown code fences or prose."
    );

    let raw = call_gemini_generate(cfg, &prompt, false)?;
    let xml = strip_markdown_fences(&raw);
    CsdlDocument::parse_edmx(&xml)?;
    Ok(xml)
}

pub fn enhance_app_with_gemini(
    cfg: &GeminiConfig,
    report: &InspectionReport,
    custom_instructions: &str,
    mut base: RuleEnhancementSpec,
) -> Result<RuleEnhancementSpec, GeneratorError> {
    if cfg.api_key.trim().is_empty() {
        return Err(GeneratorError::Llm("Gemini API key is empty".to_owned()));
    }
    let Some(entity) = report.primary_entity() else {
        return Err(GeneratorError::MissingArtifact(
            "no primary entity in blueprint for Gemini enhancement".to_owned(),
        ));
    };

    let props_summary: Vec<String> = entity
        .all_fields
        .iter()
        .map(|f| format!("{} ({:?}, label='{}')", f.property, f.edm_type, f.label))
        .collect();
    let actions_summary: Vec<String> = entity
        .list
        .actions
        .iter()
        .chain(entity.object.actions.iter())
        .map(|a| format!("{} (label='{}')", a.short_name, a.label))
        .collect();
    let controller_notes = report
        .ui5_summary
        .as_ref()
        .map(|s| {
            s.controllers
                .iter()
                .map(|c| {
                    format!(
                        "{}: handlers={:?}, ops={:?}",
                        c.controller_name, c.handler_names, c.called_odata_operations
                    )
                })
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();

    let prompt = format!(
        "You are assisting a Rust SAP Fiori desktop/WASM code generator.\n\
         App title: '{}'\n\
         EntitySet: '{}'\n\
         Properties: [{}]\n\
         Actions: [{}]\n\
         UI5 Controllers: [{}]\n\
         User instructions: '{}'\n\n\
         Return strict JSON matching this schema:\n\
         {{\n  \"button_rules\": [{{\"action_name\": \"...\", \"hide_when\": {{\"field\": \"Prop\", \"op\": \"==\", \"value\": \"...\"}}, \"disable_when\": null}}],\n  \
         \"data_action_rules\": [{{\"name\": \"Rule Name\", \"condition\": {{\"field\": \"Prop\", \"op\": \">\", \"value\": \"0\"}}, \"target_field\": \"StatusProp\", \"set_value\": \"ESCALATED\", \"auto_apply\": false}}],\n  \
         \"seed_rows\": [{{ \"KeyProp\": \"...\" }}],\n  \
         \"notes\": [\"brief summary\"]\n}}\n\
         Use ONLY exact property names from the list above. Valid ops: ==, !=, contains, >, >=, <, <=.",
        report.app_title,
        entity.entity_set,
        props_summary.join(", "),
        actions_summary.join(", "),
        controller_notes,
        custom_instructions
    );

    let raw_json = call_gemini_generate(cfg, &prompt, true)?;
    let cleaned = strip_markdown_fences(&raw_json);
    let parsed: RuleEnhancementSpec = serde_json::from_str(&cleaned)?;

    let valid_fields: BTreeMap<String, &crate::inspector::InspectionReport> = BTreeMap::new();
    let _ = valid_fields;
    let is_valid_prop = |name: &str| entity.all_fields.iter().any(|f| f.property == name);

    for br in parsed.button_rules {
        let hide_ok = br
            .hide_when
            .as_ref()
            .is_none_or(|c| is_valid_prop(&c.field));
        let dis_ok = br
            .disable_when
            .as_ref()
            .is_none_or(|c| is_valid_prop(&c.field));
        if hide_ok && dis_ok {
            base.button_rules.push(br);
        }
    }

    for dr in parsed.data_action_rules {
        if is_valid_prop(&dr.condition.field) && is_valid_prop(&dr.target_field) {
            base.data_action_rules.push(dr);
        }
    }

    if !parsed.seed_rows.is_empty() {
        base.seed_rows = parsed.seed_rows;
    }
    for note in parsed.notes {
        base.notes.push(format!("Gemini: {note}"));
    }

    Ok(base)
}

fn call_gemini_generate(
    cfg: &GeminiConfig,
    prompt: &str,
    json_mode: bool,
) -> Result<String, GeneratorError> {
    let model = if cfg.model.trim().is_empty() {
        "gemini-2.5-flash"
    } else {
        cfg.model.trim()
    };
    let endpoint =
        format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");

    let mut body = serde_json::json!({
        "contents": [{
            "role": "user",
            "parts": [{"text": prompt}]
        }]
    });
    if json_mode {
        body["generationConfig"] = serde_json::json!({
            "responseMimeType": "application/json",
            "temperature": 0.2
        });
    } else {
        body["generationConfig"] = serde_json::json!({
            "temperature": 0.2
        });
    }

    let client = Client::builder().timeout(Duration::from_secs(45)).build()?;
    let resp = client
        .post(&endpoint)
        .header("x-goog-api-key", cfg.api_key.trim())
        .json(&body)
        .send()?;

    let status = resp.status();
    let val: serde_json::Value = resp.json()?;
    if !status.is_success() {
        let msg = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("Gemini API returned an error");
        return Err(GeneratorError::Llm(format!("HTTP {status}: {msg}")));
    }

    let text = val
        .get("candidates")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|cand| cand.get("content"))
        .and_then(|content| content.get("parts"))
        .and_then(|parts| parts.as_array())
        .and_then(|parts| parts.first())
        .and_then(|part| part.get("text"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| {
            GeneratorError::Llm("unexpected Gemini JSON response structure".to_owned())
        })?;

    Ok(text.to_owned())
}

fn strip_markdown_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let body = rest
            .split_once('\n')
            .map(|(_, after_lang)| after_lang)
            .unwrap_or(rest);
        return body.trim_end_matches("```").trim().to_owned();
    }
    trimmed.to_owned()
}

fn negate_binding_to_condition(rule: &SimpleBindingRule) -> GeneratedCondition {
    let inverted_op = match rule.operator.as_str() {
        "===" | "==" => "!=",
        "!==" | "!=" => "==",
        ">" => "<=",
        ">=" => "<",
        "<" => ">=",
        "<=" => ">",
        other => other,
    };
    GeneratedCondition {
        field: rule.property.clone(),
        op: inverted_op.to_owned(),
        value: rule.value.clone(),
    }
}

fn parse_seed_rows_json(
    raw: &str,
) -> Result<Vec<BTreeMap<String, serde_json::Value>>, GeneratorError> {
    let v: serde_json::Value = serde_json::from_str(raw)?;
    let arr = if let Some(a) = v.as_array() {
        a
    } else if let Some(a) = v.get("value").and_then(|x| x.as_array()) {
        a
    } else if let Some(a) = v
        .get("d")
        .and_then(|d| d.get("results"))
        .and_then(|x| x.as_array())
    {
        a
    } else {
        return Ok(Vec::new());
    };

    let mut rows = Vec::new();
    for item in arr {
        if let Some(obj) = item.as_object() {
            let map: BTreeMap<String, serde_json::Value> =
                obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            rows.push(map);
        }
    }
    Ok(rows)
}

fn synthesize_seed_rows_for_entity(
    entity: &EntityAppSpec,
) -> Vec<BTreeMap<String, serde_json::Value>> {
    let statuses = [
        "OPEN",
        "IN_PROCESS",
        "RELEASED",
        "ACCEPTED",
        "REJECTED",
        "BLOCKED",
    ];
    let plants = ["1000", "1000", "2000", "2000", "3000", "1000"];
    let mut rows = Vec::with_capacity(6);

    for idx in 0..6usize {
        let mut row = BTreeMap::new();
        for field in &entity.all_fields {
            let lower = field.property.to_ascii_lowercase();
            let val = match field.edm_type {
                EdmType::Boolean => {
                    let b = if lower.contains("unplanned") || lower.contains("blocked") {
                        idx % 3 == 1
                    } else {
                        idx % 2 == 0
                    };
                    serde_json::Value::Bool(b)
                }
                EdmType::Int32 | EdmType::Int64 => {
                    let n = if lower.contains("criticality") {
                        match idx {
                            0 | 2 => 3,
                            1 | 4 => 1,
                            _ => 2,
                        }
                    } else if lower.contains("defect") || lower.contains("open") {
                        match idx {
                            0 | 2 => 0,
                            1 => 3,
                            3 => 1,
                            4 => 5,
                            _ => 0,
                        }
                    } else {
                        (idx as i64 + 1) * 10
                    };
                    serde_json::json!(n)
                }
                EdmType::Decimal | EdmType::Double => {
                    let f = ((idx + 1) as f64) * 12.5;
                    serde_json::json!(f)
                }
                _ => {
                    let s = if field.is_key {
                        format!(
                            "{}-{:04}",
                            entity
                                .type_name
                                .chars()
                                .filter(|c| c.is_ascii_uppercase())
                                .take(3)
                                .collect::<String>()
                                .if_empty_then("REC"),
                            1001 + idx
                        )
                    } else if lower.contains("plant") || lower.contains("werks") {
                        plants[idx].to_owned()
                    } else if lower.contains("status")
                        || lower.contains("decision")
                        || lower.contains("state")
                    {
                        statuses[idx].to_owned()
                    } else if lower.contains("currency") {
                        "USD".to_owned()
                    } else if lower.contains("unit") || lower.contains("uom") {
                        "MM".to_owned()
                    } else if lower.contains("date") || lower.contains("created") {
                        format!("2026-12-0{}", idx + 1)
                    } else if lower.contains("material") {
                        format!("MAT-QM-{}", 400 + idx)
                    } else if lower.contains("supplier") {
                        format!("ACME Industrial #{}", idx + 1)
                    } else if lower.contains("desc")
                        || lower.contains("text")
                        || lower.contains("name")
                        || lower.contains("title")
                    {
                        format!("{} Item #{}", entity.type_name, idx + 1)
                    } else {
                        format!("VAL-{:02}", idx + 1)
                    };
                    serde_json::Value::String(s)
                }
            };
            row.insert(field.property.clone(), val);
        }
        rows.push(row);
    }
    rows
}

fn synthesize_starter_data_rule(entity: &EntityAppSpec) -> Option<GeneratedDataRule> {
    let status_field = entity.all_fields.iter().find(|f| {
        let l = f.property.to_ascii_lowercase();
        (l.contains("status") || l.contains("decision") || l.contains("state"))
            && matches!(f.edm_type, EdmType::String | EdmType::Other(_))
    })?;

    if let Some(num_field) = entity.all_fields.iter().find(|f| {
        matches!(
            f.edm_type,
            EdmType::Int32 | EdmType::Int64 | EdmType::Decimal | EdmType::Double
        ) && !f.property.to_ascii_lowercase().contains("criticality")
    }) {
        return Some(GeneratedDataRule {
            name: format!("Flag rows with high {}", num_field.label),
            condition: GeneratedCondition {
                field: num_field.property.clone(),
                op: ">".to_owned(),
                value: "0".to_owned(),
            },
            target_field: status_field.property.clone(),
            set_value: "REVIEW_REQUIRED".to_owned(),
            auto_apply: false,
        });
    }

    Some(GeneratedDataRule {
        name: format!("Auto-review open {}", entity.type_name_plural),
        condition: GeneratedCondition {
            field: status_field.property.clone(),
            op: "==".to_owned(),
            value: "OPEN".to_owned(),
        },
        target_field: status_field.property.clone(),
        set_value: "IN_REVIEW".to_owned(),
        auto_apply: false,
    })
}

trait StrExt {
    fn if_empty_then(self, fallback: &str) -> String;
}

impl StrExt for String {
    fn if_empty_then(self, fallback: &str) -> String {
        if self.is_empty() {
            fallback.to_owned()
        } else {
            self
        }
    }
}
