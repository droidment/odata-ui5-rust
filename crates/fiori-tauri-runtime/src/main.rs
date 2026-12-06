#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::PathBuf;

use fiori_pack::PackedAppSpec;
use reqwest::Client;
use serde_json::Value;
use tauri::{Manager, State};

struct RuntimeState {
    spec: PackedAppSpec,
}

#[tauri::command]
fn get_app_spec(state: State<'_, RuntimeState>) -> PackedAppSpec {
    state.spec.clone()
}

fn layout_file_path(app: &tauri::AppHandle, app_id: &str) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("failed to resolve app data dir: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create app data dir: {e}"))?;
    let safe_id: String = app_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    Ok(dir.join(format!("layout_{safe_id}.json")))
}

#[tauri::command]
fn load_layout(app: tauri::AppHandle, app_id: String) -> Result<Option<String>, String> {
    let path = layout_file_path(&app, &app_id)?;
    if !path.is_file() {
        return Ok(None);
    }
    let content = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    Ok(Some(content))
}

#[tauri::command]
fn save_layout(app: tauri::AppHandle, app_id: String, layout_json: String) -> Result<(), String> {
    let path = layout_file_path(&app, &app_id)?;
    fs::write(&path, layout_json).map_err(|e| e.to_string())
}

#[tauri::command]
async fn fetch_odata_rows(
    base_url: String,
    entity_set: String,
    user: String,
    pass: String,
    search: String,
) -> Result<Vec<Value>, String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || !trimmed.starts_with("http") {
        return Err(
            "Configure an http(s) SAP Gateway OData URL or stay in Demo Seed mode.".to_owned(),
        );
    }
    let mut url = format!("{trimmed}/{entity_set}?$top=100&$format=json");
    if !search.trim().is_empty() {
        let encoded = urlencoding::encode(search.trim());
        url.push_str(&format!("&$search={encoded}"));
    }

    let client = Client::new();
    let mut req = client.get(&url).header("Accept", "application/json");
    if !user.trim().is_empty() {
        req = req.basic_auth(user.trim(), Some(pass));
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("HTTP send error: {e}"))?;
    let status = resp.status();
    let json: Value = resp
        .json()
        .await
        .map_err(|e| format!("JSON parse error: {e}"))?;
    if !status.is_success() {
        return Err(format!("OData returned HTTP {status}"));
    }

    let arr = json
        .get("value")
        .and_then(|v| v.as_array())
        .or_else(|| {
            json.get("d")
                .and_then(|d| d.get("results"))
                .and_then(|v| v.as_array())
        })
        .or_else(|| json.get("d").and_then(|v| v.as_array()))
        .ok_or_else(|| {
            "Unexpected OData JSON payload (expected 'value' or 'd.results')".to_owned()
        })?;

    Ok(arr.clone())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn run_odata_action(
    base_url: String,
    entity_set: String,
    key_prop: String,
    key_value: String,
    operation_name: String,
    label: String,
    is_bound: bool,
    user: String,
    pass: String,
) -> Result<String, String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if !trimmed.starts_with("http") {
        return Err("Configure an http(s) SAP Gateway OData URL.".to_owned());
    }
    let escaped_key = urlencoding::encode(&key_value);
    let endpoint = if is_bound {
        format!("{trimmed}/{entity_set}({key_prop}='{escaped_key}')/{operation_name}")
    } else {
        format!("{trimmed}/{operation_name}")
    };

    let client = Client::new();
    let mut req = client
        .post(&endpoint)
        .header("Accept", "application/json")
        .header("X-Requested-With", "XMLHttpRequest")
        .json(&serde_json::json!({}));
    if !user.trim().is_empty() {
        req = req.basic_auth(user.trim(), Some(pass));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Action request error: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Action {operation_name} failed with HTTP {}",
            resp.status()
        ));
    }
    Ok(format!(
        "Executed {label} on {key_value} (HTTP {})",
        resp.status()
    ))
}

fn main() {
    let spec = std::env::current_exe()
        .ok()
        .and_then(|exe| fiori_pack::read_pe_overlay_from_file(&exe).ok().flatten())
        .unwrap_or_else(PackedAppSpec::sample_fallback);
    let window_title = spec.app_title.clone();

    tauri::Builder::default()
        .manage(RuntimeState { spec })
        .setup(move |app| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_title(&window_title);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_app_spec,
            load_layout,
            save_layout,
            fetch_odata_rows,
            run_odata_action
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tauri SAP Fiori runtime");
}
