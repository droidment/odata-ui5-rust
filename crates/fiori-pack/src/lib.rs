use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAGIC: &[u8; 8] = b"FIORIPAK";
pub const WASM_PLACEHOLDER: &str = "<!-- FIORI_APP_PACK_PLACEHOLDER -->";
const MAX_PAYLOAD_LEN: u64 = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum PackError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON codec error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid FIORIPAK format: {0}")]
    InvalidFormat(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum FieldKind {
    String,
    Bool,
    Int32,
    Int64,
    Float64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PackedFieldSpec {
    pub edm_name: String,
    pub label: String,
    pub kind: FieldKind,
    pub is_key: bool,
    pub max_length: Option<u32>,
    pub default_width: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackedActionSpec {
    pub operation_name: String,
    pub label: String,
    pub is_bound: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackedCondition {
    pub field: String,
    pub op: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackedButtonRule {
    pub action_name: String,
    pub always_hidden: bool,
    pub hide_when: Option<PackedCondition>,
    pub disable_when: Option<PackedCondition>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackedDataRule {
    pub name: String,
    pub enabled: bool,
    pub condition: PackedCondition,
    pub target_field: String,
    pub set_value: String,
    pub auto_apply: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PackedAppSpec {
    pub app_id: String,
    pub app_title: String,
    pub odata_version: String,
    pub service_url: String,
    pub entity_set: String,
    pub fields: Vec<PackedFieldSpec>,
    pub actions: Vec<PackedActionSpec>,
    pub initial_columns: Vec<(String, bool, f32)>,
    pub initial_filters: Vec<(String, bool)>,
    pub button_rules: Vec<PackedButtonRule>,
    pub data_rules: Vec<PackedDataRule>,
    pub seed_rows: Vec<BTreeMap<String, serde_json::Value>>,
}

impl PackedAppSpec {
    pub fn sample_fallback() -> Self {
        Self {
            app_id: "sap.fiori.runtime.sample".to_owned(),
            app_title: "SAP Fiori Horizon Runtime Runner".to_owned(),
            odata_version: "V4".to_owned(),
            service_url: "https://sandbox.example.corp/sap/opu/odata4/sap/sample/0001/".to_owned(),
            entity_set: "SampleItems".to_owned(),
            fields: vec![
                PackedFieldSpec {
                    edm_name: "ItemId".to_owned(),
                    label: "Item ID".to_owned(),
                    kind: FieldKind::String,
                    is_key: true,
                    max_length: Some(12),
                    default_width: 130.0,
                },
                PackedFieldSpec {
                    edm_name: "Description".to_owned(),
                    label: "Description".to_owned(),
                    kind: FieldKind::String,
                    is_key: false,
                    max_length: Some(80),
                    default_width: 210.0,
                },
                PackedFieldSpec {
                    edm_name: "Status".to_owned(),
                    label: "Status".to_owned(),
                    kind: FieldKind::String,
                    is_key: false,
                    max_length: Some(20),
                    default_width: 120.0,
                },
            ],
            actions: vec![PackedActionSpec {
                operation_name: "ApproveItem".to_owned(),
                label: "Approve".to_owned(),
                is_bound: true,
            }],
            initial_columns: vec![
                ("ItemId".to_owned(), true, 130.0),
                ("Description".to_owned(), true, 210.0),
                ("Status".to_owned(), true, 120.0),
            ],
            initial_filters: vec![("ItemId".to_owned(), true), ("Status".to_owned(), true)],
            button_rules: Vec::new(),
            data_rules: Vec::new(),
            seed_rows: vec![BTreeMap::from([
                ("ItemId".to_owned(), serde_json::json!("ITEM-1001")),
                (
                    "Description".to_owned(),
                    serde_json::json!("Standalone Fiori Runtime Sample"),
                ),
                ("Status".to_owned(), serde_json::json!("OPEN")),
            ])],
        }
    }
}

pub fn pack_pe_overlay(stub_exe: &[u8], spec: &PackedAppSpec) -> Result<Vec<u8>, PackError> {
    let payload = serde_json::to_vec(spec)?;
    let len_u64 = payload.len() as u64;
    if len_u64 > MAX_PAYLOAD_LEN {
        return Err(PackError::InvalidFormat(
            "serialized app payload exceeds 64 MiB limit".to_owned(),
        ));
    }

    let mut out = Vec::with_capacity(stub_exe.len() + payload.len() + 16);
    out.extend_from_slice(stub_exe);
    out.extend_from_slice(&payload);
    out.extend_from_slice(&len_u64.to_le_bytes());
    out.extend_from_slice(MAGIC);
    Ok(out)
}

pub fn unpack_pe_overlay_from_slice(bytes: &[u8]) -> Result<Option<PackedAppSpec>, PackError> {
    if bytes.len() < 16 {
        return Ok(None);
    }
    let tail_magic = &bytes[bytes.len() - 8..];
    if tail_magic != MAGIC {
        return Ok(None);
    }
    let len_bytes: [u8; 8] = bytes[bytes.len() - 16..bytes.len() - 8]
        .try_into()
        .map_err(|_| PackError::InvalidFormat("corrupt length header".to_owned()))?;
    let payload_len = u64::from_le_bytes(len_bytes);
    if payload_len > MAX_PAYLOAD_LEN || (payload_len as usize) + 16 > bytes.len() {
        return Err(PackError::InvalidFormat(format!(
            "invalid overlay payload length {payload_len}"
        )));
    }
    let start = bytes.len() - 16 - (payload_len as usize);
    let spec: PackedAppSpec = serde_json::from_slice(&bytes[start..bytes.len() - 16])?;
    Ok(Some(spec))
}

pub fn read_pe_overlay_from_file(path: &Path) -> Result<Option<PackedAppSpec>, PackError> {
    let mut file = File::open(path)?;
    let total_len = file.metadata()?.len();
    if total_len < 16 {
        return Ok(None);
    }

    file.seek(SeekFrom::End(-16))?;
    let mut trailer = [0u8; 16];
    file.read_exact(&mut trailer)?;
    if &trailer[8..16] != MAGIC {
        return Ok(None);
    }

    let len_bytes: [u8; 8] = trailer[0..8]
        .try_into()
        .map_err(|_| PackError::InvalidFormat("corrupt trailer".to_owned()))?;
    let payload_len = u64::from_le_bytes(len_bytes);
    if payload_len > MAX_PAYLOAD_LEN || payload_len + 16 > total_len {
        return Err(PackError::InvalidFormat(format!(
            "invalid file overlay payload length {payload_len}"
        )));
    }

    file.seek(SeekFrom::End(-16 - (payload_len as i64)))?;
    let mut buf = vec![0u8; payload_len as usize];
    file.read_exact(&mut buf)?;
    let spec: PackedAppSpec = serde_json::from_slice(&buf)?;
    Ok(Some(spec))
}

pub fn inject_wasm_index_html(
    template_html: &str,
    spec: &PackedAppSpec,
) -> Result<String, PackError> {
    if !template_html.contains(WASM_PLACEHOLDER) {
        return Err(PackError::InvalidFormat(format!(
            "WASM index.html missing placeholder '{WASM_PLACEHOLDER}'"
        )));
    }

    let escaped_title = escape_html(&spec.app_title);
    let raw_json = serde_json::to_string(spec)?;
    // Escape closing script sequences safely while remaining valid JSON.
    let safe_json = raw_json.replace("</", "<\\/");
    let script_tag =
        format!(r#"<script id="fiori-app-pack" type="application/json">{safe_json}</script>"#);

    Ok(template_html
        .replace("{{APP_TITLE}}", &escaped_title)
        .replace(WASM_PLACEHOLDER, &script_tag))
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_pe_overlay_in_memory_and_file() {
        let mut spec = PackedAppSpec::sample_fallback();
        spec.app_title = "PO </script> Test App & More".to_owned();
        let fake_pe = b"MZ\x90\x00FAKE_PE_STUB_CONTENT";
        let packed = pack_pe_overlay(fake_pe, &spec).expect("pack");

        assert!(packed.ends_with(MAGIC));
        let unpacked = unpack_pe_overlay_from_slice(&packed)
            .expect("unpack")
            .expect("some spec");
        assert_eq!(unpacked.app_title, spec.app_title);
        assert_eq!(unpacked.entity_set, "SampleItems");

        let tmp = std::env::temp_dir().join("fiori_pack_roundtrip_test.exe");
        std::fs::write(&tmp, &packed).expect("write");
        let from_file = read_pe_overlay_from_file(&tmp)
            .expect("read file")
            .expect("some file spec");
        assert_eq!(from_file, spec);
        let _ = std::fs::remove_file(&tmp);

        // Plain EXE without overlay returns None cleanly.
        assert!(
            unpack_pe_overlay_from_slice(fake_pe)
                .expect("no error")
                .is_none()
        );
    }

    #[test]
    fn injects_wasm_html_safely() {
        let mut spec = PackedAppSpec::sample_fallback();
        spec.app_title = "Orders </script> <Live>".to_owned();
        let tpl = "<html><head><title>{{APP_TITLE}}</title><!-- FIORI_APP_PACK_PLACEHOLDER --></head><body></body></html>";
        let rendered = inject_wasm_index_html(tpl, &spec).expect("inject");
        assert!(rendered.contains("Orders &lt;/script&gt; &lt;Live&gt;"));
        assert!(!rendered.contains("Orders </script>"));
        assert!(rendered.contains(r#"<script id="fiori-app-pack" type="application/json">"#));
        assert!(rendered.contains(r#"<\/script>"#));
    }
}
