use std::collections::BTreeMap;

use odata_csdl::EdmType;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

/// Errors raised by [`HttpODataClient`].
#[derive(Debug, Error)]
pub enum ClientError {
    #[error("HTTP transport error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("HTTP {status}: {body}")]
    Status { status: u16, body: String },
    #[error("JSON payload error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Unexpected OData response structure: {0}")]
    Protocol(String),
}

/// Dynamic typed OData value backed by EDM primitive semantics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EdmValue {
    Null,
    Bool(bool),
    Int(i64),
    Decimal(String),
    Float(f64),
    String(String),
    Date(String),
}

impl EdmValue {
    pub fn display_text(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => if *b { "true" } else { "false" }.to_owned(),
            Self::Int(i) => i.to_string(),
            Self::Decimal(d) | Self::String(d) | Self::Date(d) => d.clone(),
            Self::Float(f) => format!("{f}"),
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(f) => Some(*f),
            Self::Int(i) => Some(*i as f64),
            Self::Decimal(d) => d.parse::<f64>().ok(),
            _ => None,
        }
    }

    /// Parses user text input according to the target property's [`EdmType`].
    pub fn parse_input(raw: &str, edm_type: &EdmType) -> Result<Self, String> {
        let trimmed = raw.trim();
        match edm_type {
            EdmType::String | EdmType::Guid | EdmType::Binary | EdmType::Other(_) => {
                if trimmed.is_empty() {
                    Ok(Self::Null)
                } else {
                    Ok(Self::String(raw.to_owned()))
                }
            }
            EdmType::Boolean => match trimmed.to_ascii_lowercase().as_str() {
                "" => Ok(Self::Null),
                "true" | "1" | "yes" => Ok(Self::Bool(true)),
                "false" | "0" | "no" => Ok(Self::Bool(false)),
                _ => Err(format!("Expected boolean (true/false), got '{trimmed}'")),
            },
            EdmType::Int32 | EdmType::Int64 => {
                if trimmed.is_empty() {
                    Ok(Self::Null)
                } else {
                    trimmed
                        .parse::<i64>()
                        .map(Self::Int)
                        .map_err(|_| format!("Expected integer, got '{trimmed}'"))
                }
            }
            EdmType::Decimal => {
                if trimmed.is_empty() {
                    Ok(Self::Null)
                } else {
                    trimmed
                        .parse::<f64>()
                        .map_err(|_| format!("Expected decimal number, got '{trimmed}'"))?;
                    Ok(Self::Decimal(trimmed.to_owned()))
                }
            }
            EdmType::Double => {
                if trimmed.is_empty() {
                    Ok(Self::Null)
                } else {
                    trimmed
                        .parse::<f64>()
                        .map(Self::Float)
                        .map_err(|_| format!("Expected floating-point number, got '{trimmed}'"))
                }
            }
            EdmType::Date | EdmType::DateTimeOffset => {
                if trimmed.is_empty() {
                    Ok(Self::Null)
                } else if *edm_type == EdmType::Date && !is_iso_date(trimmed) {
                    Err(format!("Expected YYYY-MM-DD date, got '{trimmed}'"))
                } else {
                    Ok(Self::Date(trimmed.to_owned()))
                }
            }
        }
    }

    pub fn from_json(value: &Value, hint: Option<&EdmType>) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(b) => Self::Bool(*b),
            Value::Number(n) => {
                if let Some(EdmType::Decimal) = hint {
                    Self::Decimal(n.to_string())
                } else if let Some(i) = n.as_i64() {
                    Self::Int(i)
                } else if let Some(f) = n.as_f64() {
                    Self::Float(f)
                } else {
                    Self::Decimal(n.to_string())
                }
            }
            Value::String(s) => match hint {
                Some(EdmType::Decimal) => Self::Decimal(s.clone()),
                Some(EdmType::Date | EdmType::DateTimeOffset) => Self::Date(s.clone()),
                _ => Self::String(s.clone()),
            },
            other => Self::String(other.to_string()),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(b) => Value::Bool(*b),
            Self::Int(i) => Value::Number((*i).into()),
            Self::Decimal(d) => d
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
                .unwrap_or_else(|| Value::String(d.clone())),
            Self::Float(f) => serde_json::Number::from_f64(*f)
                .map(Value::Number)
                .unwrap_or(Value::Null),
            Self::String(s) | Self::Date(s) => Value::String(s.clone()),
        }
    }
}

fn is_iso_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

/// Dynamic OData entity instance backed by property name -> [`EdmValue`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct EntityRecord {
    pub values: BTreeMap<String, EdmValue>,
    pub etag: Option<String>,
}

impl EntityRecord {
    pub fn get_str(&self, property: &str) -> String {
        self.values
            .get(property)
            .map(EdmValue::display_text)
            .unwrap_or_default()
    }

    pub fn from_json_object(obj: &Map<String, Value>, hints: &BTreeMap<String, EdmType>) -> Self {
        let mut values = BTreeMap::new();
        let mut etag = None;

        for (k, v) in obj {
            if k == "@odata.etag" {
                etag = v.as_str().map(ToOwned::to_owned);
                continue;
            }
            if k.starts_with("@odata.") {
                continue;
            }
            values.insert(k.clone(), EdmValue::from_json(v, hints.get(k)));
        }

        Self { values, etag }
    }

    pub fn to_json_object(&self) -> Value {
        let mut map = Map::new();
        for (k, v) in &self.values {
            map.insert(k.clone(), v.to_json());
        }
        Value::Object(map)
    }

    /// Formats an OData V4 key predicate such as `('1010')` or
    /// `(Plant='1010',MasterInspCharacteristic='DIM-OD',MasterInspCharcVersion='000001')`.
    pub fn odata_key_predicate(&self, keys: &[String]) -> String {
        if keys.len() == 1 {
            let val = self.values.get(&keys[0]).unwrap_or(&EdmValue::Null);
            return format!("({})", format_key_literal(val));
        }
        let parts: Vec<String> = keys
            .iter()
            .map(|k| {
                let val = self.values.get(k).unwrap_or(&EdmValue::Null);
                format!("{k}={}", format_key_literal(val))
            })
            .collect();
        format!("({})", parts.join(","))
    }

    pub fn extract_keys(&self, keys: &[String]) -> BTreeMap<String, EdmValue> {
        let mut map = BTreeMap::new();
        for key in keys {
            if let Some(val) = self.values.get(key) {
                map.insert(key.clone(), val.clone());
            }
        }
        map
    }
}

fn format_key_literal(val: &EdmValue) -> String {
    match val {
        EdmValue::Null => "null".to_owned(),
        EdmValue::Bool(b) => b.to_string(),
        EdmValue::Int(i) => i.to_string(),
        EdmValue::Decimal(d) => d.clone(),
        EdmValue::Float(f) => f.to_string(),
        EdmValue::Date(d) => d.clone(),
        EdmValue::String(s) => format!("'{}'", s.replace('\'', "''")),
    }
}

/// OData V4 system query options builder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ODataQuery {
    pub select: Vec<String>,
    pub filter: Option<String>,
    pub orderby: Option<String>,
    pub top: Option<usize>,
    pub skip: Option<usize>,
    pub search: Option<String>,
}

impl ODataQuery {
    pub fn to_query_string(&self) -> String {
        let mut params = Vec::new();
        if !self.select.is_empty() {
            params.push(format!(
                "$select={}",
                urlencoding::encode(&self.select.join(","))
            ));
        }
        if let Some(filter) = &self.filter
            && !filter.trim().is_empty()
        {
            params.push(format!("$filter={}", urlencoding::encode(filter.trim())));
        }
        if let Some(orderby) = &self.orderby
            && !orderby.trim().is_empty()
        {
            params.push(format!("$orderby={}", urlencoding::encode(orderby.trim())));
        }
        if let Some(top) = self.top {
            params.push(format!("$top={top}"));
        }
        if let Some(skip) = self.skip {
            params.push(format!("$skip={skip}"));
        }
        if let Some(search) = &self.search
            && !search.trim().is_empty()
        {
            params.push(format!("$search={}", urlencoding::encode(search.trim())));
        }
        if params.is_empty() {
            String::new()
        } else {
            format!("?{}", params.join("&"))
        }
    }
}

/// Authentication mechanism for remote SAP Gateway / OData endpoints.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AuthConfig {
    #[default]
    None,
    Basic {
        username: String,
        password: String,
    },
    Bearer(String),
}

/// Cross-platform async HTTP/JSON OData V4 client (`reqwest` native TLS or browser `fetch` on WASM).
#[derive(Debug, Clone)]
pub struct HttpODataClient {
    base_url: String,
    auth: AuthConfig,
    http: reqwest::Client,
}

impl HttpODataClient {
    pub fn new(base_url: impl Into<String>, auth: AuthConfig) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            auth,
            http: reqwest::Client::new(),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.auth {
            AuthConfig::None => req,
            AuthConfig::Basic { username, password } => {
                req.basic_auth(username, Some(password.as_str()))
            }
            AuthConfig::Bearer(token) => req.bearer_auth(token),
        }
    }

    pub async fn fetch_metadata_xml(&self) -> Result<String, ClientError> {
        let url = format!("{}/$metadata", self.base_url);
        let resp = self
            .apply_auth(self.http.get(&url).header("Accept", "application/xml"))
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(ClientError::Status {
                status: status.as_u16(),
                body: text,
            });
        }
        Ok(text)
    }

    pub async fn fetch_entity_set(
        &self,
        entity_set: &str,
        query: &ODataQuery,
        type_hints: &BTreeMap<String, EdmType>,
    ) -> Result<Vec<EntityRecord>, ClientError> {
        let url = format!(
            "{}/{}{}",
            self.base_url,
            entity_set,
            query.to_query_string()
        );
        let resp = self
            .apply_auth(self.http.get(&url).header("Accept", "application/json"))
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(ClientError::Status {
                status: status.as_u16(),
                body,
            });
        }

        let json: Value = serde_json::from_str(&body)?;
        let array = json
            .get("value")
            .and_then(Value::as_array)
            .or_else(|| {
                json.get("d")
                    .and_then(|d| d.get("results"))
                    .and_then(Value::as_array)
            })
            .ok_or_else(|| {
                ClientError::Protocol("Expected OData V4 'value' array or V2 'd.results'".into())
            })?;

        Ok(array
            .iter()
            .filter_map(Value::as_object)
            .map(|obj| EntityRecord::from_json_object(obj, type_hints))
            .collect())
    }

    pub async fn invoke_action(
        &self,
        path: &str,
        body: &Value,
        type_hints: &BTreeMap<String, EdmType>,
    ) -> Result<Option<EntityRecord>, ClientError> {
        let trimmed = path.trim_start_matches('/');
        let url = format!("{}/{trimmed}", self.base_url);
        let resp = self
            .apply_auth(
                self.http
                    .post(&url)
                    .header("Accept", "application/json")
                    .json(body),
            )
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(ClientError::Status {
                status: status.as_u16(),
                body: text,
            });
        }
        if text.trim().is_empty() {
            return Ok(None);
        }
        let json: Value = serde_json::from_str(&text)?;
        Ok(json
            .as_object()
            .map(|obj| EntityRecord::from_json_object(obj, type_hints)))
    }
}

/// Seeded in-memory mock service for SAP Fiori App F2358 (`Manage Master Inspection Characteristics`).
/// Enables full offline/sandbox interactive development on both Windows Native and WASM.
#[derive(Debug, Clone)]
pub struct MockInspectionService {
    pub characteristics: Vec<EntityRecord>,
    pub plants: Vec<EntityRecord>,
    pub methods: Vec<EntityRecord>,
    next_etag_seq: u64,
}

impl Default for MockInspectionService {
    fn default() -> Self {
        Self::seeded()
    }
}

impl MockInspectionService {
    pub fn seeded() -> Self {
        let plants = vec![
            make_plant("1010", "Walldorf Manufacturing DE", "DE"),
            make_plant("1710", "Palo Alto Precision US", "US"),
            make_plant("2010", "Shanghai Assembly CN", "CN"),
            make_plant("3010", "Tokyo Metrology JP", "JP"),
        ];

        let methods = vec![
            make_method("M-CALIPER", "Digital Vernier Caliper", "Dimensional"),
            make_method("M-MICROM", "Laser Micrometer Scan", "Optical"),
            make_method(
                "M-CMM-3D",
                "3D Coordinate Measuring Machine",
                "Metrological",
            ),
            make_method("M-VISUAL", "ISO Surface Visual Check", "Qualitative"),
            make_method("M-TENSILE", "Tensile Pull Rig ASTM D638", "Mechanical"),
            make_method("M-HARDNESS", "Rockwell C Indentation", "Mechanical"),
        ];

        let characteristics = vec![
            make_mic(MicSeed {
                plant: "1010",
                id: "DIM-OD01",
                version: "000001",
                text: "Outer Diameter (mm)",
                charc_type: "Quantitative",
                status: "Released",
                criticality: 3,
                quantitative: true,
                required: true,
                unplanned: false,
                target: Some("25.000"),
                lsl: Some("24.950"),
                usl: Some("25.050"),
                uom: Some("MM"),
                decimals: Some(3),
                method: Some("M-MICROM"),
                selected_set: None,
                sampling: Some("SMPL-ISO1"),
                valid_from: "2026-01-15",
                notes: "Measure 3 radial angles at 20 C ambient.",
                etag: "W/\"v1\"",
            }),
            make_mic(MicSeed {
                plant: "1010",
                id: "DIM-WALL",
                version: "000002",
                text: "Wall Thickness Flange",
                charc_type: "Quantitative",
                status: "In Preparation",
                criticality: 2,
                quantitative: true,
                required: true,
                unplanned: false,
                target: Some("4.500"),
                lsl: Some("4.350"),
                usl: Some("4.650"),
                uom: Some("MM"),
                decimals: Some(2),
                method: Some("M-CALIPER"),
                selected_set: None,
                sampling: Some("SMPL-100"),
                valid_from: "2026-04-01",
                notes: "Pending QA lead sign-off for ECO-2026-114.",
                etag: "W/\"v2\"",
            }),
            make_mic(MicSeed {
                plant: "1010",
                id: "VIS-SURF",
                version: "000001",
                text: "Surface Finish & Scratches",
                charc_type: "Qualitative",
                status: "Released",
                criticality: 3,
                quantitative: false,
                required: true,
                unplanned: false,
                target: None,
                lsl: None,
                usl: None,
                uom: None,
                decimals: None,
                method: Some("M-VISUAL"),
                selected_set: Some("DEF-SURF"),
                sampling: Some("SMPL-AQL"),
                valid_from: "2025-11-01",
                notes: "Inspect under 1000 lux daylight booth.",
                etag: "W/\"v1\"",
            }),
            make_mic(MicSeed {
                plant: "1710",
                id: "MECH-TNS",
                version: "000001",
                text: "Ultimate Tensile Strength",
                charc_type: "Quantitative",
                status: "Released",
                criticality: 3,
                quantitative: true,
                required: true,
                unplanned: false,
                target: Some("420.000"),
                lsl: Some("395.000"),
                usl: Some("455.000"),
                uom: Some("MPA"),
                decimals: Some(1),
                method: Some("M-TENSILE"),
                selected_set: None,
                sampling: Some("SMPL-LOT"),
                valid_from: "2026-02-10",
                notes: "Coupon batch specimen per ASTM D638.",
                etag: "W/\"v1\"",
            }),
            make_mic(MicSeed {
                plant: "1710",
                id: "DIM-FLAT",
                version: "000001",
                text: "Housing Flatness Tolerance",
                charc_type: "Quantitative",
                status: "Blocked",
                criticality: 1,
                quantitative: true,
                required: false,
                unplanned: false,
                target: Some("0.020"),
                lsl: Some("0.000"),
                usl: Some("0.045"),
                uom: Some("MM"),
                decimals: Some(3),
                method: Some("M-CMM-3D"),
                selected_set: None,
                sampling: Some("SMPL-SPC"),
                valid_from: "2025-09-01",
                notes: "Blocked pending CMM fixture recalibration.",
                etag: "W/\"v3\"",
            }),
            make_mic(MicSeed {
                plant: "2010",
                id: "MECH-HRC",
                version: "000001",
                text: "Rockwell C Core Hardness",
                charc_type: "Quantitative",
                status: "Released",
                criticality: 3,
                quantitative: true,
                required: true,
                unplanned: false,
                target: Some("58.000"),
                lsl: Some("55.500"),
                usl: Some("61.000"),
                uom: Some("HRC"),
                decimals: Some(1),
                method: Some("M-HARDNESS"),
                selected_set: None,
                sampling: Some("SMPL-ISO1"),
                valid_from: "2026-01-05",
                notes: "3-point indentation average on cross-section.",
                etag: "W/\"v1\"",
            }),
            make_mic(MicSeed {
                plant: "2010",
                id: "VIS-COAT",
                version: "000002",
                text: "Anodized Coating Uniformity",
                charc_type: "Qualitative",
                status: "In Preparation",
                criticality: 2,
                quantitative: false,
                required: false,
                unplanned: false,
                target: None,
                lsl: None,
                usl: None,
                uom: None,
                decimals: None,
                method: Some("M-VISUAL"),
                selected_set: Some("COAT-OK"),
                sampling: Some("SMPL-AQL"),
                valid_from: "2026-05-01",
                notes: "Verify color delta against golden sample GS-2010.",
                etag: "W/\"v2\"",
            }),
            make_mic(MicSeed {
                plant: "3010",
                id: "DIM-BORE",
                version: "000001",
                text: "Precision Spindle Bore",
                charc_type: "Quantitative",
                status: "Released",
                criticality: 3,
                quantitative: true,
                required: true,
                unplanned: false,
                target: Some("12.000"),
                lsl: Some("11.992"),
                usl: Some("12.008"),
                uom: Some("MM"),
                decimals: Some(3),
                method: Some("M-CMM-3D"),
                selected_set: None,
                sampling: Some("SMPL-SPC"),
                valid_from: "2026-03-12",
                notes: "IT5 tolerance grade; temperature stabilized.",
                etag: "W/\"v1\"",
            }),
            make_mic(MicSeed {
                plant: "1710",
                id: "UNPL-VIB",
                version: "000001",
                text: "Ad-Hoc Spindle Vibration Check",
                charc_type: "Quantitative",
                status: "In Preparation",
                criticality: 2,
                quantitative: true,
                required: false,
                unplanned: true,
                target: Some("1.200"),
                lsl: Some("0.000"),
                usl: Some("2.500"),
                uom: Some("MM/S"),
                decimals: Some(2),
                method: Some("M-CMM-3D"),
                selected_set: None,
                sampling: Some("SMPL-100"),
                valid_from: "2026-12-05",
                notes: "Unplanned shop-floor check added during lot inspection.",
                etag: "W/\"v1\"",
            }),
        ];

        Self {
            characteristics,
            plants,
            methods,
            next_etag_seq: 10,
        }
    }

    pub fn query_entity_set(
        &self,
        entity_set: &str,
        filters: &BTreeMap<String, String>,
        search: &str,
    ) -> Vec<EntityRecord> {
        let source = match entity_set {
            "MasterInspCharacteristics" => &self.characteristics,
            "PlantValueHelp" => &self.plants,
            "InspectionMethodHelp" => &self.methods,
            _ => return Vec::new(),
        };

        let search_lower = search.trim().to_ascii_lowercase();
        source
            .iter()
            .filter(|rec| {
                for (prop, filter_val) in filters {
                    let needle = filter_val.trim().to_ascii_lowercase();
                    if needle.is_empty() {
                        continue;
                    }
                    let actual = rec.get_str(prop).to_ascii_lowercase();
                    if !actual.contains(&needle) {
                        return false;
                    }
                }
                if !search_lower.is_empty() {
                    let any_match = rec.values.values().any(|v| {
                        v.display_text()
                            .to_ascii_lowercase()
                            .contains(&search_lower)
                    });
                    if !any_match {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect()
    }

    pub fn update_record(
        &mut self,
        entity_set: &str,
        key_values: &BTreeMap<String, EdmValue>,
        updates: BTreeMap<String, EdmValue>,
    ) -> Result<EntityRecord, String> {
        if entity_set != "MasterInspCharacteristics" {
            return Err(format!("EntitySet '{entity_set}' is read-only"));
        }
        let next_seq = self.next_etag_seq;
        self.next_etag_seq += 1;

        let rec = self
            .characteristics
            .iter_mut()
            .find(|r| keys_match(r, key_values))
            .ok_or_else(|| "Target record not found".to_owned())?;

        for (k, v) in updates {
            rec.values.insert(k, v);
        }
        rec.etag = Some(format!("W/\"v{next_seq}\""));
        Ok(rec.clone())
    }

    pub fn create_characteristic(
        &mut self,
        mut record: EntityRecord,
    ) -> Result<EntityRecord, String> {
        let plant = record.get_str("Plant");
        let id = record.get_str("MasterInspCharacteristic");
        let ver = record.get_str("MasterInspCharcVersion");
        if plant.trim().is_empty() || id.trim().is_empty() || ver.trim().is_empty() {
            return Err(
                "Plant, MasterInspCharacteristic, and MasterInspCharcVersion are required".into(),
            );
        }
        let duplicate = self.characteristics.iter().any(|r| {
            r.get_str("Plant") == plant
                && r.get_str("MasterInspCharacteristic") == id
                && r.get_str("MasterInspCharcVersion") == ver
        });
        if duplicate {
            return Err(format!("Characteristic {plant}/{id}/{ver} already exists"));
        }

        let seq = self.next_etag_seq;
        self.next_etag_seq += 1;
        record.etag = Some(format!("W/\"v{seq}\""));
        self.characteristics.insert(0, record.clone());
        Ok(record)
    }

    pub fn invoke_bound_action(
        &mut self,
        entity_set: &str,
        key_values: &BTreeMap<String, EdmValue>,
        action_short_name: &str,
    ) -> Result<EntityRecord, String> {
        if entity_set != "MasterInspCharacteristics" {
            return Err(format!(
                "No bound actions defined on EntitySet '{entity_set}'"
            ));
        }

        let idx = self
            .characteristics
            .iter()
            .position(|r| keys_match(r, key_values))
            .ok_or_else(|| "Selected characteristic not found".to_owned())?;

        let seq = self.next_etag_seq;
        self.next_etag_seq += 1;

        match action_short_name {
            "ReleaseCharacteristic" => {
                let rec = &mut self.characteristics[idx];
                rec.values.insert(
                    "ReleaseStatus".to_owned(),
                    EdmValue::String("Released".to_owned()),
                );
                rec.values
                    .insert("StatusCriticality".to_owned(), EdmValue::Int(3));
                rec.etag = Some(format!("W/\"v{seq}\""));
                Ok(rec.clone())
            }
            "CreateNewVersion" => {
                let mut cloned = self.characteristics[idx].clone();
                let plant = cloned.get_str("Plant");
                let id = cloned.get_str("MasterInspCharacteristic");
                let max_ver = self
                    .characteristics
                    .iter()
                    .filter(|r| {
                        r.get_str("Plant") == plant && r.get_str("MasterInspCharacteristic") == id
                    })
                    .filter_map(|r| r.get_str("MasterInspCharcVersion").parse::<u32>().ok())
                    .max()
                    .unwrap_or(1);
                let next_ver = format!("{:06}", max_ver + 1);
                cloned.values.insert(
                    "MasterInspCharcVersion".to_owned(),
                    EdmValue::String(next_ver),
                );
                cloned.values.insert(
                    "ReleaseStatus".to_owned(),
                    EdmValue::String("In Preparation".to_owned()),
                );
                cloned
                    .values
                    .insert("StatusCriticality".to_owned(), EdmValue::Int(2));
                cloned.etag = Some(format!("W/\"v{seq}\""));
                self.characteristics.insert(idx + 1, cloned.clone());
                Ok(cloned)
            }
            other => Err(format!("Unknown bound action '{other}'")),
        }
    }
}

fn keys_match(rec: &EntityRecord, keys: &BTreeMap<String, EdmValue>) -> bool {
    !keys.is_empty()
        && keys
            .iter()
            .all(|(k, v)| rec.values.get(k).is_some_and(|rv| rv == v))
}

fn make_plant(plant: &str, name: &str, country: &str) -> EntityRecord {
    let mut values = BTreeMap::new();
    values.insert("Plant".to_owned(), EdmValue::String(plant.to_owned()));
    values.insert("PlantName".to_owned(), EdmValue::String(name.to_owned()));
    values.insert("Country".to_owned(), EdmValue::String(country.to_owned()));
    EntityRecord { values, etag: None }
}

fn make_method(code: &str, text: &str, category: &str) -> EntityRecord {
    let mut values = BTreeMap::new();
    values.insert(
        "InspectionMethod".to_owned(),
        EdmValue::String(code.to_owned()),
    );
    values.insert("MethodText".to_owned(), EdmValue::String(text.to_owned()));
    values.insert(
        "InstrumentCategory".to_owned(),
        EdmValue::String(category.to_owned()),
    );
    EntityRecord { values, etag: None }
}

struct MicSeed<'a> {
    plant: &'a str,
    id: &'a str,
    version: &'a str,
    text: &'a str,
    charc_type: &'a str,
    status: &'a str,
    criticality: i64,
    quantitative: bool,
    required: bool,
    unplanned: bool,
    target: Option<&'a str>,
    lsl: Option<&'a str>,
    usl: Option<&'a str>,
    uom: Option<&'a str>,
    decimals: Option<i64>,
    method: Option<&'a str>,
    selected_set: Option<&'a str>,
    sampling: Option<&'a str>,
    valid_from: &'a str,
    notes: &'a str,
    etag: &'a str,
}

fn make_mic(s: MicSeed<'_>) -> EntityRecord {
    let mut values = BTreeMap::new();
    values.insert("Plant".to_owned(), EdmValue::String(s.plant.to_owned()));
    values.insert(
        "MasterInspCharacteristic".to_owned(),
        EdmValue::String(s.id.to_owned()),
    );
    values.insert(
        "MasterInspCharcVersion".to_owned(),
        EdmValue::String(s.version.to_owned()),
    );
    values.insert(
        "InspCharacteristicText".to_owned(),
        EdmValue::String(s.text.to_owned()),
    );
    values.insert(
        "CharcType".to_owned(),
        EdmValue::String(s.charc_type.to_owned()),
    );
    values.insert(
        "ReleaseStatus".to_owned(),
        EdmValue::String(s.status.to_owned()),
    );
    values.insert("StatusCriticality".to_owned(), EdmValue::Int(s.criticality));
    values.insert("IsQuantitative".to_owned(), EdmValue::Bool(s.quantitative));
    values.insert(
        "IsRequiredCharacteristic".to_owned(),
        EdmValue::Bool(s.required),
    );
    values.insert("IsUnplanned".to_owned(), EdmValue::Bool(s.unplanned));
    values.insert(
        "TargetValue".to_owned(),
        s.target
            .map(|v| EdmValue::Decimal(v.to_owned()))
            .unwrap_or(EdmValue::Null),
    );
    values.insert(
        "LowerSpecificationLimit".to_owned(),
        s.lsl
            .map(|v| EdmValue::Decimal(v.to_owned()))
            .unwrap_or(EdmValue::Null),
    );
    values.insert(
        "UpperSpecificationLimit".to_owned(),
        s.usl
            .map(|v| EdmValue::Decimal(v.to_owned()))
            .unwrap_or(EdmValue::Null),
    );
    values.insert(
        "UnitOfMeasure".to_owned(),
        s.uom
            .map(|v| EdmValue::String(v.to_owned()))
            .unwrap_or(EdmValue::Null),
    );
    values.insert(
        "DecimalPlaces".to_owned(),
        s.decimals.map(EdmValue::Int).unwrap_or(EdmValue::Null),
    );
    values.insert(
        "InspectionMethod".to_owned(),
        s.method
            .map(|v| EdmValue::String(v.to_owned()))
            .unwrap_or(EdmValue::Null),
    );
    values.insert(
        "SelectedSet".to_owned(),
        s.selected_set
            .map(|v| EdmValue::String(v.to_owned()))
            .unwrap_or(EdmValue::Null),
    );
    values.insert(
        "SamplingProcedure".to_owned(),
        s.sampling
            .map(|v| EdmValue::String(v.to_owned()))
            .unwrap_or(EdmValue::Null),
    );
    values.insert(
        "ValidFrom".to_owned(),
        EdmValue::Date(s.valid_from.to_owned()),
    );
    values.insert(
        "InspectorNotes".to_owned(),
        EdmValue::String(s.notes.to_owned()),
    );
    EntityRecord {
        values,
        etag: Some(s.etag.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_odata_query_string_and_key_predicate() {
        let query = ODataQuery {
            select: vec!["Plant".into(), "MasterInspCharacteristic".into()],
            filter: Some("Plant eq '1010'".into()),
            orderby: Some("MasterInspCharacteristic asc".into()),
            top: Some(25),
            skip: Some(0),
            search: None,
        };
        let qs = query.to_query_string();
        assert!(qs.starts_with('?'));
        assert!(qs.contains("$select=Plant%2CMasterInspCharacteristic"));
        assert!(qs.contains("$filter=Plant%20eq%20%271010%27"));
        assert!(qs.contains("$top=25"));

        let svc = MockInspectionService::seeded();
        let keys = vec![
            "Plant".to_owned(),
            "MasterInspCharacteristic".to_owned(),
            "MasterInspCharcVersion".to_owned(),
        ];
        assert_eq!(
            svc.characteristics[0].odata_key_predicate(&keys),
            "(Plant='1010',MasterInspCharacteristic='DIM-OD01',MasterInspCharcVersion='000001')"
        );
    }

    #[test]
    fn parses_edm_inputs() {
        assert_eq!(
            EdmValue::parse_input("25.050", &EdmType::Decimal).unwrap(),
            EdmValue::Decimal("25.050".into())
        );
        assert_eq!(
            EdmValue::parse_input("true", &EdmType::Boolean).unwrap(),
            EdmValue::Bool(true)
        );
        assert_eq!(
            EdmValue::parse_input("2026-06-01", &EdmType::Date).unwrap(),
            EdmValue::Date("2026-06-01".into())
        );
        assert!(EdmValue::parse_input("not-a-date", &EdmType::Date).is_err());
        assert!(EdmValue::parse_input("abc", &EdmType::Int32).is_err());
    }

    #[test]
    fn mock_service_filters_and_executes_bound_actions() {
        let mut svc = MockInspectionService::seeded();
        let mut filters = BTreeMap::new();
        filters.insert("Plant".to_owned(), "1010".to_owned());
        let filtered = svc.query_entity_set("MasterInspCharacteristics", &filters, "");
        assert_eq!(filtered.len(), 3);

        // Pick DIM-WALL (In Preparation) and release it
        let dim_wall = filtered
            .iter()
            .find(|r| r.get_str("MasterInspCharacteristic") == "DIM-WALL")
            .expect("DIM-WALL");
        let keys = vec![
            "Plant".to_owned(),
            "MasterInspCharacteristic".to_owned(),
            "MasterInspCharcVersion".to_owned(),
        ];
        let key_map = dim_wall.extract_keys(&keys);

        let released = svc
            .invoke_bound_action(
                "MasterInspCharacteristics",
                &key_map,
                "ReleaseCharacteristic",
            )
            .expect("release action");
        assert_eq!(released.get_str("ReleaseStatus"), "Released");
        assert_eq!(
            released.values.get("StatusCriticality"),
            Some(&EdmValue::Int(3))
        );

        // Create a new version from DIM-WALL v000002 -> v000003
        let new_ver = svc
            .invoke_bound_action("MasterInspCharacteristics", &key_map, "CreateNewVersion")
            .expect("new version action");
        assert_eq!(new_ver.get_str("MasterInspCharcVersion"), "000003");
        assert_eq!(new_ver.get_str("ReleaseStatus"), "In Preparation");
        assert_eq!(svc.characteristics.len(), 10);
    }
}
