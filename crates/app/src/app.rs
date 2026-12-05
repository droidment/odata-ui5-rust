use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Stroke, Vec2,
};
use egui_extras::{Column, TableBuilder};
use odata_client::{
    AuthConfig, EdmValue, EntityRecord, HttpODataClient, MockInspectionService, ODataQuery,
};
use odata_csdl::{CsdlDocument, EdmType};
use odata_ui_ir::{AppBlueprint, EntityAppSpec, FieldSpec, ValueHelpSpec, compile_blueprint};

use crate::theme::{self, HorizonPalette};

pub const DEFAULT_METADATA_XML: &str =
    include_str!("../../../assets/metadata/inspection_characteristics_metadata.xml");

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveView {
    ListReport,
    ObjectPage(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BackendMode {
    MockF2358,
    LiveOData { base_url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ValueHelpTarget {
    Filter(String),
    EditField(String),
    CreateField(String),
}

#[derive(Debug, Clone)]
struct ValueHelpModalState {
    spec: ValueHelpSpec,
    target: ValueHelpTarget,
    search: String,
    rows: Vec<EntityRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthKind {
    None,
    Basic,
    Bearer,
}

#[derive(Debug, Clone)]
struct ConnectDialogState {
    open: bool,
    base_url: String,
    auth_kind: AuthKind,
    username: String,
    password: String,
    bearer_token: String,
}

impl Default for ConnectDialogState {
    fn default() -> Self {
        Self {
            open: false,
            base_url: "https://example.sap.corp/sap/opu/odata4/sap/ui_masterinspcharc/srvd/sap/ui_masterinspcharc/0001"
                .to_owned(),
            auth_kind: AuthKind::None,
            username: String::new(),
            password: String::new(),
            bearer_token: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct CreateDialogState {
    open: bool,
    is_unplanned_preset: bool,
    fields: BTreeMap<String, String>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
struct StatusBanner {
    text: String,
    is_error: bool,
}

enum AsyncResponse {
    LiveMetadataLoaded {
        base_url: String,
        auth: AuthConfig,
        xml: String,
        csdl: Box<CsdlDocument>,
        blueprint: Box<AppBlueprint>,
        entity_set: String,
        rows: Vec<EntityRecord>,
    },
    LiveRowsLoaded {
        entity_set: String,
        rows: Vec<EntityRecord>,
    },
    LiveActionCompleted {
        message: String,
        updated: Option<EntityRecord>,
    },
    Error(String),
}

/// Main SAP Fiori Horizon application rendering List Reports and Object Pages dynamically
/// from OData CSDL + `UI.*`/`Common.*` annotations on Windows/Desktop Native and WASM.
pub struct FioriApp {
    raw_metadata_xml: String,
    csdl: CsdlDocument,
    blueprint: AppBlueprint,
    active_entity_set: String,
    backend: BackendMode,
    http_client: Option<HttpODataClient>,
    mock_service: MockInspectionService,

    rows: Vec<EntityRecord>,
    selected_row: Option<usize>,
    active_view: ActiveView,

    filters: BTreeMap<String, String>,
    search_query: String,

    editing: bool,
    edit_buffers: BTreeMap<String, String>,

    show_blueprint_inspector: bool,
    whats_new_open: bool,
    unplanned_seq: u32,
    value_help_modal: Option<ValueHelpModalState>,
    create_dialog: CreateDialogState,
    connect_dialog: ConnectDialogState,

    status_banner: Option<StatusBanner>,
    pending_requests: usize,
    async_tx: Sender<AsyncResponse>,
    async_rx: Receiver<AsyncResponse>,

    #[cfg(not(target_arch = "wasm32"))]
    tokio_rt: Option<tokio::runtime::Runtime>,
}

impl FioriApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx
            .set_visuals_of(egui::Theme::Light, theme::horizon_light_visuals());
        cc.egui_ctx
            .set_visuals_of(egui::Theme::Dark, theme::horizon_dark_visuals());
        cc.egui_ctx.set_theme(egui::Theme::Light);

        Self::new_headless()
    }

    /// Creates an initialized [`FioriApp`] from the embedded F2358 `$metadata` without requiring
    /// a windowing context (also used in headless unit/integration tests).
    pub fn new_headless() -> Self {
        let csdl = CsdlDocument::parse_edmx(DEFAULT_METADATA_XML)
            .expect("embedded F2358 metadata is valid");
        let blueprint = compile_blueprint(&csdl);
        let active_entity_set = blueprint
            .entity("MasterInspCharacteristics")
            .map(|e| e.entity_set.clone())
            .or_else(|| blueprint.entities.first().map(|e| e.entity_set.clone()))
            .unwrap_or_default();

        let mock_service = MockInspectionService::seeded();
        let rows = mock_service.query_entity_set(&active_entity_set, &BTreeMap::new(), "");
        let (async_tx, async_rx) = mpsc::channel();

        Self {
            raw_metadata_xml: DEFAULT_METADATA_XML.to_owned(),
            csdl,
            blueprint,
            active_entity_set,
            backend: BackendMode::MockF2358,
            http_client: None,
            mock_service,
            rows,
            selected_row: Some(0),
            active_view: ActiveView::ListReport,
            filters: BTreeMap::new(),
            search_query: String::new(),
            editing: false,
            edit_buffers: BTreeMap::new(),
            show_blueprint_inspector: false,
            whats_new_open: false,
            unplanned_seq: 1,
            value_help_modal: None,
            create_dialog: CreateDialogState::default(),
            connect_dialog: ConnectDialogState::default(),
            status_banner: Some(StatusBanner {
                text: "Loaded SAP Fiori F2358 (Master Inspection Characteristics) from embedded CSDL + UI annotations."
                    .to_owned(),
                is_error: false,
            }),
            pending_requests: 0,
            async_tx,
            async_rx,
            #[cfg(not(target_arch = "wasm32"))]
            tokio_rt: tokio::runtime::Runtime::new().ok(),
        }
    }

    pub fn active_spec(&self) -> Option<&EntityAppSpec> {
        self.blueprint.entity(&self.active_entity_set)
    }

    pub fn rows(&self) -> &[EntityRecord] {
        &self.rows
    }

    pub fn apply_filters(&mut self, ctx: Option<&egui::Context>) {
        let started = web_time::Instant::now();
        match &self.backend {
            BackendMode::MockF2358 => {
                self.rows = self.mock_service.query_entity_set(
                    &self.active_entity_set,
                    &self.filters,
                    &self.search_query,
                );
                if self.rows.is_empty() {
                    self.selected_row = None;
                } else if self.selected_row.is_none_or(|i| i >= self.rows.len()) {
                    self.selected_row = Some(0);
                }
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                self.status_banner = Some(StatusBanner {
                    text: format!(
                        "Loaded {} {} row(s) in {elapsed_ms:.2} ms.",
                        self.rows.len(),
                        self.active_entity_set
                    ),
                    is_error: false,
                });
            }
            BackendMode::LiveOData { .. } => {
                self.trigger_live_query(ctx);
            }
        }
    }

    pub fn clear_filters(&mut self, ctx: Option<&egui::Context>) {
        self.filters.clear();
        self.search_query.clear();
        self.apply_filters(ctx);
    }

    pub fn open_object_page(&mut self, index: usize) {
        if index < self.rows.len() {
            self.selected_row = Some(index);
            self.active_view = ActiveView::ObjectPage(index);
            self.editing = false;
            self.edit_buffers.clear();
        }
    }

    pub fn back_to_list(&mut self) {
        self.active_view = ActiveView::ListReport;
        self.editing = false;
        self.edit_buffers.clear();
    }

    pub fn start_editing(&mut self, index: usize) {
        if let (Some(spec), Some(record)) = (self.active_spec(), self.rows.get(index)) {
            let mut buffers = BTreeMap::new();
            for field in &spec.all_fields {
                buffers.insert(field.property.clone(), record.get_str(&field.property));
            }
            self.edit_buffers = buffers;
            self.editing = true;
        }
    }

    pub fn save_editing(&mut self, index: usize) -> Result<(), String> {
        let Some(spec) = self.active_spec().cloned() else {
            return Err("No active entity specification".to_owned());
        };
        let Some(existing) = self.rows.get(index).cloned() else {
            return Err("Selected row no longer exists".to_owned());
        };

        let mut updates = BTreeMap::new();
        for field in &spec.all_fields {
            if field.is_key {
                continue;
            }
            let raw = self
                .edit_buffers
                .get(&field.property)
                .map(String::as_str)
                .unwrap_or_default();
            let parsed = EdmValue::parse_input(raw, &field.edm_type)
                .map_err(|err| format!("{}: {err}", field.label))?;
            if !field.nullable && matches!(parsed, EdmValue::Null) {
                return Err(format!("{} cannot be empty", field.label));
            }
            updates.insert(field.property.clone(), parsed);
        }

        // Sync CharcType & IsQuantitative convenience consistency in mock mode.
        if let Some(EdmValue::Bool(is_quant)) = updates.get("IsQuantitative") {
            let text = if *is_quant {
                "Quantitative"
            } else {
                "Qualitative"
            };
            updates.insert("CharcType".to_owned(), EdmValue::String(text.to_owned()));
        }

        match &self.backend {
            BackendMode::MockF2358 => {
                let keys = existing.extract_keys(&spec.keys);
                let updated = self
                    .mock_service
                    .update_record(&spec.entity_set, &keys, updates)?;
                self.rows[index] = updated;
                self.editing = false;
                self.edit_buffers.clear();
                self.status_banner = Some(StatusBanner {
                    text: "Saved changes and updated ETag.".to_owned(),
                    is_error: false,
                });
                Ok(())
            }
            BackendMode::LiveOData { .. } => Err(
                "PATCH updates to live OData endpoints are read-only in this preview scaffold."
                    .to_owned(),
            ),
        }
    }

    pub fn invoke_bound_action(
        &mut self,
        index: usize,
        action_short_name: &str,
        ctx: Option<&egui::Context>,
    ) {
        let Some(spec) = self.active_spec().cloned() else {
            return;
        };
        let Some(record) = self.rows.get(index).cloned() else {
            self.status_banner = Some(StatusBanner {
                text: "Select a row before invoking an action.".to_owned(),
                is_error: true,
            });
            return;
        };

        let key_map = record.extract_keys(&spec.keys);

        match &self.backend {
            BackendMode::MockF2358 => {
                match self.mock_service.invoke_bound_action(
                    &spec.entity_set,
                    &key_map,
                    action_short_name,
                ) {
                    Ok(result_rec) => {
                        self.apply_filters(None);
                        if action_short_name == "CreateNewVersion" {
                            let new_key = result_rec.extract_keys(&spec.keys);
                            if let Some(new_idx) = self
                                .rows
                                .iter()
                                .position(|r| r.extract_keys(&spec.keys) == new_key)
                            {
                                self.selected_row = Some(new_idx);
                                if matches!(self.active_view, ActiveView::ObjectPage(_)) {
                                    self.active_view = ActiveView::ObjectPage(new_idx);
                                }
                            }
                        }
                        self.status_banner = Some(StatusBanner {
                            text: format!(
                                "Executed {action_short_name} on {} ({}).",
                                result_rec.get_str("MasterInspCharacteristic"),
                                result_rec.get_str("MasterInspCharcVersion")
                            ),
                            is_error: false,
                        });
                    }
                    Err(err) => {
                        self.status_banner = Some(StatusBanner {
                            text: err,
                            is_error: true,
                        });
                    }
                }
            }
            BackendMode::LiveOData { .. } => {
                let Some(client) = self.http_client.clone() else {
                    return;
                };
                let full_action = spec
                    .list
                    .actions
                    .iter()
                    .find(|a| a.short_name == action_short_name)
                    .map(|a| a.action.clone())
                    .unwrap_or_else(|| action_short_name.to_owned());
                let path = format!(
                    "{}{}/{}",
                    spec.entity_set,
                    record.odata_key_predicate(&spec.keys),
                    full_action
                );
                let hints = type_hints_for(&spec);
                let tx = self.async_tx.clone();
                let ctx_clone = ctx.cloned();
                let short = action_short_name.to_owned();
                self.pending_requests += 1;
                self.spawn_async(async move {
                    let msg = match client
                        .invoke_action(&path, &serde_json::json!({}), &hints)
                        .await
                    {
                        Ok(updated) => AsyncResponse::LiveActionCompleted {
                            message: format!("Executed {short} on live OData service."),
                            updated,
                        },
                        Err(err) => AsyncResponse::Error(format!("Action {short} failed: {err}")),
                    };
                    let _ = tx.send(msg);
                    if let Some(c) = ctx_clone {
                        c.request_repaint();
                    }
                });
            }
        }
    }

    fn poll_async_responses(&mut self) {
        while let Ok(msg) = self.async_rx.try_recv() {
            self.pending_requests = self.pending_requests.saturating_sub(1);
            match msg {
                AsyncResponse::LiveMetadataLoaded {
                    base_url,
                    auth,
                    xml,
                    csdl,
                    blueprint,
                    entity_set,
                    rows,
                } => {
                    self.raw_metadata_xml = xml;
                    self.csdl = *csdl;
                    self.blueprint = *blueprint;
                    self.active_entity_set = entity_set.clone();
                    self.backend = BackendMode::LiveOData {
                        base_url: base_url.clone(),
                    };
                    self.http_client = Some(HttpODataClient::new(base_url.clone(), auth));
                    self.rows = rows;
                    self.selected_row = if self.rows.is_empty() { None } else { Some(0) };
                    self.active_view = ActiveView::ListReport;
                    self.filters.clear();
                    self.search_query.clear();
                    self.editing = false;
                    self.connect_dialog.open = false;
                    self.status_banner = Some(StatusBanner {
                        text: format!(
                            "Connected to live OData service ({entity_set}, {} rows).",
                            self.rows.len()
                        ),
                        is_error: false,
                    });
                }
                AsyncResponse::LiveRowsLoaded { entity_set, rows } => {
                    if entity_set == self.active_entity_set {
                        self.rows = rows;
                        self.selected_row = if self.rows.is_empty() { None } else { Some(0) };
                        self.status_banner = Some(StatusBanner {
                            text: format!("Loaded {} rows from live OData.", self.rows.len()),
                            is_error: false,
                        });
                    }
                }
                AsyncResponse::LiveActionCompleted { message, updated } => {
                    if let (Some(updated_rec), Some(idx)) = (updated, self.selected_row)
                        && idx < self.rows.len()
                    {
                        self.rows[idx] = updated_rec;
                    }
                    self.status_banner = Some(StatusBanner {
                        text: message,
                        is_error: false,
                    });
                }
                AsyncResponse::Error(err) => {
                    self.status_banner = Some(StatusBanner {
                        text: err,
                        is_error: true,
                    });
                }
            }
        }
    }

    fn trigger_live_query(&mut self, ctx: Option<&egui::Context>) {
        let Some(client) = self.http_client.clone() else {
            return;
        };
        let Some(spec) = self.active_spec().cloned() else {
            return;
        };

        let mut filter_clauses = Vec::new();
        for (prop, val) in &self.filters {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                continue;
            }
            let escaped = trimmed.replace('\'', "''");
            filter_clauses.push(format!("contains({prop},'{escaped}')"));
        }

        let query = ODataQuery {
            filter: if filter_clauses.is_empty() {
                None
            } else {
                Some(filter_clauses.join(" and "))
            },
            search: if self.search_query.trim().is_empty() {
                None
            } else {
                Some(self.search_query.trim().to_owned())
            },
            top: Some(100),
            ..Default::default()
        };

        let hints = type_hints_for(&spec);
        let entity_set = spec.entity_set.clone();
        let tx = self.async_tx.clone();
        let ctx_clone = ctx.cloned();
        self.pending_requests += 1;

        self.spawn_async(async move {
            let msg = match client.fetch_entity_set(&entity_set, &query, &hints).await {
                Ok(rows) => AsyncResponse::LiveRowsLoaded { entity_set, rows },
                Err(err) => AsyncResponse::Error(format!("OData query failed: {err}")),
            };
            let _ = tx.send(msg);
            if let Some(c) = ctx_clone {
                c.request_repaint();
            }
        });
    }

    fn connect_to_live_odata(&mut self, ctx: &egui::Context) {
        let base_url = self
            .connect_dialog
            .base_url
            .trim()
            .trim_end_matches('/')
            .to_owned();
        if base_url.is_empty() {
            self.status_banner = Some(StatusBanner {
                text: "Enter an OData service root URL.".to_owned(),
                is_error: true,
            });
            return;
        }
        let auth = match self.connect_dialog.auth_kind {
            AuthKind::None => AuthConfig::None,
            AuthKind::Basic => AuthConfig::Basic {
                username: self.connect_dialog.username.clone(),
                password: self.connect_dialog.password.clone(),
            },
            AuthKind::Bearer => AuthConfig::Bearer(self.connect_dialog.bearer_token.clone()),
        };

        let client = HttpODataClient::new(base_url.clone(), auth.clone());
        let tx = self.async_tx.clone();
        let ctx_clone = ctx.clone();
        self.pending_requests += 1;

        self.spawn_async(async move {
            let outcome = async {
                let xml = client
                    .fetch_metadata_xml()
                    .await
                    .map_err(|e| format!("Failed to fetch $metadata: {e}"))?;
                let csdl = CsdlDocument::parse_edmx(&xml)
                    .map_err(|e| format!("Failed to parse CSDL XML: {e}"))?;
                let blueprint = compile_blueprint(&csdl);
                let first = blueprint
                    .entities
                    .first()
                    .cloned()
                    .ok_or_else(|| "No EntitySets found in $metadata".to_owned())?;
                let hints = type_hints_for(&first);
                let rows = client
                    .fetch_entity_set(
                        &first.entity_set,
                        &ODataQuery {
                            top: Some(100),
                            ..Default::default()
                        },
                        &hints,
                    )
                    .await
                    .map_err(|e| format!("Fetched $metadata, but EntitySet query failed: {e}"))?;
                Ok::<_, String>((xml, csdl, blueprint, first.entity_set, rows))
            }
            .await;

            let msg = match outcome {
                Ok((xml, csdl, blueprint, entity_set, rows)) => AsyncResponse::LiveMetadataLoaded {
                    base_url,
                    auth,
                    xml,
                    csdl: Box::new(csdl),
                    blueprint: Box::new(blueprint),
                    entity_set,
                    rows,
                },
                Err(err) => AsyncResponse::Error(err),
            };
            let _ = tx.send(msg);
            ctx_clone.request_repaint();
        });
    }

    fn switch_to_mock_service(&mut self) {
        let csdl = CsdlDocument::parse_edmx(DEFAULT_METADATA_XML)
            .expect("embedded F2358 metadata is valid");
        let blueprint = compile_blueprint(&csdl);
        let active_entity_set = blueprint
            .entity("MasterInspCharacteristics")
            .map(|e| e.entity_set.clone())
            .unwrap_or_default();

        self.raw_metadata_xml = DEFAULT_METADATA_XML.to_owned();
        self.csdl = csdl;
        self.blueprint = blueprint;
        self.active_entity_set = active_entity_set;
        self.backend = BackendMode::MockF2358;
        self.http_client = None;
        self.filters.clear();
        self.search_query.clear();
        self.active_view = ActiveView::ListReport;
        self.editing = false;
        self.connect_dialog.open = false;
        self.apply_filters(None);
        self.status_banner = Some(StatusBanner {
            text: "Switched to seeded offline Mock F2358 Inspection Service.".to_owned(),
            is_error: false,
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn spawn_async<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        if let Some(rt) = &self.tokio_rt {
            rt.spawn(fut);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn spawn_async<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + 'static,
    {
        wasm_bindgen_futures::spawn_local(fut);
    }

    fn open_value_help(&mut self, vh: &ValueHelpSpec, target: ValueHelpTarget) {
        let rows = match &self.backend {
            BackendMode::MockF2358 => {
                self.mock_service
                    .query_entity_set(&vh.collection_path, &BTreeMap::new(), "")
            }
            BackendMode::LiveOData { .. } => Vec::new(),
        };
        self.value_help_modal = Some(ValueHelpModalState {
            spec: vh.clone(),
            target,
            search: String::new(),
            rows,
        });
    }

    fn open_create_dialog(&mut self, unplanned: bool) {
        let mut fields = BTreeMap::new();
        let unplanned_code = format!("UNPL-{:03}", self.unplanned_seq);
        if let Some(spec) = self.active_spec() {
            for field in &spec.all_fields {
                let default_val = match field.property.as_str() {
                    "Plant" => "1010",
                    "MasterInspCharacteristic" if unplanned => unplanned_code.as_str(),
                    "MasterInspCharcVersion" => "000001",
                    "CharcType" => "Quantitative",
                    "ReleaseStatus" => "In Preparation",
                    "StatusCriticality" => "2",
                    "IsQuantitative" => "true",
                    "IsRequiredCharacteristic" => {
                        if unplanned {
                            "false"
                        } else {
                            "true"
                        }
                    }
                    "IsUnplanned" => {
                        if unplanned {
                            "true"
                        } else {
                            "false"
                        }
                    }
                    "UnitOfMeasure" => "MM",
                    "DecimalPlaces" => "2",
                    "ValidFrom" => "2026-12-05",
                    "InspectorNotes" if unplanned => "Unplanned ad-hoc inspection characteristic",
                    _ => "",
                };
                fields.insert(field.property.clone(), default_val.to_owned());
            }
        }
        self.create_dialog = CreateDialogState {
            open: true,
            is_unplanned_preset: unplanned,
            fields,
            error: None,
        };
    }

    fn render_shell_bar(&mut self, ui: &mut egui::Ui, p: &HorizonPalette) {
        egui::Panel::top("fiori_shell_bar")
            .frame(
                Frame::new()
                    .fill(p.shell_bg)
                    .inner_margin(Margin::symmetric(16, 10))
                    .stroke(Stroke::new(1.0, p.card_border)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    Frame::new()
                        .fill(p.accent)
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("SAP Fiori")
                                    .strong()
                                    .color(Color32::WHITE)
                                    .size(13.0),
                            );
                        });

                    let app_title = self
                        .active_spec()
                        .map(|s| s.type_name_plural.as_str())
                        .unwrap_or("OData Explorer");
                    ui.label(
                        RichText::new(app_title)
                            .strong()
                            .size(16.0)
                            .color(p.shell_fg),
                    );

                    if self.blueprint.entities.len() > 1 {
                        egui::ComboBox::from_id_salt("entity_set_selector")
                            .selected_text(&self.active_entity_set)
                            .show_ui(ui, |ui| {
                                let names: Vec<String> = self
                                    .blueprint
                                    .entities
                                    .iter()
                                    .map(|e| e.entity_set.clone())
                                    .collect();
                                for name in names {
                                    if ui
                                        .selectable_value(
                                            &mut self.active_entity_set,
                                            name.clone(),
                                            &name,
                                        )
                                        .changed()
                                    {
                                        self.active_view = ActiveView::ListReport;
                                        self.filters.clear();
                                        self.search_query.clear();
                                        self.apply_filters(Some(ui.ctx()));
                                    }
                                }
                            });
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::widgets::global_theme_preference_buttons(ui);

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("✨ What's New")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(p.accent),
                            )
                            .on_hover_text(
                                "See everything implemented for Inspection Characteristics",
                            )
                            .clicked()
                        {
                            self.whats_new_open = !self.whats_new_open;
                        }

                        let inspector_label = if self.show_blueprint_inspector {
                            "Hide IR / CSDL"
                        } else {
                            "Inspect IR / CSDL"
                        };
                        if ui.button(inspector_label).clicked() {
                            self.show_blueprint_inspector = !self.show_blueprint_inspector;
                        }

                        if ui.button("Connect OData…").clicked() {
                            self.connect_dialog.open = true;
                        }

                        let (badge_text, badge_fg, badge_bg) = match &self.backend {
                            BackendMode::MockF2358 => ("Mock F2358", p.positive_fg, p.positive_bg),
                            BackendMode::LiveOData { .. } => {
                                ("Live OData", p.warning_fg, p.warning_bg)
                            }
                        };
                        Frame::new()
                            .fill(badge_bg)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(badge_text).small().strong().color(badge_fg),
                                );
                            });

                        if self.pending_requests > 0 {
                            ui.spinner();
                        }
                    });
                });
            });
    }

    fn render_status_footer(&mut self, ui: &mut egui::Ui, p: &HorizonPalette) {
        egui::Panel::bottom("fiori_status_footer")
            .frame(
                Frame::new()
                    .fill(p.shell_bg)
                    .inner_margin(Margin::symmetric(16, 6))
                    .stroke(Stroke::new(1.0, p.card_border)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(banner) = &self.status_banner {
                        let color = if banner.is_error {
                            p.negative_fg
                        } else {
                            p.muted_text
                        };
                        ui.label(RichText::new(&banner.text).small().color(color));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let target_label = if cfg!(target_arch = "wasm32") {
                            "Runtime: WebAssembly (egui/wgpu)"
                        } else if cfg!(target_os = "windows") {
                            "Runtime: Windows Native"
                        } else {
                            "Runtime: Desktop Native"
                        };
                        ui.label(RichText::new(target_label).small().color(p.muted_text));
                    });
                });
            });
    }

    fn render_blueprint_inspector(&mut self, ui: &mut egui::Ui, p: &HorizonPalette) {
        if !self.show_blueprint_inspector {
            return;
        }
        egui::Panel::right("csdl_blueprint_inspector")
            .default_size(360.0)
            .min_size(280.0)
            .frame(
                Frame::new()
                    .fill(p.card_bg)
                    .inner_margin(Margin::same(12))
                    .stroke(Stroke::new(1.0, p.card_border)),
            )
            .show(ui, |ui| {
                ui.heading("Compiled UI Blueprint (IR)");
                ui.add_space(4.0);
                if let Some(spec) = self.active_spec() {
                    ui.label(
                        RichText::new(format!("EntityType: {}", spec.entity_type))
                            .small()
                            .color(p.muted_text),
                    );
                    ui.label(
                        RichText::new(format!("Keys: {}", spec.keys.join(", ")))
                            .small()
                            .color(p.muted_text),
                    );
                    ui.separator();
                    ui.label(format!(
                        "• SelectionFields: {}",
                        spec.list.selection_fields.len()
                    ));
                    ui.label(format!("• LineItem Columns: {}", spec.list.columns.len()));
                    ui.label(format!("• Object Facets: {}", spec.object.facets.len()));
                    ui.label(format!("• Bound Actions: {}", spec.object.actions.len()));
                    let vh_count = spec
                        .all_fields
                        .iter()
                        .filter(|f| f.value_help.is_some())
                        .count();
                    ui.label(format!("• Value Helps (Common.ValueList): {vh_count}"));
                }
                ui.separator();
                ui.label(RichText::new("Raw EDMX / CSDL $metadata").strong());
                ScrollArea::vertical()
                    .id_salt("csdl_raw_scroll")
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.raw_metadata_xml.as_str())
                                .code_editor()
                                .desired_width(f32::INFINITY),
                        );
                    });
            });
    }

    fn render_list_report(
        &mut self,
        ui: &mut egui::Ui,
        spec: &EntityAppSpec,
        p: &HorizonPalette,
        dark_mode: bool,
    ) {
        // Dynamic Filter Bar
        Frame::new()
            .fill(p.card_bg)
            .stroke(Stroke::new(1.0, p.card_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(12.0, 8.0);

                    ui.vertical(|ui| {
                        ui.label(RichText::new("Search").small().color(p.muted_text));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.search_query)
                                .hint_text("Search all fields…")
                                .desired_width(180.0),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            self.apply_filters(Some(ui.ctx()));
                        }
                    });

                    for field in &spec.list.selection_fields {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&field.label).small().color(p.muted_text));
                            ui.horizontal(|ui| {
                                let val = self.filters.entry(field.property.clone()).or_default();
                                let resp = ui.add(
                                    egui::TextEdit::singleline(val)
                                        .hint_text(format!("Filter {}…", field.label))
                                        .desired_width(130.0),
                                );
                                if resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    self.apply_filters(Some(ui.ctx()));
                                }
                                if let Some(vh) = &field.value_help
                                    && ui
                                        .small_button("…")
                                        .on_hover_text(format!("Select {}", vh.label))
                                        .clicked()
                                {
                                    self.open_value_help(
                                        vh,
                                        ValueHelpTarget::Filter(field.property.clone()),
                                    );
                                }
                            });
                        });
                    }

                    ui.vertical(|ui| {
                        ui.label(RichText::new(" ").small());
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Go").strong().color(Color32::WHITE),
                                    )
                                    .fill(p.accent),
                                )
                                .clicked()
                            {
                                self.apply_filters(Some(ui.ctx()));
                            }
                            if ui.button("Clear").clicked() {
                                self.clear_filters(Some(ui.ctx()));
                            }
                        });
                    });
                });
            });

        ui.add_space(10.0);

        // Action Toolbar + Virtualized Table Card
        Frame::new()
            .fill(p.card_bg)
            .stroke(Stroke::new(1.0, p.card_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("{} ({})", spec.type_name_plural, self.rows.len()))
                            .strong()
                            .size(15.0),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(sel_idx) = self.selected_row
                            && ui.button("Open Object Page →").clicked()
                        {
                            self.open_object_page(sel_idx);
                        }

                        if matches!(self.backend, BackendMode::MockF2358)
                            && spec.entity_set == "MasterInspCharacteristics"
                        {
                            if ui.button("+ Create").clicked() {
                                self.open_create_dialog(false);
                            }
                            if ui
                                .button("+ Unplanned")
                                .on_hover_text("Add an ad-hoc Unplanned Inspection Characteristic")
                                .clicked()
                            {
                                self.open_create_dialog(true);
                            }
                        }

                        for action in spec.list.actions.iter().rev() {
                            let enabled = !action.is_bound || self.selected_row.is_some();
                            if ui
                                .add_enabled(enabled, egui::Button::new(&action.label))
                                .clicked()
                                && let Some(idx) = self.selected_row
                            {
                                self.invoke_bound_action(idx, &action.short_name, Some(ui.ctx()));
                            }
                        }
                    });
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                let avail_height = (ui.available_height() - 8.0).max(240.0);
                let mut builder = TableBuilder::new(ui)
                    .id_salt(("fiori_line_item_table", &spec.entity_set))
                    .striped(true)
                    .resizable(true)
                    .sense(egui::Sense::click())
                    .min_scrolled_height(avail_height)
                    .max_scroll_height(avail_height)
                    .cell_layout(Layout::left_to_right(Align::Center));

                for col in &spec.list.columns {
                    let initial_w = match col.property.as_str() {
                        "InspCharacteristicText" => 210.0,
                        "ReleaseStatus" => 130.0,
                        "CharcType" | "InspectionMethod" => 110.0,
                        "IsUnplanned" => 84.0,
                        "Plant" | "MasterInspCharcVersion" | "UnitOfMeasure" => 72.0,
                        _ => 98.0,
                    };
                    builder = builder.column(Column::initial(initial_w).at_least(56.0).clip(true));
                }

                let mut row_to_select = None;
                let mut row_to_open = None;

                builder
                    .header(26.0, |mut header| {
                        for col in &spec.list.columns {
                            header.col(|ui| {
                                ui.label(RichText::new(&col.label).strong().small());
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(30.0, self.rows.len(), |mut row| {
                            let row_idx = row.index();
                            let record = &self.rows[row_idx];
                            let is_selected = self.selected_row == Some(row_idx);
                            row.set_selected(is_selected);

                            for col in &spec.list.columns {
                                row.col(|ui| {
                                    let val_text = record.get_str(&col.property);
                                    if let Some(crit_prop) = &col.criticality_path {
                                        let crit =
                                            record.values.get(crit_prop).and_then(EdmValue::as_i64);
                                        let (fg, bg) = theme::criticality_colors(crit, dark_mode);
                                        Frame::new()
                                            .fill(bg)
                                            .corner_radius(CornerRadius::same(10))
                                            .inner_margin(Margin::symmetric(8, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(val_text)
                                                        .small()
                                                        .strong()
                                                        .color(fg),
                                                );
                                            });
                                    } else if col.property == "IsUnplanned" {
                                        let unplanned = record
                                            .values
                                            .get("IsUnplanned")
                                            .and_then(EdmValue::as_bool)
                                            .unwrap_or(false);
                                        if unplanned {
                                            Frame::new()
                                                .fill(p.warning_bg)
                                                .corner_radius(CornerRadius::same(10))
                                                .inner_margin(Margin::symmetric(8, 2))
                                                .show(ui, |ui| {
                                                    ui.label(
                                                        RichText::new("Unplanned")
                                                            .small()
                                                            .strong()
                                                            .color(p.warning_fg),
                                                    );
                                                });
                                        } else {
                                            ui.label(
                                                RichText::new("Planned")
                                                    .small()
                                                    .color(p.muted_text),
                                            );
                                        }
                                    } else if col.property == "InspCharacteristicText" {
                                        ui.label(RichText::new(val_text).strong());
                                    } else {
                                        ui.label(val_text);
                                    }
                                });
                            }

                            let resp = row.response();
                            if resp.clicked() {
                                row_to_select = Some(row_idx);
                            }
                            if resp.double_clicked() {
                                row_to_open = Some(row_idx);
                            }
                        });
                    });

                if let Some(idx) = row_to_select {
                    self.selected_row = Some(idx);
                }
                if let Some(idx) = row_to_open {
                    self.open_object_page(idx);
                }
            });
    }

    fn render_object_page(
        &mut self,
        ui: &mut egui::Ui,
        spec: &EntityAppSpec,
        index: usize,
        p: &HorizonPalette,
        dark_mode: bool,
    ) {
        let Some(record) = self.rows.get(index).cloned() else {
            self.back_to_list();
            return;
        };

        // Object Page Header Card
        Frame::new()
            .fill(p.card_bg)
            .stroke(Stroke::new(1.0, p.card_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("← Back to List").clicked() {
                        self.back_to_list();
                        return;
                    }
                    ui.separator();
                    ui.label(RichText::new(&spec.type_name).small().color(p.muted_text));
                    if let Some(etag) = &record.etag {
                        Frame::new()
                            .fill(p.neutral_bg)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(6, 2))
                            .show(ui, |ui| {
                                ui.label(RichText::new(etag).small().color(p.neutral_fg));
                            });
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.editing {
                            if ui.button("Cancel").clicked() {
                                self.editing = false;
                                self.edit_buffers.clear();
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Save").strong().color(Color32::WHITE),
                                    )
                                    .fill(p.accent),
                                )
                                .clicked()
                                && let Err(err) = self.save_editing(index)
                            {
                                self.status_banner = Some(StatusBanner {
                                    text: err,
                                    is_error: true,
                                });
                            }
                        } else {
                            if matches!(self.backend, BackendMode::MockF2358)
                                && ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Edit").strong().color(Color32::WHITE),
                                        )
                                        .fill(p.accent),
                                    )
                                    .clicked()
                            {
                                self.start_editing(index);
                            }

                            for action in spec.object.actions.iter().rev() {
                                if ui.button(&action.label).clicked() {
                                    self.invoke_bound_action(
                                        index,
                                        &action.short_name,
                                        Some(ui.ctx()),
                                    );
                                }
                            }
                        }
                    });
                });

                ui.add_space(8.0);
                let title = spec
                    .title_path
                    .as_deref()
                    .map(|tp| record.get_str(tp))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| spec.type_name.clone());
                let subtitle = spec
                    .description_path
                    .as_deref()
                    .map(|dp| record.get_str(dp))
                    .unwrap_or_default();

                ui.horizontal_wrapped(|ui| {
                    ui.heading(RichText::new(title).size(20.0));
                    if !subtitle.is_empty() {
                        ui.label(RichText::new(format!("({subtitle})")).color(p.muted_text));
                    }
                    let status_text = record.get_str("ReleaseStatus");
                    if !status_text.is_empty() {
                        let crit = record
                            .values
                            .get("StatusCriticality")
                            .and_then(EdmValue::as_i64);
                        let (fg, bg) = theme::criticality_colors(crit, dark_mode);
                        Frame::new()
                            .fill(bg)
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(status_text).strong().color(fg));
                            });
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for key in &spec.keys {
                        ui.label(
                            RichText::new(format!("{key}: {}", record.get_str(key)))
                                .small()
                                .color(p.muted_text),
                        );
                        ui.add_space(8.0);
                    }
                });
            });

        ui.add_space(10.0);

        // Facet Cards
        ScrollArea::vertical()
            .id_salt(("object_facets_scroll", &spec.entity_set, index))
            .show(ui, |ui| {
                for facet in &spec.object.facets {
                    Frame::new()
                        .fill(p.card_bg)
                        .stroke(Stroke::new(1.0, p.card_border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&facet.label).strong().size(15.0));
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(6.0);

                            egui::Grid::new(("facet_grid", &facet.id))
                                .num_columns(2)
                                .spacing([20.0, 8.0])
                                .min_col_width(180.0)
                                .show(ui, |ui| {
                                    for field in &facet.fields {
                                        ui.label(
                                            RichText::new(format!("{}:", field.label))
                                                .color(p.muted_text),
                                        );
                                        if self.editing && !field.is_key {
                                            self.render_edit_field(ui, field);
                                        } else {
                                            self.render_readonly_field(
                                                ui, field, &record, dark_mode,
                                            );
                                        }
                                        ui.end_row();
                                    }
                                });

                            // Live SPC Tolerance Band Bar for Quantitative characteristics
                            if facet.id == "ToleranceSpecsFacet" {
                                render_spc_tolerance_bar(ui, &record, p);
                            }
                        });
                    ui.add_space(10.0);
                }
            });
    }

    fn render_readonly_field(
        &self,
        ui: &mut egui::Ui,
        field: &FieldSpec,
        record: &EntityRecord,
        dark_mode: bool,
    ) {
        let text = record.get_str(&field.property);
        if let Some(crit_prop) = &field.criticality_path {
            let crit = record.values.get(crit_prop).and_then(EdmValue::as_i64);
            let (fg, bg) = theme::criticality_colors(crit, dark_mode);
            Frame::new()
                .fill(bg)
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).strong().color(fg));
                });
        } else if text.is_empty() {
            ui.label(RichText::new("—").weak());
        } else {
            ui.label(text);
        }
    }

    fn render_edit_field(&mut self, ui: &mut egui::Ui, field: &FieldSpec) {
        if field.edm_type == EdmType::Boolean {
            let buf = self.edit_buffers.entry(field.property.clone()).or_default();
            let mut checked = buf.eq_ignore_ascii_case("true");
            if ui.checkbox(&mut checked, "").changed() {
                *buf = if checked { "true" } else { "false" }.to_owned();
            }
            return;
        }

        let mut open_vh = false;
        ui.horizontal(|ui| {
            let buf = self.edit_buffers.entry(field.property.clone()).or_default();
            if field.max_length.is_some_and(|l| l > 100) {
                ui.add(
                    egui::TextEdit::multiline(buf)
                        .desired_rows(2)
                        .desired_width(340.0),
                );
            } else {
                ui.add(egui::TextEdit::singleline(buf).desired_width(240.0));
            }
            if let Some(vh) = &field.value_help
                && ui
                    .small_button("…")
                    .on_hover_text(format!("Choose {}", vh.label))
                    .clicked()
            {
                open_vh = true;
            }
        });
        if open_vh && let Some(vh) = &field.value_help {
            self.open_value_help(vh, ValueHelpTarget::EditField(field.property.clone()));
        }
    }

    fn render_modals(&mut self, ctx: &egui::Context, p: &HorizonPalette) {
        // Value Help Modal
        if let Some(mut modal) = self.value_help_modal.take() {
            let mut open = true;
            let mut selected_value: Option<String> = None;

            egui::Window::new(format!("Value Help — {}", modal.spec.label))
                .open(&mut open)
                .resizable(true)
                .default_width(520.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Search:");
                        ui.text_edit_singleline(&mut modal.search);
                    });
                    ui.separator();

                    let needle = modal.search.trim().to_ascii_lowercase();
                    let filtered_rows: Vec<&EntityRecord> = modal
                        .rows
                        .iter()
                        .filter(|rec| {
                            needle.is_empty()
                                || modal.spec.display_columns.iter().any(|col| {
                                    rec.get_str(col).to_ascii_lowercase().contains(&needle)
                                })
                        })
                        .collect();

                    ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        egui::Grid::new("value_help_grid")
                            .striped(true)
                            .min_col_width(110.0)
                            .show(ui, |ui| {
                                for col in &modal.spec.display_columns {
                                    ui.label(RichText::new(col).strong());
                                }
                                ui.label("");
                                ui.end_row();

                                for rec in filtered_rows {
                                    for col in &modal.spec.display_columns {
                                        ui.label(rec.get_str(col));
                                    }
                                    if ui.button("Select").clicked() {
                                        selected_value =
                                            Some(rec.get_str(&modal.spec.key_property));
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                });

            if let Some(val) = selected_value {
                match &modal.target {
                    ValueHelpTarget::Filter(prop) => {
                        self.filters.insert(prop.clone(), val);
                        self.apply_filters(Some(ctx));
                    }
                    ValueHelpTarget::EditField(prop) => {
                        self.edit_buffers.insert(prop.clone(), val);
                    }
                    ValueHelpTarget::CreateField(prop) => {
                        self.create_dialog.fields.insert(prop.clone(), val);
                    }
                }
            } else if open {
                self.value_help_modal = Some(modal);
            }
        }

        // Create Characteristic Modal (Planned Master or Unplanned Ad-Hoc)
        if self.create_dialog.open {
            let mut open = self.create_dialog.open;
            let mut submit = false;
            let mut pending_create_vh: Option<(ValueHelpSpec, String)> = None;
            let spec = self.active_spec().cloned();
            let window_title = if self.create_dialog.is_unplanned_preset {
                "Add Unplanned Inspection Characteristic"
            } else {
                "Create Master Inspection Characteristic"
            };

            egui::Window::new(window_title)
                .open(&mut open)
                .resizable(true)
                .default_width(560.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Characteristic Mode:").strong());
                        if ui
                            .selectable_label(
                                !self.create_dialog.is_unplanned_preset,
                                "Planned (Master)",
                            )
                            .clicked()
                        {
                            self.create_dialog.is_unplanned_preset = false;
                            self.create_dialog
                                .fields
                                .insert("IsUnplanned".to_owned(), "false".to_owned());
                            self.create_dialog
                                .fields
                                .insert("IsRequiredCharacteristic".to_owned(), "true".to_owned());
                        }
                        if ui
                            .selectable_label(
                                self.create_dialog.is_unplanned_preset,
                                "Unplanned (Ad-Hoc)",
                            )
                            .clicked()
                        {
                            self.create_dialog.is_unplanned_preset = true;
                            self.create_dialog
                                .fields
                                .insert("IsUnplanned".to_owned(), "true".to_owned());
                            self.create_dialog
                                .fields
                                .insert("IsRequiredCharacteristic".to_owned(), "false".to_owned());
                            let current_id = self
                                .create_dialog
                                .fields
                                .get("MasterInspCharacteristic")
                                .cloned()
                                .unwrap_or_default();
                            if current_id.trim().is_empty() {
                                self.create_dialog.fields.insert(
                                    "MasterInspCharacteristic".to_owned(),
                                    format!("UNPL-{:03}", self.unplanned_seq),
                                );
                            }
                        }
                    });
                    ui.separator();
                    if let Some(err) = &self.create_dialog.error {
                        ui.label(RichText::new(err).color(p.negative_fg));
                        ui.add_space(4.0);
                    }
                    if let Some(spec) = &spec {
                        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            egui::Grid::new("create_mic_grid")
                                .num_columns(2)
                                .spacing([16.0, 6.0])
                                .show(ui, |ui| {
                                    for field in &spec.all_fields {
                                        let label = if !field.nullable {
                                            format!("{} *:", field.label)
                                        } else {
                                            format!("{}:", field.label)
                                        };
                                        ui.label(label);
                                        ui.horizontal(|ui| {
                                            let buf = self
                                                .create_dialog
                                                .fields
                                                .entry(field.property.clone())
                                                .or_default();
                                            if field.edm_type == EdmType::Boolean {
                                                let mut checked = buf.eq_ignore_ascii_case("true");
                                                if ui.checkbox(&mut checked, "").changed() {
                                                    *buf = if checked { "true" } else { "false" }
                                                        .to_owned();
                                                    if field.property == "IsUnplanned" {
                                                        self.create_dialog.is_unplanned_preset =
                                                            checked;
                                                    }
                                                }
                                            } else {
                                                ui.add(
                                                    egui::TextEdit::singleline(buf)
                                                        .desired_width(240.0),
                                                );
                                                if let Some(vh) = &field.value_help
                                                    && ui
                                                        .small_button("…")
                                                        .on_hover_text(format!(
                                                            "Choose {}",
                                                            vh.label
                                                        ))
                                                        .clicked()
                                                {
                                                    pending_create_vh =
                                                        Some((vh.clone(), field.property.clone()));
                                                }
                                            }
                                        });
                                        ui.end_row();
                                    }
                                });
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        let submit_label = if self.create_dialog.is_unplanned_preset {
                            "Add Unplanned"
                        } else {
                            "Create"
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(submit_label).strong().color(Color32::WHITE),
                                )
                                .fill(p.accent),
                            )
                            .clicked()
                        {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.create_dialog.open = false;
                        }
                    });
                });

            if !open {
                self.create_dialog.open = false;
            }
            if let Some((vh, prop)) = pending_create_vh {
                self.open_value_help(&vh, ValueHelpTarget::CreateField(prop));
            }
            if submit && let Some(spec) = spec {
                match build_record_from_strings(&spec, &self.create_dialog.fields) {
                    Ok(rec) => match self.mock_service.create_characteristic(rec) {
                        Ok(created) => {
                            let is_unplanned =
                                created.values.get("IsUnplanned") == Some(&EdmValue::Bool(true));
                            if is_unplanned {
                                self.unplanned_seq += 1;
                            }
                            self.create_dialog.open = false;
                            self.create_dialog.error = None;
                            self.apply_filters(None);
                            let kind_label = if is_unplanned {
                                "Added unplanned characteristic"
                            } else {
                                "Created characteristic"
                            };
                            self.status_banner = Some(StatusBanner {
                                text: format!(
                                    "{kind_label} {} ({}).",
                                    created.get_str("MasterInspCharacteristic"),
                                    created.get_str("MasterInspCharcVersion")
                                ),
                                is_error: false,
                            });
                        }
                        Err(err) => self.create_dialog.error = Some(err),
                    },
                    Err(err) => self.create_dialog.error = Some(err),
                }
            }
        }

        // Live OData Connect Modal
        if self.connect_dialog.open {
            let mut open = self.connect_dialog.open;
            let mut connect_clicked = false;
            let mut use_mock_clicked = false;

            egui::Window::new("Connect OData V4 Service")
                .open(&mut open)
                .resizable(false)
                .default_width(520.0)
                .show(ctx, |ui| {
                    ui.label("Service Root URL (without /$metadata):");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.connect_dialog.base_url)
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Auth:");
                        ui.selectable_value(
                            &mut self.connect_dialog.auth_kind,
                            AuthKind::None,
                            "None",
                        );
                        ui.selectable_value(
                            &mut self.connect_dialog.auth_kind,
                            AuthKind::Basic,
                            "Basic",
                        );
                        ui.selectable_value(
                            &mut self.connect_dialog.auth_kind,
                            AuthKind::Bearer,
                            "Bearer Token",
                        );
                    });

                    match self.connect_dialog.auth_kind {
                        AuthKind::None => {}
                        AuthKind::Basic => {
                            ui.horizontal(|ui| {
                                ui.label("User:");
                                ui.text_edit_singleline(&mut self.connect_dialog.username);
                            });
                            ui.horizontal(|ui| {
                                ui.label("Pass:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.connect_dialog.password)
                                        .password(true),
                                );
                            });
                        }
                        AuthKind::Bearer => {
                            ui.horizontal(|ui| {
                                ui.label("Token:");
                                ui.add(
                                    egui::TextEdit::singleline(
                                        &mut self.connect_dialog.bearer_token,
                                    )
                                    .password(true),
                                );
                            });
                        }
                    }

                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Note: Browser WASM calls require CORS headers on the OData server.",
                        )
                        .small()
                        .color(p.muted_text),
                    );
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Connect & Compile IR")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(p.accent),
                            )
                            .clicked()
                        {
                            connect_clicked = true;
                        }
                        if ui.button("Use Offline Mock F2358").clicked() {
                            use_mock_clicked = true;
                        }
                    });
                });

            self.connect_dialog.open = open;
            if connect_clicked {
                self.connect_to_live_odata(ctx);
            } else if use_mock_clicked {
                self.switch_to_mock_service();
            }
        }

        if let Some(wn_action) =
            crate::whats_new::render_whats_new_window(ctx, &mut self.whats_new_open, p)
        {
            match wn_action {
                crate::whats_new::WhatsNewAction::CreatePlanned => self.open_create_dialog(false),
                crate::whats_new::WhatsNewAction::CreateUnplanned => {
                    self.open_create_dialog(true);
                }
                crate::whats_new::WhatsNewAction::OpenFirstObjectPage => {
                    if !self.rows.is_empty() {
                        self.open_object_page(self.selected_row.unwrap_or(0));
                    }
                }
                crate::whats_new::WhatsNewAction::ToggleInspector => {
                    self.show_blueprint_inspector = !self.show_blueprint_inspector;
                }
            }
        }
    }
}

impl eframe::App for FioriApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_async_responses();

        let dark_mode = ui.ctx().theme() == egui::Theme::Dark;
        let p = theme::palette(dark_mode);

        self.render_shell_bar(ui, &p);
        self.render_status_footer(ui, &p);
        self.render_blueprint_inspector(ui, &p);

        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.page_bg).inner_margin(Margin::same(14)))
            .show(ui, |ui| {
                let Some(spec) = self.active_spec().cloned() else {
                    ui.heading("No EntitySets compiled from CSDL metadata.");
                    return;
                };
                match self.active_view {
                    ActiveView::ListReport => {
                        self.render_list_report(ui, &spec, &p, dark_mode);
                    }
                    ActiveView::ObjectPage(idx) => {
                        self.render_object_page(ui, &spec, idx, &p, dark_mode);
                    }
                }
            });

        self.render_modals(ui.ctx(), &p);
    }
}

fn render_spc_tolerance_bar(ui: &mut egui::Ui, record: &EntityRecord, p: &HorizonPalette) {
    let is_quant = record
        .values
        .get("IsQuantitative")
        .and_then(EdmValue::as_bool)
        .unwrap_or(false);
    if !is_quant {
        return;
    }

    let lsl = record
        .values
        .get("LowerSpecificationLimit")
        .and_then(EdmValue::as_f64);
    let target = record.values.get("TargetValue").and_then(EdmValue::as_f64);
    let usl = record
        .values
        .get("UpperSpecificationLimit")
        .and_then(EdmValue::as_f64);
    let uom = record.get_str("UnitOfMeasure");

    if let (Some(l), Some(t), Some(u)) = (lsl, target, usl)
        && u > l
    {
        ui.add_space(10.0);
        let ratio = ((t - l) / (u - l)).clamp(0.0, 1.0) as f32;
        ui.label(
            RichText::new(format!(
                "Specification Band: LSL {l:.3} {uom}  |  Target {t:.3} {uom}  |  USL {u:.3} {uom}"
            ))
            .small()
            .color(p.muted_text),
        );
        ui.add(
            egui::ProgressBar::new(ratio)
                .fill(p.accent)
                .text(format!("Nominal position: {:.0}%", ratio * 100.0)),
        );
    }
}

fn type_hints_for(spec: &EntityAppSpec) -> BTreeMap<String, EdmType> {
    spec.all_fields
        .iter()
        .map(|f| (f.property.clone(), f.edm_type.clone()))
        .collect()
}

fn build_record_from_strings(
    spec: &EntityAppSpec,
    inputs: &BTreeMap<String, String>,
) -> Result<EntityRecord, String> {
    let mut values = BTreeMap::new();
    for field in &spec.all_fields {
        let raw = inputs
            .get(&field.property)
            .map(String::as_str)
            .unwrap_or_default();
        let parsed = EdmValue::parse_input(raw, &field.edm_type)
            .map_err(|err| format!("{}: {err}", field.label))?;
        if !field.nullable && matches!(parsed, EdmValue::Null) {
            return Err(format!("{} is required", field.label));
        }
        values.insert(field.property.clone(), parsed);
    }
    Ok(EntityRecord { values, etag: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_fiori_app_filters_navigates_edits_and_runs_actions() {
        let mut app = FioriApp::new_headless();
        assert_eq!(app.rows().len(), 9);
        assert_eq!(app.active_entity_set, "MasterInspCharacteristics");
        assert!(!app.whats_new_open);

        // Create an unplanned inspection characteristic via preset
        app.open_create_dialog(true);
        assert!(app.create_dialog.is_unplanned_preset);
        assert_eq!(
            app.create_dialog
                .fields
                .get("MasterInspCharacteristic")
                .map(String::as_str),
            Some("UNPL-001")
        );
        assert_eq!(
            app.create_dialog
                .fields
                .get("IsUnplanned")
                .map(String::as_str),
            Some("true")
        );
        app.create_dialog.fields.insert(
            "InspCharacteristicText".to_owned(),
            "Ad-Hoc Coolant Temp Check".to_owned(),
        );
        let spec = app.active_spec().expect("active spec").clone();
        let rec = build_record_from_strings(&spec, &app.create_dialog.fields)
            .expect("valid unplanned record");
        let created = app
            .mock_service
            .create_characteristic(rec)
            .expect("create unplanned succeeds");
        assert_eq!(
            created.values.get("IsUnplanned"),
            Some(&EdmValue::Bool(true))
        );
        app.unplanned_seq += 1;
        app.apply_filters(None);
        assert_eq!(app.rows().len(), 10);
        assert_eq!(app.unplanned_seq, 2);

        // Filter by Plant = 1010
        app.filters.insert("Plant".to_owned(), "1010".to_owned());
        app.apply_filters(None);
        assert_eq!(app.rows().len(), 4);

        // Open Object Page for DIM-WALL (In Preparation)
        let wall_idx = app
            .rows()
            .iter()
            .position(|r| r.get_str("MasterInspCharacteristic") == "DIM-WALL")
            .expect("DIM-WALL row");
        app.open_object_page(wall_idx);
        assert_eq!(app.active_view, ActiveView::ObjectPage(wall_idx));

        // Edit and save notes
        app.start_editing(wall_idx);
        assert!(app.editing);
        app.edit_buffers.insert(
            "InspectorNotes".to_owned(),
            "Updated via Rust Object Page test".to_owned(),
        );
        app.save_editing(wall_idx).expect("save succeeds");
        assert!(!app.editing);
        assert_eq!(
            app.rows()[wall_idx].get_str("InspectorNotes"),
            "Updated via Rust Object Page test"
        );

        // Execute bound ReleaseCharacteristic action
        app.invoke_bound_action(wall_idx, "ReleaseCharacteristic", None);
        assert_eq!(app.rows()[wall_idx].get_str("ReleaseStatus"), "Released");

        // Execute CreateNewVersion and confirm selection switches to v000003
        app.invoke_bound_action(wall_idx, "CreateNewVersion", None);
        assert_eq!(app.rows().len(), 5);
        if let ActiveView::ObjectPage(new_idx) = app.active_view {
            assert_eq!(
                app.rows()[new_idx].get_str("MasterInspCharcVersion"),
                "000003"
            );
            assert_eq!(
                app.rows()[new_idx].get_str("ReleaseStatus"),
                "In Preparation"
            );
        } else {
            panic!("Expected ObjectPage view after CreateNewVersion");
        }
    }
}
