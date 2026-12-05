use std::collections::BTreeMap;

use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors raised while parsing an OData EDMX/CSDL XML document.
#[derive(Debug, Error)]
pub enum CsdlError {
    #[error("XML parse error: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("Missing <edmx:Edmx> root element")]
    MissingEdmxRoot,
    #[error("Missing <edmx:DataServices> element")]
    MissingDataServices,
    #[error("Missing required attribute '{attr}' on <{element}>")]
    MissingAttribute {
        element: &'static str,
        attr: &'static str,
    },
}

/// OData EDM primitive and custom property types.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdmType {
    String,
    Boolean,
    Int32,
    Int64,
    Decimal,
    Double,
    Date,
    DateTimeOffset,
    Guid,
    Binary,
    Other(String),
}

impl EdmType {
    /// Parses a CSDL `Type` attribute string (e.g. `Edm.String`, `Edm.Decimal`).
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "Edm.String" => Self::String,
            "Edm.Boolean" => Self::Boolean,
            "Edm.Int16" | "Edm.Int32" | "Edm.Byte" | "Edm.SByte" => Self::Int32,
            "Edm.Int64" => Self::Int64,
            "Edm.Decimal" => Self::Decimal,
            "Edm.Double" | "Edm.Single" => Self::Double,
            "Edm.Date" => Self::Date,
            "Edm.DateTimeOffset" => Self::DateTimeOffset,
            "Edm.Guid" => Self::Guid,
            "Edm.Binary" => Self::Binary,
            other => Self::Other(other.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::String => "Edm.String",
            Self::Boolean => "Edm.Boolean",
            Self::Int32 => "Edm.Int32",
            Self::Int64 => "Edm.Int64",
            Self::Decimal => "Edm.Decimal",
            Self::Double => "Edm.Double",
            Self::Date => "Edm.Date",
            Self::DateTimeOffset => "Edm.DateTimeOffset",
            Self::Guid => "Edm.Guid",
            Self::Binary => "Edm.Binary",
            Self::Other(s) => s.as_str(),
        }
    }
}

/// Property definition on an OData `EntityType` or `ComplexType`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    pub name: String,
    pub edm_type: EdmType,
    pub nullable: bool,
    pub max_length: Option<u32>,
    pub precision: Option<u32>,
    pub scale: Option<u32>,
}

/// Navigation property definition on an OData `EntityType`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigationProperty {
    pub name: String,
    pub type_name: String,
    pub partner: Option<String>,
}

/// Parameter on an OData `Action` or `Function`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionParameter {
    pub name: String,
    pub type_name: String,
    pub nullable: bool,
}

/// OData `Action` definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub name: String,
    pub full_name: String,
    pub is_bound: bool,
    pub parameters: Vec<ActionParameter>,
    pub return_type: Option<String>,
}

/// OData `EntityType` definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityType {
    pub name: String,
    pub full_name: String,
    pub keys: Vec<String>,
    pub properties: Vec<Property>,
    pub navigation_properties: Vec<NavigationProperty>,
}

impl EntityType {
    pub fn property(&self, name: &str) -> Option<&Property> {
        self.properties.iter().find(|p| p.name == name)
    }

    pub fn is_key(&self, name: &str) -> bool {
        self.keys.iter().any(|k| k == name)
    }
}

/// OData `EntitySet` exposed in an `EntityContainer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitySet {
    pub name: String,
    pub entity_type: String,
}

/// Expression AST for CSDL `<Annotation>` and `<PropertyValue>` entries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnnotationExpr {
    String(String),
    Int(i64),
    Bool(bool),
    Path(String),
    EnumMember(String),
    Collection(Vec<AnnotationExpr>),
    Record {
        record_type: Option<String>,
        properties: Vec<(String, AnnotationExpr)>,
    },
}

impl AnnotationExpr {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) | Self::EnumMember(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_path(&self) -> Option<&str> {
        match self {
            Self::Path(p) => Some(p.as_str()),
            _ => None,
        }
    }

    pub fn as_collection(&self) -> Option<&[AnnotationExpr]> {
        match self {
            Self::Collection(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    pub fn record_type(&self) -> Option<&str> {
        match self {
            Self::Record { record_type, .. } => record_type.as_deref(),
            _ => None,
        }
    }

    pub fn record_prop(&self, name: &str) -> Option<&AnnotationExpr> {
        match self {
            Self::Record { properties, .. } => properties
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, expr)| expr),
            _ => None,
        }
    }
}

/// Single CSDL `<Annotation>` attached to a target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub term: String,
    pub qualifier: Option<String>,
    pub expr: AnnotationExpr,
}

/// Annotations grouped under one normalized target path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnnotationTarget {
    pub target: String,
    pub annotations: Vec<Annotation>,
}

/// Parsed OData V4 EDMX/CSDL document with resolved aliases and annotations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CsdlDocument {
    pub edmx_version: String,
    pub namespaces: Vec<String>,
    pub aliases: BTreeMap<String, String>,
    pub entity_types: Vec<EntityType>,
    pub actions: Vec<Action>,
    pub entity_sets: Vec<EntitySet>,
    pub annotations: BTreeMap<String, AnnotationTarget>,
}

impl CsdlDocument {
    /// Parses an OData V4 EDMX XML string into a [`CsdlDocument`].
    pub fn parse_edmx(xml: &str) -> Result<Self, CsdlError> {
        let doc = Document::parse(xml)?;
        let root = doc.root_element();
        if root.tag_name().name() != "Edmx" {
            return Err(CsdlError::MissingEdmxRoot);
        }

        let edmx_version = root.attribute("Version").unwrap_or("4.0").to_owned();
        let mut aliases: BTreeMap<String, String> = BTreeMap::new();

        // Collect vocabulary / reference aliases first.
        for child in root.children().filter(|n| n.is_element()) {
            if child.tag_name().name() == "Reference" {
                for inc in child.children().filter(|n| n.is_element()) {
                    if inc.tag_name().name() == "Include"
                        && let (Some(ns), Some(alias)) =
                            (inc.attribute("Namespace"), inc.attribute("Alias"))
                    {
                        aliases.insert(alias.to_owned(), ns.to_owned());
                    }
                }
            }
        }

        let data_services = root
            .children()
            .find(|n| n.is_element() && n.tag_name().name() == "DataServices")
            .ok_or(CsdlError::MissingDataServices)?;

        let schemas: Vec<Node<'_, '_>> = data_services
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "Schema")
            .collect();

        let mut namespaces = Vec::with_capacity(schemas.len());
        for schema in &schemas {
            let ns = schema
                .attribute("Namespace")
                .ok_or(CsdlError::MissingAttribute {
                    element: "Schema",
                    attr: "Namespace",
                })?;
            namespaces.push(ns.to_owned());
            if let Some(alias) = schema.attribute("Alias") {
                aliases.insert(alias.to_owned(), ns.to_owned());
            }
        }

        let mut entity_types = Vec::new();
        let mut actions = Vec::new();
        let mut entity_sets = Vec::new();
        let mut annotations: BTreeMap<String, AnnotationTarget> = BTreeMap::new();

        for schema in schemas {
            let ns = schema.attribute("Namespace").unwrap_or_default();

            for node in schema.children().filter(|n| n.is_element()) {
                match node.tag_name().name() {
                    "EntityType" => {
                        entity_types.push(parse_entity_type(node, ns, &aliases)?);
                    }
                    "Action" => {
                        actions.push(parse_action(node, ns, &aliases)?);
                    }
                    "EntityContainer" => {
                        for item in node.children().filter(|n| n.is_element()) {
                            if item.tag_name().name() == "EntitySet" {
                                let name = item
                                    .attribute("Name")
                                    .ok_or(CsdlError::MissingAttribute {
                                        element: "EntitySet",
                                        attr: "Name",
                                    })?
                                    .to_owned();
                                let raw_type = item.attribute("EntityType").ok_or(
                                    CsdlError::MissingAttribute {
                                        element: "EntitySet",
                                        attr: "EntityType",
                                    },
                                )?;
                                entity_sets.push(EntitySet {
                                    name,
                                    entity_type: normalize_with_aliases(raw_type, &aliases),
                                });
                            }
                        }
                    }
                    "Annotations" => {
                        let raw_target =
                            node.attribute("Target")
                                .ok_or(CsdlError::MissingAttribute {
                                    element: "Annotations",
                                    attr: "Target",
                                })?;
                        let target = normalize_with_aliases(raw_target, &aliases);
                        let entry =
                            annotations
                                .entry(target.clone())
                                .or_insert_with(|| AnnotationTarget {
                                    target,
                                    annotations: Vec::new(),
                                });
                        for ann_node in node
                            .children()
                            .filter(|n| n.is_element() && n.tag_name().name() == "Annotation")
                        {
                            entry
                                .annotations
                                .push(parse_annotation(ann_node, &aliases)?);
                        }
                    }
                    _ => {}
                }
            }
        }

        Ok(Self {
            edmx_version,
            namespaces,
            aliases,
            entity_types,
            actions,
            entity_sets,
            annotations,
        })
    }

    /// Normalizes a schema-qualified name or annotation target path using parsed aliases.
    pub fn normalize_name(&self, raw: &str) -> String {
        normalize_with_aliases(raw, &self.aliases)
    }

    /// Looks up an [`EntityType`] by short name or full namespace-qualified name.
    pub fn entity_type(&self, name_or_full: &str) -> Option<&EntityType> {
        let normalized = self.normalize_name(name_or_full);
        self.entity_types
            .iter()
            .find(|et| et.full_name == normalized || et.name == name_or_full)
    }

    /// Looks up an [`EntitySet`] by name.
    pub fn entity_set(&self, name: &str) -> Option<&EntitySet> {
        self.entity_sets.iter().find(|es| es.name == name)
    }

    /// Returns all annotations attached to a normalized target (e.g. `Namespace.Type` or `Namespace.Type/Prop`).
    pub fn annotations_for(&self, target: &str) -> &[Annotation] {
        let normalized = self.normalize_name(target);
        self.annotations
            .get(&normalized)
            .map(|t| t.annotations.as_slice())
            .unwrap_or(&[])
    }

    /// Finds an annotation matching `term` (either alias form like `UI.LineItem` or full namespace form)
    /// and optional `qualifier`.
    pub fn find_annotation(
        &self,
        target: &str,
        term: &str,
        qualifier: Option<&str>,
    ) -> Option<&Annotation> {
        let wanted = self.normalize_name(term);
        self.annotations_for(target).iter().find(|ann| {
            self.normalize_name(&ann.term) == wanted && ann.qualifier.as_deref() == qualifier
        })
    }

    /// Returns all bound actions whose first binding parameter matches `entity_type_full_name`.
    pub fn bound_actions_for(&self, entity_type_full_name: &str) -> Vec<&Action> {
        let normalized = self.normalize_name(entity_type_full_name);
        self.actions
            .iter()
            .filter(|a| {
                a.is_bound
                    && a.parameters
                        .first()
                        .is_some_and(|p| p.type_name == normalized)
            })
            .collect()
    }
}

fn normalize_with_aliases(raw: &str, aliases: &BTreeMap<String, String>) -> String {
    let trimmed = raw.trim();
    if let Some((head, tail)) = trimmed.split_once('/') {
        format!(
            "{}/{}",
            replace_alias_prefix(head, aliases),
            replace_alias_prefix(tail, aliases)
        )
    } else {
        replace_alias_prefix(trimmed, aliases)
    }
}

fn replace_alias_prefix(segment: &str, aliases: &BTreeMap<String, String>) -> String {
    if let Some((prefix, rest)) = segment.split_once('.')
        && let Some(ns) = aliases.get(prefix)
    {
        return format!("{ns}.{rest}");
    }
    segment.to_owned()
}

fn parse_entity_type(
    node: Node<'_, '_>,
    namespace: &str,
    aliases: &BTreeMap<String, String>,
) -> Result<EntityType, CsdlError> {
    let name = node
        .attribute("Name")
        .ok_or(CsdlError::MissingAttribute {
            element: "EntityType",
            attr: "Name",
        })?
        .to_owned();
    let full_name = format!("{namespace}.{name}");
    let mut keys = Vec::new();
    let mut properties = Vec::new();
    let mut navigation_properties = Vec::new();

    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "Key" => {
                for prop_ref in child.children().filter(|n| n.is_element()) {
                    if prop_ref.tag_name().name() == "PropertyRef"
                        && let Some(key_name) = prop_ref.attribute("Name")
                    {
                        keys.push(key_name.to_owned());
                    }
                }
            }
            "Property" => {
                let prop_name = child
                    .attribute("Name")
                    .ok_or(CsdlError::MissingAttribute {
                        element: "Property",
                        attr: "Name",
                    })?
                    .to_owned();
                let raw_type = child.attribute("Type").ok_or(CsdlError::MissingAttribute {
                    element: "Property",
                    attr: "Type",
                })?;
                let nullable = child
                    .attribute("Nullable")
                    .map(|v| v != "false")
                    .unwrap_or(true);
                let max_length = child.attribute("MaxLength").and_then(|v| v.parse().ok());
                let precision = child.attribute("Precision").and_then(|v| v.parse().ok());
                let scale = child.attribute("Scale").and_then(|v| v.parse().ok());
                properties.push(Property {
                    name: prop_name,
                    edm_type: EdmType::parse(raw_type),
                    nullable,
                    max_length,
                    precision,
                    scale,
                });
            }
            "NavigationProperty" => {
                let nav_name = child
                    .attribute("Name")
                    .ok_or(CsdlError::MissingAttribute {
                        element: "NavigationProperty",
                        attr: "Name",
                    })?
                    .to_owned();
                let raw_type = child.attribute("Type").ok_or(CsdlError::MissingAttribute {
                    element: "NavigationProperty",
                    attr: "Type",
                })?;
                navigation_properties.push(NavigationProperty {
                    name: nav_name,
                    type_name: normalize_with_aliases(raw_type, aliases),
                    partner: child.attribute("Partner").map(ToOwned::to_owned),
                });
            }
            _ => {}
        }
    }

    Ok(EntityType {
        name,
        full_name,
        keys,
        properties,
        navigation_properties,
    })
}

fn parse_action(
    node: Node<'_, '_>,
    namespace: &str,
    aliases: &BTreeMap<String, String>,
) -> Result<Action, CsdlError> {
    let name = node
        .attribute("Name")
        .ok_or(CsdlError::MissingAttribute {
            element: "Action",
            attr: "Name",
        })?
        .to_owned();
    let full_name = format!("{namespace}.{name}");
    let is_bound = node.attribute("IsBound").is_some_and(|v| v == "true");
    let mut parameters = Vec::new();
    let mut return_type = None;

    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "Parameter" => {
                let param_name = child
                    .attribute("Name")
                    .ok_or(CsdlError::MissingAttribute {
                        element: "Parameter",
                        attr: "Name",
                    })?
                    .to_owned();
                let raw_type = child.attribute("Type").ok_or(CsdlError::MissingAttribute {
                    element: "Parameter",
                    attr: "Type",
                })?;
                let nullable = child
                    .attribute("Nullable")
                    .map(|v| v != "false")
                    .unwrap_or(true);
                parameters.push(ActionParameter {
                    name: param_name,
                    type_name: normalize_with_aliases(raw_type, aliases),
                    nullable,
                });
            }
            "ReturnType" => {
                if let Some(raw) = child.attribute("Type") {
                    return_type = Some(normalize_with_aliases(raw, aliases));
                }
            }
            _ => {}
        }
    }

    Ok(Action {
        name,
        full_name,
        is_bound,
        parameters,
        return_type,
    })
}

fn parse_annotation(
    node: Node<'_, '_>,
    aliases: &BTreeMap<String, String>,
) -> Result<Annotation, CsdlError> {
    let raw_term = node.attribute("Term").ok_or(CsdlError::MissingAttribute {
        element: "Annotation",
        attr: "Term",
    })?;
    let term = normalize_with_aliases(raw_term, aliases);
    let qualifier = node.attribute("Qualifier").map(ToOwned::to_owned);
    let expr = parse_inline_or_child_expr(node, aliases);

    Ok(Annotation {
        term,
        qualifier,
        expr,
    })
}

fn parse_inline_or_child_expr(
    node: Node<'_, '_>,
    aliases: &BTreeMap<String, String>,
) -> AnnotationExpr {
    if let Some(v) = node.attribute("String") {
        return AnnotationExpr::String(v.to_owned());
    }
    if let Some(v) = node.attribute("Int")
        && let Ok(parsed) = v.parse::<i64>()
    {
        return AnnotationExpr::Int(parsed);
    }
    if let Some(v) = node.attribute("Bool") {
        return AnnotationExpr::Bool(v == "true");
    }
    if let Some(v) = node
        .attribute("Path")
        .or_else(|| node.attribute("PropertyPath"))
        .or_else(|| node.attribute("AnnotationPath"))
    {
        return AnnotationExpr::Path(v.to_owned());
    }
    if let Some(v) = node.attribute("EnumMember") {
        return AnnotationExpr::EnumMember(v.to_owned());
    }

    if let Some(child) = node.children().find(|n| n.is_element()) {
        return parse_expr_node(child, aliases);
    }

    AnnotationExpr::Bool(true)
}

fn parse_expr_node(node: Node<'_, '_>, aliases: &BTreeMap<String, String>) -> AnnotationExpr {
    match node.tag_name().name() {
        "Collection" => {
            let items = node
                .children()
                .filter(|n| n.is_element())
                .map(|child| parse_expr_node(child, aliases))
                .collect();
            AnnotationExpr::Collection(items)
        }
        "Record" => {
            let record_type = node
                .attribute("Type")
                .map(|t| normalize_with_aliases(t, aliases));
            let mut properties = Vec::new();
            for child in node.children().filter(|n| n.is_element()) {
                if child.tag_name().name() == "PropertyValue"
                    && let Some(prop_name) = child.attribute("Property")
                {
                    let val = parse_inline_or_child_expr(child, aliases);
                    properties.push((prop_name.to_owned(), val));
                }
            }
            AnnotationExpr::Record {
                record_type,
                properties,
            }
        }
        "PropertyPath" | "Path" | "AnnotationPath" | "NavigationPropertyPath" => {
            AnnotationExpr::Path(node.text().unwrap_or_default().trim().to_owned())
        }
        "String" => AnnotationExpr::String(node.text().unwrap_or_default().to_owned()),
        "Int" => {
            let parsed = node
                .text()
                .and_then(|t| t.trim().parse::<i64>().ok())
                .unwrap_or(0);
            AnnotationExpr::Int(parsed)
        }
        "Bool" => AnnotationExpr::Bool(node.text().is_some_and(|t| t.trim() == "true")),
        "EnumMember" => {
            AnnotationExpr::EnumMember(node.text().unwrap_or_default().trim().to_owned())
        }
        _ => AnnotationExpr::String(node.text().unwrap_or_default().trim().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_METADATA: &str =
        include_str!("../../../assets/metadata/inspection_characteristics_metadata.xml");

    #[test]
    fn parses_inspection_characteristics_csdl() {
        let csdl = CsdlDocument::parse_edmx(SAMPLE_METADATA).expect("valid EDMX XML");
        assert_eq!(csdl.edmx_version, "4.0");
        assert_eq!(csdl.entity_types.len(), 3);
        assert_eq!(csdl.entity_sets.len(), 3);
        assert_eq!(csdl.actions.len(), 2);

        let main_type = csdl
            .entity_type("SAP.MasterInspCharacteristicType")
            .expect("main entity type resolved via alias");
        assert_eq!(
            main_type.keys,
            vec![
                "Plant",
                "MasterInspCharacteristic",
                "MasterInspCharcVersion"
            ]
        );
        assert_eq!(main_type.properties.len(), 19);
        assert_eq!(
            main_type
                .property("TargetValue")
                .expect("TargetValue property")
                .edm_type,
            EdmType::Decimal
        );

        let bound = csdl.bound_actions_for(&main_type.full_name);
        assert_eq!(bound.len(), 2);

        let plant_label = csdl
            .find_annotation(
                "SAP.MasterInspCharacteristicType/Plant",
                "Common.Label",
                None,
            )
            .expect("Common.Label on Plant");
        assert_eq!(plant_label.expr.as_str(), Some("Plant"));

        let plant_vh = csdl
            .find_annotation(
                "SAP.MasterInspCharacteristicType/Plant",
                "Common.ValueList",
                None,
            )
            .expect("Common.ValueList on Plant");
        assert_eq!(
            plant_vh
                .expr
                .record_prop("CollectionPath")
                .and_then(AnnotationExpr::as_str),
            Some("PlantValueHelp")
        );

        let line_item = csdl
            .find_annotation(
                "SAP.MasterInspCharacteristicType",
                "com.sap.vocabularies.UI.v1.LineItem",
                None,
            )
            .expect("UI.LineItem resolved via full namespace or alias");
        let items = line_item.expr.as_collection().expect("LineItem collection");
        assert_eq!(items.len(), 14);
    }
}
