use std::collections::{BTreeMap, HashSet};

use odata_csdl::{AnnotationExpr, CsdlDocument, EdmType, EntityType};
use serde::{Deserialize, Serialize};

/// Top-level UI-framework-agnostic blueprint compiled from OData CSDL + Fiori annotations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppBlueprint {
    pub namespaces: Vec<String>,
    pub entities: Vec<EntityAppSpec>,
}

impl AppBlueprint {
    pub fn entity(&self, entity_set_name: &str) -> Option<&EntityAppSpec> {
        self.entities
            .iter()
            .find(|e| e.entity_set == entity_set_name)
    }
}

/// Complete List Report + Object Page specification for a single OData EntitySet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityAppSpec {
    pub entity_set: String,
    pub entity_type: String,
    pub keys: Vec<String>,
    pub type_name: String,
    pub type_name_plural: String,
    pub title_path: Option<String>,
    pub description_path: Option<String>,
    pub list: ListSpec,
    pub object: ObjectSpec,
    pub all_fields: Vec<FieldSpec>,
}

/// Fiori List Report specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListSpec {
    pub selection_fields: Vec<FieldSpec>,
    pub columns: Vec<FieldSpec>,
    pub actions: Vec<ActionSpec>,
}

/// Fiori Object Page specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectSpec {
    pub facets: Vec<FacetSpec>,
    pub actions: Vec<ActionSpec>,
}

/// A section/card inside an Object Page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FacetSpec {
    pub id: String,
    pub label: String,
    pub fields: Vec<FieldSpec>,
}

/// Metadata for a rendered field, filter control, or table column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldSpec {
    pub property: String,
    pub label: String,
    pub edm_type: EdmType,
    pub is_key: bool,
    pub nullable: bool,
    pub max_length: Option<u32>,
    pub criticality_path: Option<String>,
    pub value_help: Option<ValueHelpSpec>,
}

/// Value Help (`Common.ValueList`) descriptor attached to a property.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueHelpSpec {
    pub label: String,
    pub collection_path: String,
    pub key_property: String,
    pub display_columns: Vec<String>,
}

/// Bound or unbound action exposed in List Report or Object Page toolbars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionSpec {
    pub label: String,
    pub action: String,
    pub short_name: String,
    pub is_bound: bool,
}

/// Compiles a parsed [`CsdlDocument`] into an [`AppBlueprint`], applying fallback heuristics
/// when vocabulary annotations are partial or absent.
pub fn compile_blueprint(csdl: &CsdlDocument) -> AppBlueprint {
    let mut entities = Vec::with_capacity(csdl.entity_sets.len());

    for entity_set in &csdl.entity_sets {
        let Some(entity_type) = csdl.entity_type(&entity_set.entity_type) else {
            continue;
        };
        entities.push(compile_entity(csdl, &entity_set.name, entity_type));
    }

    AppBlueprint {
        namespaces: csdl.namespaces.clone(),
        entities,
    }
}

fn compile_entity(csdl: &CsdlDocument, entity_set_name: &str, et: &EntityType) -> EntityAppSpec {
    let mut field_map: BTreeMap<String, FieldSpec> = BTreeMap::new();
    let mut all_fields = Vec::with_capacity(et.properties.len());

    for prop in &et.properties {
        let prop_target = format!("{}/{}", et.full_name, prop.name);
        let label = csdl
            .find_annotation(&prop_target, "Common.Label", None)
            .and_then(|a| a.expr.as_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| humanize_identifier(&prop.name));
        let value_help = parse_value_help(csdl, &prop_target, &prop.name, &label);

        let spec = FieldSpec {
            property: prop.name.clone(),
            label,
            edm_type: prop.edm_type.clone(),
            is_key: et.is_key(&prop.name),
            nullable: prop.nullable,
            max_length: prop.max_length,
            criticality_path: None,
            value_help,
        };
        field_map.insert(prop.name.clone(), spec.clone());
        all_fields.push(spec);
    }

    // HeaderInfo
    let fallback_singular = humanize_identifier(et.name.strip_suffix("Type").unwrap_or(&et.name));
    let fallback_plural = humanize_identifier(entity_set_name);
    let mut type_name = fallback_singular;
    let mut type_name_plural = fallback_plural;
    let mut title_path = et.properties.first().map(|p| p.name.clone());
    let mut description_path = et.keys.first().cloned();

    if let Some(header_info) = csdl.find_annotation(&et.full_name, "UI.HeaderInfo", None) {
        if let Some(tn) = header_info
            .expr
            .record_prop("TypeName")
            .and_then(AnnotationExpr::as_str)
        {
            type_name = tn.to_owned();
        }
        if let Some(tnp) = header_info
            .expr
            .record_prop("TypeNamePlural")
            .and_then(AnnotationExpr::as_str)
        {
            type_name_plural = tnp.to_owned();
        }
        if let Some(title) = header_info
            .expr
            .record_prop("Title")
            .and_then(|r| r.record_prop("Value"))
            .and_then(AnnotationExpr::as_path)
        {
            title_path = Some(title.to_owned());
        }
        if let Some(desc) = header_info
            .expr
            .record_prop("Description")
            .and_then(|r| r.record_prop("Value"))
            .and_then(AnnotationExpr::as_path)
        {
            description_path = Some(desc.to_owned());
        }
    }

    // SelectionFields
    let mut selection_fields = Vec::new();
    if let Some(sel_ann) = csdl.find_annotation(&et.full_name, "UI.SelectionFields", None)
        && let Some(items) = sel_ann.expr.as_collection()
    {
        for item in items {
            if let Some(prop_path) = item.as_path()
                && let Some(field) = field_map.get(prop_path)
            {
                selection_fields.push(field.clone());
            }
        }
    }

    // LineItem (columns + actions)
    let mut columns = Vec::new();
    let mut list_actions = Vec::new();
    if let Some(line_ann) = csdl.find_annotation(&et.full_name, "UI.LineItem", None)
        && let Some(items) = line_ann.expr.as_collection()
    {
        for item in items {
            let rtype = item.record_type().unwrap_or_default();
            if rtype.ends_with("DataFieldForAction") {
                if let Some(action_name) =
                    item.record_prop("Action").and_then(AnnotationExpr::as_str)
                {
                    let label = item
                        .record_prop("Label")
                        .and_then(AnnotationExpr::as_str)
                        .map(ToOwned::to_owned)
                        .unwrap_or_else(|| humanize_identifier(short_action_name(action_name)));
                    let normalized_action = csdl.normalize_name(action_name);
                    let is_bound = csdl
                        .actions
                        .iter()
                        .find(|a| a.full_name == normalized_action || a.name == action_name)
                        .is_some_and(|a| a.is_bound);
                    list_actions.push(ActionSpec {
                        label,
                        action: normalized_action.clone(),
                        short_name: short_action_name(&normalized_action).to_owned(),
                        is_bound,
                    });
                }
            } else if let Some(val_path) =
                item.record_prop("Value").and_then(AnnotationExpr::as_path)
                && let Some(base_field) = field_map.get(val_path)
            {
                let mut col = base_field.clone();
                if let Some(label_override) =
                    item.record_prop("Label").and_then(AnnotationExpr::as_str)
                {
                    col.label = label_override.to_owned();
                }
                if let Some(crit_path) = item
                    .record_prop("Criticality")
                    .and_then(AnnotationExpr::as_path)
                {
                    col.criticality_path = Some(crit_path.to_owned());
                }
                columns.push(col);
            }
        }
    }

    // Fallback heuristic if UI.LineItem was absent or empty.
    if columns.is_empty() {
        columns = all_fields.iter().take(8).cloned().collect();
    }

    // Facets -> FieldGroups
    let mut facets = Vec::new();
    if let Some(facets_ann) = csdl.find_annotation(&et.full_name, "UI.Facets", None)
        && let Some(items) = facets_ann.expr.as_collection()
    {
        for (idx, item) in items.iter().enumerate() {
            let target_path = item
                .record_prop("Target")
                .and_then(AnnotationExpr::as_path)
                .unwrap_or_default();
            let id = item
                .record_prop("ID")
                .and_then(AnnotationExpr::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("Facet{idx}"));
            let mut label = item
                .record_prop("Label")
                .and_then(AnnotationExpr::as_str)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| id.clone());

            if let Some(fg_qualifier) = parse_field_group_qualifier(target_path)
                && let Some(fg_ann) =
                    csdl.find_annotation(&et.full_name, "UI.FieldGroup", Some(fg_qualifier))
            {
                if let Some(fg_label) = fg_ann
                    .expr
                    .record_prop("Label")
                    .and_then(AnnotationExpr::as_str)
                {
                    label = fg_label.to_owned();
                }
                let mut facet_fields = Vec::new();
                if let Some(data_items) = fg_ann
                    .expr
                    .record_prop("Data")
                    .and_then(AnnotationExpr::as_collection)
                {
                    for data_rec in data_items {
                        if let Some(prop_path) = data_rec
                            .record_prop("Value")
                            .and_then(AnnotationExpr::as_path)
                            && let Some(base) = field_map.get(prop_path)
                        {
                            let mut field = base.clone();
                            if let Some(crit_path) = data_rec
                                .record_prop("Criticality")
                                .and_then(AnnotationExpr::as_path)
                            {
                                field.criticality_path = Some(crit_path.to_owned());
                            }
                            facet_fields.push(field);
                        }
                    }
                }
                if !facet_fields.is_empty() {
                    facets.push(FacetSpec {
                        id,
                        label,
                        fields: facet_fields,
                    });
                }
            }
        }
    }

    // Fallback heuristic if no UI.Facets / UI.FieldGroups resolved.
    if facets.is_empty() {
        facets.push(FacetSpec {
            id: "General".to_owned(),
            label: "General".to_owned(),
            fields: all_fields.clone(),
        });
    }

    // Object Page actions start with List bound actions plus any remaining bound actions in CSDL.
    let mut seen_actions: HashSet<String> = HashSet::new();
    let mut object_actions = Vec::new();
    for action in &list_actions {
        if action.is_bound && seen_actions.insert(action.action.clone()) {
            object_actions.push(action.clone());
        }
    }
    for action in csdl.bound_actions_for(&et.full_name) {
        if seen_actions.insert(action.full_name.clone()) {
            object_actions.push(ActionSpec {
                label: humanize_identifier(&action.name),
                action: action.full_name.clone(),
                short_name: action.name.clone(),
                is_bound: true,
            });
        }
    }

    EntityAppSpec {
        entity_set: entity_set_name.to_owned(),
        entity_type: et.full_name.clone(),
        keys: et.keys.clone(),
        type_name,
        type_name_plural,
        title_path,
        description_path,
        list: ListSpec {
            selection_fields,
            columns,
            actions: list_actions,
        },
        object: ObjectSpec {
            facets,
            actions: object_actions,
        },
        all_fields,
    }
}

fn parse_value_help(
    csdl: &CsdlDocument,
    prop_target: &str,
    prop_name: &str,
    fallback_label: &str,
) -> Option<ValueHelpSpec> {
    let ann = csdl.find_annotation(prop_target, "Common.ValueList", None)?;
    let collection_path = ann
        .expr
        .record_prop("CollectionPath")
        .and_then(AnnotationExpr::as_str)?
        .to_owned();
    let label = ann
        .expr
        .record_prop("Label")
        .and_then(AnnotationExpr::as_str)
        .unwrap_or(fallback_label)
        .to_owned();

    let mut key_property = prop_name.to_owned();
    let mut display_columns = Vec::new();

    if let Some(params) = ann
        .expr
        .record_prop("Parameters")
        .and_then(AnnotationExpr::as_collection)
    {
        for param in params {
            let rtype = param.record_type().unwrap_or_default();
            if let Some(vl_prop) = param
                .record_prop("ValueListProperty")
                .and_then(AnnotationExpr::as_str)
            {
                if rtype.ends_with("ValueListParameterInOut")
                    || rtype.ends_with("ValueListParameterOut")
                {
                    key_property = vl_prop.to_owned();
                }
                if !display_columns.iter().any(|c| c == vl_prop) {
                    display_columns.push(vl_prop.to_owned());
                }
            }
        }
    }

    if display_columns.is_empty() {
        display_columns.push(key_property.clone());
    }

    Some(ValueHelpSpec {
        label,
        collection_path,
        key_property,
        display_columns,
    })
}

fn parse_field_group_qualifier(annotation_path: &str) -> Option<&str> {
    let trimmed = annotation_path.trim().trim_start_matches('@');
    let (term, qualifier) = trimmed.split_once('#')?;
    if term.ends_with("FieldGroup") {
        Some(qualifier)
    } else {
        None
    }
}

fn short_action_name(action: &str) -> &str {
    action.rsplit('.').next().unwrap_or(action)
}

fn humanize_identifier(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 6);
    let mut prev_lower = false;
    for ch in raw.chars() {
        if ch == '_' {
            out.push(' ');
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower {
            out.push(' ');
        }
        out.push(ch);
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_METADATA: &str =
        include_str!("../../../assets/metadata/inspection_characteristics_metadata.xml");

    #[test]
    fn compiles_f2358_inspection_characteristics_blueprint() {
        let csdl = CsdlDocument::parse_edmx(SAMPLE_METADATA).expect("valid EDMX");
        let blueprint = compile_blueprint(&csdl);

        assert_eq!(blueprint.entities.len(), 3);
        let main = blueprint
            .entity("MasterInspCharacteristics")
            .expect("MasterInspCharacteristics entity spec");

        assert_eq!(main.type_name, "Master Inspection Characteristic");
        assert_eq!(main.type_name_plural, "Master Inspection Characteristics");
        assert_eq!(main.title_path.as_deref(), Some("InspCharacteristicText"));
        assert_eq!(
            main.description_path.as_deref(),
            Some("MasterInspCharacteristic")
        );

        assert_eq!(main.list.selection_fields.len(), 4);
        assert_eq!(main.list.columns.len(), 13);
        assert_eq!(main.list.actions.len(), 2);
        assert_eq!(main.list.actions[0].short_name, "ReleaseCharacteristic");
        assert_eq!(main.list.actions[1].short_name, "CreateNewVersion");

        let status_col = main
            .list
            .columns
            .iter()
            .find(|c| c.property == "ReleaseStatus")
            .expect("ReleaseStatus column");
        assert_eq!(
            status_col.criticality_path.as_deref(),
            Some("StatusCriticality")
        );

        let plant_field = main
            .all_fields
            .iter()
            .find(|f| f.property == "Plant")
            .expect("Plant field");
        let plant_vh = plant_field
            .value_help
            .as_ref()
            .expect("Plant ValueHelpSpec");
        assert_eq!(plant_vh.collection_path, "PlantValueHelp");
        assert_eq!(plant_vh.key_property, "Plant");
        assert_eq!(
            plant_vh.display_columns,
            vec!["Plant", "PlantName", "Country"]
        );

        let method_field = main
            .all_fields
            .iter()
            .find(|f| f.property == "InspectionMethod")
            .expect("InspectionMethod field");
        assert_eq!(
            method_field
                .value_help
                .as_ref()
                .expect("InspectionMethod ValueHelpSpec")
                .collection_path,
            "InspectionMethodHelp"
        );

        assert_eq!(main.object.facets.len(), 3);
        assert_eq!(main.object.facets[0].label, "General Data");
        assert_eq!(main.object.facets[1].label, "Quantitative Tolerances (SPC)");
        assert_eq!(main.object.facets[2].label, "Inspection Method & Catalogs");
        assert_eq!(main.object.actions.len(), 2);

        // Fallback heuristics for Value Help entities without UI annotations:
        let vh = blueprint
            .entity("PlantValueHelp")
            .expect("PlantValueHelp spec");
        assert_eq!(vh.list.columns.len(), 3);
        assert_eq!(vh.object.facets.len(), 1);
    }
}
