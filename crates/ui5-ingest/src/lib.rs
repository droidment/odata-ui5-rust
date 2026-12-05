use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug, Error)]
pub enum Ui5IngestError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("XML parse error: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("invalid SAPUI5 bundle: {0}")]
    InvalidBundle(String),
}

#[derive(Debug, Clone)]
pub struct Ui5Bundle {
    pub source_label: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Ui5Bundle {
    pub fn from_dir(path: &Path) -> Result<Self, Ui5IngestError> {
        if !path.exists() {
            return Err(Ui5IngestError::InvalidBundle(format!(
                "path does not exist: {}",
                path.display()
            )));
        }
        let mut raw_files = BTreeMap::new();
        collect_dir_files(path, path, &mut raw_files)?;
        if raw_files.is_empty() {
            return Err(Ui5IngestError::InvalidBundle(format!(
                "directory contains no files: {}",
                path.display()
            )));
        }
        let normalized = normalize_bundle_paths(raw_files);
        Ok(Self {
            source_label: path.display().to_string(),
            files: normalized,
        })
    }

    pub fn from_zip_file(path: &Path) -> Result<Self, Ui5IngestError> {
        let bytes = fs::read(path)?;
        Self::from_zip_bytes(path.display().to_string(), &bytes)
    }

    pub fn from_zip_bytes(label: impl Into<String>, bytes: &[u8]) -> Result<Self, Ui5IngestError> {
        let cursor = Cursor::new(bytes);
        let mut archive = ZipArchive::new(cursor)?;
        let mut raw_files = BTreeMap::new();
        for idx in 0..archive.len() {
            let mut file = archive.by_index(idx)?;
            if file.is_dir() {
                continue;
            }
            let raw_name = file.name()?.into_owned();
            let norm = clean_rel_path(&raw_name);
            if norm.is_empty() || norm.contains("..") || norm.starts_with("__MACOSX/") {
                continue;
            }
            let mut buf = Vec::with_capacity(file.size().min(16 * 1024 * 1024) as usize);
            file.read_to_end(&mut buf)?;
            raw_files.insert(norm, buf);
        }
        if raw_files.is_empty() {
            return Err(Ui5IngestError::InvalidBundle(
                "zip archive contains no readable files".to_owned(),
            ));
        }
        let normalized = normalize_bundle_paths(raw_files);
        Ok(Self {
            source_label: label.into(),
            files: normalized,
        })
    }

    pub fn write_zip_bytes(files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, Ui5IngestError> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            for (path, data) in files {
                writer.start_file(clean_rel_path(path), options)?;
                writer.write_all(data)?;
            }
            writer.finish()?;
        }
        Ok(cursor.into_inner())
    }

    pub fn create_zip_from_dir(dir: &Path, out_zip: &Path) -> Result<(), Ui5IngestError> {
        let mut raw_files = BTreeMap::new();
        collect_dir_files(dir, dir, &mut raw_files)?;
        let bytes = Self::write_zip_bytes(&raw_files)?;
        if let Some(parent) = out_zip.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(out_zip, bytes)?;
        Ok(())
    }

    pub fn get_text(&self, rel_path: &str) -> Option<String> {
        let target = clean_rel_path(rel_path);
        self.files
            .get(&target)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn find_file_ending_with(&self, suffix: &str) -> Option<(&str, &[u8])> {
        let norm_suffix = clean_rel_path(suffix);
        self.files
            .iter()
            .find(|(k, _)| k.as_str() == norm_suffix || k.ends_with(&format!("/{norm_suffix}")))
            .map(|(k, v)| (k.as_str(), v.as_slice()))
    }

    pub fn find_metadata_xml(&self) -> Option<(String, String)> {
        let preferred = [
            "localService/metadata.xml",
            "localService/mainService/metadata.xml",
            "metadata.xml",
        ];
        for cand in preferred {
            if let Some((path, bytes)) = self.find_file_ending_with(cand) {
                return Some((path.to_owned(), String::from_utf8_lossy(bytes).into_owned()));
            }
        }
        for (path, bytes) in &self.files {
            if path.ends_with(".xml") {
                let text = String::from_utf8_lossy(bytes);
                if text.contains("<edmx:Edmx") || text.contains("<Edmx") {
                    return Some((path.clone(), text.into_owned()));
                }
            }
        }
        None
    }

    pub fn find_annotation_xmls(&self, manifest: Option<&ParsedManifest>) -> Vec<(String, String)> {
        let mut results = Vec::new();
        let mut seen = BTreeSet::new();

        if let Some(m) = manifest {
            for ann_path in &m.annotation_sources {
                if let Some((path, bytes)) = self.find_file_ending_with(ann_path)
                    && seen.insert(path.to_owned())
                {
                    results.push((path.to_owned(), String::from_utf8_lossy(bytes).into_owned()));
                }
            }
        }

        for (path, bytes) in &self.files {
            if path.ends_with(".xml")
                && !path.ends_with(".view.xml")
                && !path.ends_with(".fragment.xml")
            {
                let text = String::from_utf8_lossy(bytes);
                if (text.contains("<Annotations")
                    || path.to_ascii_lowercase().contains("annotation"))
                    && !text.contains("<edmx:Edmx")
                    && seen.insert(path.clone())
                {
                    results.push((path.clone(), text.into_owned()));
                }
            }
        }

        results
    }

    pub fn find_mockdata_jsons(&self) -> Vec<(String, String)> {
        let mut results = Vec::new();
        for (path, bytes) in &self.files {
            if path.ends_with(".json") && path.contains("mockdata/") {
                results.push((path.clone(), String::from_utf8_lossy(bytes).into_owned()));
            }
        }
        results
    }

    pub fn inspect_workspace(&self) -> Result<Ui5WorkspaceSummary, Ui5IngestError> {
        let file_paths: Vec<String> = self.files.keys().cloned().collect();

        let manifest = self
            .find_file_ending_with("manifest.json")
            .map(|(_, bytes)| ParsedManifest::parse(&String::from_utf8_lossy(bytes)))
            .transpose()?;

        let mut i18n = I18nCatalog::default();
        for (path, bytes) in &self.files {
            let file_name = path.rsplit('/').next().unwrap_or(path);
            if file_name.starts_with("i18n") && file_name.ends_with(".properties") {
                let parsed = I18nCatalog::parse_properties(&String::from_utf8_lossy(bytes));
                i18n.merge(parsed);
            }
        }

        let mut views = Vec::new();
        for (path, bytes) in &self.files {
            if path.ends_with(".view.xml") || path.ends_with(".fragment.xml") {
                let text = String::from_utf8_lossy(bytes);
                views.push(ParsedXmlView::parse(path, &text, &i18n)?);
            }
        }

        let mut controllers = Vec::new();
        for (path, bytes) in &self.files {
            if path.ends_with(".controller.js") || path.ends_with(".controller.ts") {
                let text = String::from_utf8_lossy(bytes);
                controllers.push(ParsedController::parse(path, &text));
            }
        }

        let (metadata_path, metadata_xml) = match self.find_metadata_xml() {
            Some((p, x)) => (Some(p), Some(x)),
            None => (None, None),
        };
        let annotation_files = self.find_annotation_xmls(manifest.as_ref());
        let mockdata_files = self.find_mockdata_jsons();

        Ok(Ui5WorkspaceSummary {
            source_label: self.source_label.clone(),
            file_count: self.files.len(),
            file_paths,
            manifest,
            metadata_path,
            metadata_xml,
            annotation_files,
            mockdata_files,
            i18n,
            views,
            controllers,
        })
    }
}

fn collect_dir_files(
    root: &Path,
    current: &Path,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), Ui5IngestError> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(current)? {
        entries.push(entry?.path());
    }
    entries.sort();

    for path in entries {
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name == "node_modules" || name == ".git" || name == "target" || name == "dist" {
            continue;
        }
        if path.is_dir() {
            collect_dir_files(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let norm = clean_rel_path(&rel);
            if !norm.is_empty() {
                out.insert(norm, fs::read(&path)?);
            }
        }
    }
    Ok(())
}

fn clean_rel_path(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    parts.join("/")
}

fn normalize_bundle_paths(raw: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    // Prefer rebasing around the shallowest `manifest.json` parent directory
    // so both `app/` and `app/webapp/` flatten cleanly to `manifest.json`.
    let mut manifest_prefixes: Vec<String> = raw
        .keys()
        .filter_map(|k| {
            if k == "manifest.json" {
                Some(String::new())
            } else {
                k.strip_suffix("/manifest.json")
                    .map(|prefix| format!("{prefix}/"))
            }
        })
        .collect();
    manifest_prefixes.sort_by_key(|p| p.matches('/').count());

    if let Some(prefix) = manifest_prefixes.into_iter().next() {
        if !prefix.is_empty() {
            let mut rebased = BTreeMap::new();
            for (k, v) in raw {
                let rel = k.strip_prefix(&prefix).unwrap_or(&k).to_owned();
                rebased.insert(rel, v);
            }
            return rebased;
        }
        return raw;
    }

    // Fallback: strip single shared top-level wrapper folder if every file sits inside it.
    let first_segments: BTreeSet<String> = raw
        .keys()
        .filter_map(|k| k.split_once('/').map(|(head, _)| head.to_owned()))
        .collect();
    let all_nested = raw.keys().all(|k| k.contains('/'));
    if all_nested
        && first_segments.len() == 1
        && let Some(top) = first_segments.into_iter().next()
    {
        let prefix = format!("{top}/");
        let mut rebased = BTreeMap::new();
        for (k, v) in raw {
            let rel = k.strip_prefix(&prefix).unwrap_or(&k).to_owned();
            rebased.insert(rel, v);
        }
        return rebased;
    }

    raw
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedManifest {
    pub app_id: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub application_version: Option<String>,
    pub main_service_uri: Option<String>,
    pub local_metadata_path: Option<String>,
    pub annotation_sources: Vec<String>,
    pub odata_version: Option<String>,
    pub main_entity_set: Option<String>,
    pub i18n_path: Option<String>,
    pub routing_targets: Vec<String>,
}

impl ParsedManifest {
    pub fn parse(raw_json: &str) -> Result<Self, Ui5IngestError> {
        let root: serde_json::Value = serde_json::from_str(raw_json)?;
        let sap_app = root.get("sap.app");
        let app_id = sap_app
            .and_then(|v| v.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("sap.custom.app")
            .to_owned();
        let title = sap_app
            .and_then(|v| v.get("title"))
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let description = sap_app
            .and_then(|v| v.get("description"))
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let application_version = sap_app
            .and_then(|v| v.get("applicationVersion"))
            .and_then(|v| v.get("version"))
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);

        let data_sources = sap_app
            .and_then(|v| v.get("dataSources"))
            .and_then(|v| v.as_object());

        let main_ds = data_sources.and_then(|map| {
            map.get("mainService").or_else(|| {
                map.values()
                    .find(|ds| ds.get("type").and_then(|t| t.as_str()) == Some("OData"))
            })
        });

        let main_service_uri = main_ds
            .and_then(|ds| ds.get("uri"))
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let settings = main_ds.and_then(|ds| ds.get("settings"));
        let local_metadata_path = settings
            .and_then(|s| s.get("localUri"))
            .and_then(|v| v.as_str())
            .map(clean_rel_path);
        let odata_version = settings
            .and_then(|s| s.get("odataVersion"))
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);

        let mut annotation_sources = Vec::new();
        if let Some(ann_list) = settings
            .and_then(|s| s.get("annotations"))
            .and_then(|v| v.as_array())
        {
            for ann in ann_list {
                if let Some(ann_key) = ann.as_str()
                    && let Some(ds) = data_sources.and_then(|m| m.get(ann_key))
                {
                    if let Some(local) = ds
                        .get("settings")
                        .and_then(|s| s.get("localUri"))
                        .and_then(|v| v.as_str())
                    {
                        annotation_sources.push(clean_rel_path(local));
                    } else if let Some(uri) = ds.get("uri").and_then(|v| v.as_str()) {
                        annotation_sources.push(clean_rel_path(uri));
                    }
                }
            }
        }

        let main_entity_set = extract_main_entity_set(&root);
        let i18n_path = root
            .get("sap.ui5")
            .and_then(|u| u.get("models"))
            .and_then(|m| m.get("i18n"))
            .and_then(|i| i.get("settings"))
            .and_then(|s| s.get("bundleUrl").or_else(|| s.get("bundleName")))
            .and_then(|v| v.as_str())
            .map(|s| {
                if s.ends_with(".properties") {
                    clean_rel_path(s)
                } else {
                    "i18n/i18n.properties".to_owned()
                }
            });

        let mut routing_targets = Vec::new();
        if let Some(routes) = root
            .get("sap.ui5")
            .and_then(|u| u.get("routing"))
            .and_then(|r| r.get("routes"))
            .and_then(|r| r.as_array())
        {
            for route in routes {
                if let Some(pattern) = route.get("pattern").and_then(|v| v.as_str()) {
                    if !pattern.is_empty() {
                        routing_targets.push(pattern.to_owned());
                    }
                } else if let Some(name) = route.get("name").and_then(|v| v.as_str()) {
                    routing_targets.push(name.to_owned());
                }
            }
        }

        Ok(Self {
            app_id,
            title,
            description,
            application_version,
            main_service_uri,
            local_metadata_path,
            annotation_sources,
            odata_version,
            main_entity_set,
            i18n_path,
            routing_targets,
        })
    }
}

fn extract_main_entity_set(root: &serde_json::Value) -> Option<String> {
    if let Some(pages) = root.get("sap.ui.generic.app").and_then(|g| g.get("pages"))
        && let Some(found) = find_entity_set_recursive(pages)
    {
        return Some(found);
    }
    if let Some(routes) = root
        .get("sap.ui5")
        .and_then(|u| u.get("routing"))
        .and_then(|r| r.get("routes"))
        .and_then(|r| r.as_array())
    {
        for route in routes {
            if let Some(pattern) = route.get("pattern").and_then(|v| v.as_str())
                && let Some((head, _)) = pattern.split_once('(')
            {
                let clean = head.trim_matches('/');
                if !clean.is_empty() && !clean.contains('{') {
                    return Some(clean.to_owned());
                }
            }
        }
    }
    None
}

fn find_entity_set_recursive(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::Object(map) => {
            if let Some(es) = map.get("entitySet").and_then(|v| v.as_str()) {
                return Some(es.to_owned());
            }
            for child in map.values() {
                if let Some(found) = find_entity_set_recursive(child) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Array(arr) => arr.iter().find_map(find_entity_set_recursive),
        _ => None,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct I18nCatalog {
    pub entries: BTreeMap<String, String>,
}

impl I18nCatalog {
    pub fn parse_properties(text: &str) -> Self {
        let mut entries = BTreeMap::new();
        let mut logical_lines = Vec::new();
        let mut acc = String::new();

        for raw_line in text.lines() {
            let trimmed = raw_line.trim_end_matches(['\r', '\n']);
            if acc.is_empty() {
                let start = trimmed.trim_start();
                if start.is_empty() || start.starts_with('#') || start.starts_with('!') {
                    continue;
                }
            }
            if let Some(stripped) = trimmed.strip_suffix('\\') {
                acc.push_str(stripped);
            } else {
                acc.push_str(trimmed);
                logical_lines.push(std::mem::take(&mut acc));
            }
        }
        if !acc.is_empty() {
            logical_lines.push(acc);
        }

        for line in logical_lines {
            let sep = line.find('=').or_else(|| line.find(':'));
            if let Some(idx) = sep {
                let key = line[..idx].trim().to_owned();
                let raw_val = line[idx + 1..].trim_start();
                let value = unescape_properties(raw_val);
                if !key.is_empty() {
                    entries.insert(key, value);
                }
            }
        }

        Self { entries }
    }

    pub fn merge(&mut self, other: I18nCatalog) {
        for (k, v) in other.entries {
            self.entries.entry(k).or_insert(v);
        }
    }

    pub fn resolve(&self, expr: &str) -> String {
        let trimmed = expr.trim();
        if let Some(inner) = trimmed
            .strip_prefix("{i18n>")
            .and_then(|s| s.strip_suffix('}'))
        {
            if let Some(val) = self.entries.get(inner.trim()) {
                return val.clone();
            }
            return inner.trim().to_owned();
        }
        if let Some(inner) = trimmed
            .strip_prefix("{{")
            .and_then(|s| s.strip_suffix("}}"))
            && let Some(val) = self.entries.get(inner.trim())
        {
            return val.clone();
        }
        trimmed.to_owned()
    }
}

fn unescape_properties(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SimpleBindingRule {
    pub property: String,
    pub operator: String,
    pub value: String,
}

impl SimpleBindingRule {
    pub fn parse_expression(expr: &str) -> Option<Self> {
        let trimmed = expr.trim();
        let body = trimmed
            .strip_prefix("{=")
            .and_then(|s| s.strip_suffix('}'))
            .map(str::trim)
            .unwrap_or(trimmed);

        // Negation: !${Prop} or !${%Prop}
        if let Some(after_bang) = body.strip_prefix('!') {
            let candidate = after_bang.trim();
            if let Some(prop) = extract_dollar_binding(candidate) {
                return Some(Self {
                    property: prop,
                    operator: "===".to_owned(),
                    value: "false".to_owned(),
                });
            }
        }

        // Binary operators
        for op in ["===", "!==", "==", "!=", ">=", "<=", ">", "<"] {
            if let Some((lhs, rhs)) = body.split_once(op)
                && let Some(prop) = extract_dollar_binding(lhs.trim())
            {
                let rhs_clean = rhs.trim().trim_matches('\'').trim_matches('"').to_owned();
                return Some(Self {
                    property: prop,
                    operator: op.to_owned(),
                    value: rhs_clean,
                });
            }
        }

        // Bare truthy binding: ${Prop}
        if let Some(prop) = extract_dollar_binding(body) {
            return Some(Self {
                property: prop,
                operator: "===".to_owned(),
                value: "true".to_owned(),
            });
        }

        None
    }
}

fn extract_dollar_binding(raw: &str) -> Option<String> {
    let inner = raw
        .strip_prefix("${")
        .and_then(|s| s.strip_suffix('}'))?
        .trim()
        .trim_start_matches('%')
        .trim_start_matches('/');
    let prop = inner.rsplit('/').next().unwrap_or(inner).trim();
    if prop.is_empty() {
        None
    } else {
        Some(prop.to_owned())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct XmlViewColumn {
    pub header: String,
    pub property_hint: Option<String>,
    pub width: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct XmlViewFilter {
    pub property: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct XmlViewButton {
    pub text: String,
    pub press_handler: Option<String>,
    pub visible_expr: Option<String>,
    pub visible_rule: Option<SimpleBindingRule>,
    pub enabled_expr: Option<String>,
    pub enabled_rule: Option<SimpleBindingRule>,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct XmlFormField {
    pub label: String,
    pub property_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedXmlView {
    pub path: String,
    pub view_name: Option<String>,
    pub controller_name: Option<String>,
    pub title: Option<String>,
    pub layout_kind: String,
    pub entity_set_hint: Option<String>,
    pub columns: Vec<XmlViewColumn>,
    pub filters: Vec<XmlViewFilter>,
    pub buttons: Vec<XmlViewButton>,
    pub form_fields: Vec<XmlFormField>,
}

impl ParsedXmlView {
    pub fn parse(path: &str, xml: &str, i18n: &I18nCatalog) -> Result<Self, Ui5IngestError> {
        let doc = Document::parse(xml)?;
        let root = doc.root_element();
        let controller_name = root.attribute("controllerName").map(ToOwned::to_owned);
        let view_name = root
            .attribute("viewName")
            .map(ToOwned::to_owned)
            .or_else(|| {
                path.rsplit('/')
                    .next()
                    .and_then(|f| {
                        f.strip_suffix(".view.xml")
                            .or_else(|| f.strip_suffix(".fragment.xml"))
                    })
                    .map(ToOwned::to_owned)
            });

        let mut layout_kind = if path.ends_with(".fragment.xml") {
            "Fragment".to_owned()
        } else {
            "View".to_owned()
        };
        let mut title = None;
        let mut entity_set_hint = None;
        let mut columns = Vec::new();
        let mut column_cell_props: Vec<Option<String>> = Vec::new();
        let mut filters = Vec::new();
        let mut buttons = Vec::new();
        let mut form_fields = Vec::new();

        for node in doc.descendants().filter(|n| n.is_element()) {
            let tag = node.tag_name().name();
            match tag {
                "DynamicPage" | "ObjectPageLayout" | "SemanticPage" | "Page" => {
                    if layout_kind == "View" || layout_kind == "Page" {
                        layout_kind = tag.to_owned();
                    }
                    if title.is_none()
                        && let Some(t) = node.attribute("title")
                    {
                        title = Some(i18n.resolve(t));
                    }
                }
                "Title" => {
                    if title.is_none()
                        && let Some(t) = node.attribute("text")
                    {
                        title = Some(i18n.resolve(t));
                    }
                }
                "ObjectPageDynamicHeaderTitle" | "ObjectPageHeader" => {
                    if title.is_none()
                        && let Some(t) = node
                            .attribute("objectTitle")
                            .or_else(|| node.attribute("title"))
                    {
                        title = Some(i18n.resolve(t));
                    }
                }
                "Table" => {
                    if entity_set_hint.is_none() {
                        entity_set_hint = node
                            .attribute("items")
                            .or_else(|| node.attribute("rows"))
                            .and_then(extract_entity_set_from_binding);
                    }
                }
                "SmartTable" => {
                    if entity_set_hint.is_none() {
                        entity_set_hint = node.attribute("entitySet").map(ToOwned::to_owned);
                    }
                }
                "Column" => {
                    let header = extract_column_header(node, i18n)
                        .unwrap_or_else(|| format!("Column {}", columns.len() + 1));
                    let width = node.attribute("width").map(ToOwned::to_owned);
                    let prop_hint = node
                        .attribute("sortProperty")
                        .or_else(|| node.attribute("filterProperty"))
                        .map(ToOwned::to_owned);
                    columns.push(XmlViewColumn {
                        header,
                        property_hint: prop_hint,
                        width,
                    });
                }
                "ColumnListItem" => {
                    if column_cell_props.is_empty() {
                        if let Some(cells_node) = node
                            .children()
                            .find(|c| c.is_element() && c.tag_name().name() == "cells")
                        {
                            for cell in cells_node.children().filter(|c| c.is_element()) {
                                column_cell_props.push(find_first_binding_in_subtree(cell));
                            }
                        } else {
                            for cell in node.children().filter(|c| c.is_element()) {
                                column_cell_props.push(find_first_binding_in_subtree(cell));
                            }
                        }
                    }
                }
                "FilterGroupItem" => {
                    let prop = node
                        .attribute("name")
                        .map(ToOwned::to_owned)
                        .unwrap_or_default();
                    let label = node
                        .attribute("label")
                        .map(|l| i18n.resolve(l))
                        .unwrap_or_else(|| prop.clone());
                    let resolved_prop = if !prop.is_empty() {
                        prop
                    } else {
                        find_first_binding_in_subtree(node).unwrap_or(label.clone())
                    };
                    filters.push(XmlViewFilter {
                        property: resolved_prop,
                        label,
                    });
                }
                "ControlConfiguration" => {
                    if let Some(key) = node.attribute("key") {
                        let label = node
                            .attribute("label")
                            .map(|l| i18n.resolve(l))
                            .unwrap_or_else(|| key.to_owned());
                        filters.push(XmlViewFilter {
                            property: key.to_owned(),
                            label,
                        });
                    }
                }
                "Button" | "OverflowToolbarButton" => {
                    let text = node
                        .attribute("text")
                        .or_else(|| node.attribute("tooltip"))
                        .map(|t| i18n.resolve(t))
                        .unwrap_or_else(|| "Action".to_owned());
                    let press_handler = node
                        .attribute("press")
                        .map(|s| s.trim_start_matches('.').to_owned());
                    let visible_expr = node.attribute("visible").map(ToOwned::to_owned);
                    let visible_rule = visible_expr
                        .as_deref()
                        .and_then(SimpleBindingRule::parse_expression);
                    let enabled_expr = node.attribute("enabled").map(ToOwned::to_owned);
                    let enabled_rule = enabled_expr
                        .as_deref()
                        .and_then(SimpleBindingRule::parse_expression);
                    let icon = node.attribute("icon").map(ToOwned::to_owned);
                    buttons.push(XmlViewButton {
                        text,
                        press_handler,
                        visible_expr,
                        visible_rule,
                        enabled_expr,
                        enabled_rule,
                        icon,
                    });
                }
                "SimpleForm" | "FormContainer" | "FormElement" => {
                    extract_form_fields(node, i18n, &mut form_fields);
                }
                "ObjectAttribute" | "ObjectStatus" => {
                    if let Some(raw_label) = node.attribute("title") {
                        let label = i18n.resolve(raw_label);
                        let prop = node
                            .attribute("text")
                            .or_else(|| node.attribute("state"))
                            .and_then(extract_binding_property);
                        push_unique_form_field(
                            &mut form_fields,
                            XmlFormField {
                                label,
                                property_hint: prop,
                            },
                        );
                    }
                }
                _ => {}
            }
        }

        // Pair Table `<Column>` headers with `<ColumnListItem>` cell property bindings.
        for (idx, col) in columns.iter_mut().enumerate() {
            if col.property_hint.is_none()
                && let Some(cell_prop) = column_cell_props.get(idx).and_then(|o| o.clone())
            {
                col.property_hint = Some(cell_prop);
            }
        }

        Ok(Self {
            path: path.to_owned(),
            view_name,
            controller_name,
            title,
            layout_kind,
            entity_set_hint,
            columns,
            filters,
            buttons,
            form_fields,
        })
    }
}

fn extract_column_header(col_node: Node<'_, '_>, i18n: &I18nCatalog) -> Option<String> {
    if let Some(t) = col_node.attribute("headerText") {
        return Some(i18n.resolve(t));
    }
    for desc in col_node.descendants().filter(|n| n.is_element()) {
        let name = desc.tag_name().name();
        if matches!(name, "Text" | "Label" | "Title")
            && let Some(raw) = desc.attribute("text")
        {
            return Some(i18n.resolve(raw));
        }
    }
    None
}

fn extract_form_fields(container: Node<'_, '_>, i18n: &I18nCatalog, out: &mut Vec<XmlFormField>) {
    let elements: Vec<Node<'_, '_>> = container.children().filter(|n| n.is_element()).collect();
    for (idx, el) in elements.iter().enumerate() {
        let tag = el.tag_name().name();
        if tag == "Label"
            && let Some(raw_label) = el.attribute("text")
        {
            let label = i18n.resolve(raw_label);
            let prop = elements
                .get(idx + 1)
                .and_then(|next| find_first_binding_in_subtree(*next));
            push_unique_form_field(
                out,
                XmlFormField {
                    label,
                    property_hint: prop,
                },
            );
        }
    }
}

fn push_unique_form_field(out: &mut Vec<XmlFormField>, candidate: XmlFormField) {
    if !out
        .iter()
        .any(|f| f.label == candidate.label && f.property_hint == candidate.property_hint)
    {
        out.push(candidate);
    }
}

fn extract_entity_set_from_binding(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.find('/') {
        let after = &trimmed[idx + 1..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            return Some(name);
        }
    }
    None
}

fn find_first_binding_in_subtree(node: Node<'_, '_>) -> Option<String> {
    for desc in node.descendants().filter(|n| n.is_element()) {
        for attr_name in [
            "text",
            "title",
            "value",
            "number",
            "selectedKey",
            "state",
            "selected",
        ] {
            if let Some(val) = desc.attribute(attr_name)
                && let Some(prop) = extract_binding_property(val)
            {
                return Some(prop);
            }
        }
    }
    None
}

fn extract_binding_property(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Some(idx) = trimmed.find("path:") {
        let rest = &trimmed[idx + 5..];
        let cleaned = rest
            .trim()
            .trim_start_matches(['\'', '"'])
            .split(['\'', '"', ',', '}'])
            .next()?
            .trim()
            .trim_start_matches('/');
        if !cleaned.is_empty() && !cleaned.contains('>') {
            return Some(cleaned.rsplit('/').next().unwrap_or(cleaned).to_owned());
        }
    }

    let mut search = trimmed;
    while let Some(open) = search.find('{') {
        let after = &search[open + 1..];
        let Some(close) = after.find('}') else {
            break;
        };
        let inner = after[..close].trim();
        if !inner.is_empty() && !inner.starts_with('=') && !inner.contains("i18n>") {
            let no_parts = inner.split(',').next().unwrap_or(inner).trim();
            let candidate = no_parts.trim_start_matches('/').trim_start_matches('>');
            if candidate
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '/')
            {
                let leaf = candidate.rsplit('/').next().unwrap_or(candidate);
                if !leaf.is_empty() {
                    return Some(leaf.to_owned());
                }
            }
        }
        search = &after[close + 1..];
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedController {
    pub path: String,
    pub controller_name: String,
    pub handler_names: Vec<String>,
    pub called_odata_operations: Vec<String>,
    pub referenced_models: Vec<String>,
}

impl ParsedController {
    pub fn parse(path: &str, js: &str) -> Self {
        let controller_name = extract_controller_name(path, js);
        let handler_names = extract_handler_names(js);
        let called_odata_operations = extract_odata_operations(js);
        let referenced_models = extract_quoted_calls(js, "getModel(");

        Self {
            path: path.to_owned(),
            controller_name,
            handler_names,
            called_odata_operations,
            referenced_models,
        }
    }
}

fn extract_controller_name(path: &str, js: &str) -> String {
    if let Some(idx) = js.find(".extend(") {
        let after = &js[idx + 8..];
        if let Some(first_q) = after.find(['"', '\'']) {
            let quote = after.as_bytes()[first_q] as char;
            let rest = &after[first_q + 1..];
            if let Some(end_q) = rest.find(quote) {
                return rest[..end_q].to_owned();
            }
        }
    }
    path.rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(".controller.js")
        .to_owned()
}

fn extract_handler_names(js: &str) -> Vec<String> {
    let mut handlers = BTreeSet::new();
    for line in js.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        // ES5: `onPress: function (...)`
        if let Some(idx) = trimmed.find(": function") {
            let name = trimmed[..idx].trim();
            if is_js_ident(name) {
                handlers.insert(name.to_owned());
            }
        }
        // ES6 method shorthand: `onPress(...) {`
        if let Some(paren_idx) = trimmed.find('(')
            && trimmed.ends_with('{')
        {
            let candidate = trimmed[..paren_idx].trim();
            let candidate = candidate.strip_prefix("async ").unwrap_or(candidate).trim();
            if is_js_ident(candidate)
                && !matches!(
                    candidate,
                    "if" | "for" | "while" | "switch" | "catch" | "function" | "return"
                )
            {
                handlers.insert(candidate.to_owned());
            }
        }
    }
    handlers.into_iter().collect()
}

fn extract_odata_operations(js: &str) -> Vec<String> {
    let mut ops = BTreeSet::new();
    for needle in [
        "callFunction(",
        ".read(",
        ".create(",
        ".update(",
        ".remove(",
        "bindContext(",
    ] {
        for target in extract_quoted_calls(js, needle) {
            ops.insert(target);
        }
    }
    ops.into_iter().collect()
}

fn extract_quoted_calls(js: &str, needle: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    let mut rest = js;
    while let Some(pos) = rest.find(needle) {
        let after = rest[pos + needle.len()..].trim_start();
        if let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let inner = &after[1..];
            if let Some(end) = inner.find(quote) {
                let val = inner[..end].trim();
                if !val.is_empty() {
                    out.insert(val.to_owned());
                }
            }
        }
        rest = &rest[pos + needle.len()..];
    }
    out.into_iter().collect()
}

fn is_js_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Ui5WorkspaceSummary {
    pub source_label: String,
    pub file_count: usize,
    pub file_paths: Vec<String>,
    pub manifest: Option<ParsedManifest>,
    pub metadata_path: Option<String>,
    pub metadata_xml: Option<String>,
    pub annotation_files: Vec<(String, String)>,
    pub mockdata_files: Vec<(String, String)>,
    pub i18n: I18nCatalog,
    pub views: Vec<ParsedXmlView>,
    pub controllers: Vec<ParsedController>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_i18n_and_simple_binding_rules() {
        let i18n = I18nCatalog::parse_properties(
            "# comment\nappTitle = Quality Worklist\ncolStatus = Usage Decision\n",
        );
        assert_eq!(i18n.resolve("{i18n>appTitle}"), "Quality Worklist");
        assert_eq!(i18n.resolve("Literal"), "Literal");

        let rule1 = SimpleBindingRule::parse_expression("{= ${DecisionCode} !== 'ACCEPTED' }")
            .expect("rule parses");
        assert_eq!(rule1.property, "DecisionCode");
        assert_eq!(rule1.operator, "!==");
        assert_eq!(rule1.value, "ACCEPTED");

        let rule2 =
            SimpleBindingRule::parse_expression("{= !${IsBlocked} }").expect("negated rule");
        assert_eq!(rule2.property, "IsBlocked");
        assert_eq!(rule2.value, "false");
    }

    #[test]
    fn ingests_custom_qm_worklist_dir_and_zip_roundtrip() {
        let sample_dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/samples/custom_qm_worklist");
        let summary = Ui5Bundle::from_dir(&sample_dir)
            .expect("from_dir")
            .inspect_workspace()
            .expect("inspect_workspace");

        assert!(summary.manifest.is_some());
        assert!(summary.metadata_xml.is_some());
        assert!(!summary.i18n.entries.is_empty());
        assert!(summary.views.len() >= 2);
        assert!(!summary.controllers.is_empty());

        let has_cols = summary.views.iter().any(|v| !v.columns.is_empty());
        assert!(has_cols, "expected at least one view with table columns");

        // Verify zip creation & re-ingestion matches cleanly.
        let bundle = Ui5Bundle::from_dir(&sample_dir).expect("from_dir");
        let zip_bytes = Ui5Bundle::write_zip_bytes(&bundle.files).expect("write_zip_bytes");
        let re_summary = Ui5Bundle::from_zip_bytes("sample.zip", &zip_bytes)
            .expect("from_zip_bytes")
            .inspect_workspace()
            .expect("re_inspect");

        assert_eq!(re_summary.file_count, summary.file_count);
        assert_eq!(re_summary.manifest, summary.manifest);
        assert_eq!(re_summary.views.len(), summary.views.len());
    }
}
