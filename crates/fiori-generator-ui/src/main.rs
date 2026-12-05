#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

use egui::{Color32, CornerRadius, RichText, Stroke};
use fiori_generator_core::builder::{
    BuildOptions, BuildOutcome, ToolchainStatus, build_generated_project, run_generated_tests,
};
use fiori_generator_core::catalog::{builtin_templates, export_sample_custom_zip};
use fiori_generator_core::codegen::{
    GenerateOptions, GeneratedProject, generate_rust_project, generated_project_readme,
};
use fiori_generator_core::gemini::{
    GeminiConfig, RuleEnhancementSpec, deterministic_defaults, enhance_app_with_gemini,
    synthesize_fiori_metadata_xml,
};
use fiori_generator_core::inspector::{
    ArtifactOverrides, ArtifactRequirement, ArtifactStatus, InspectionReport, SourceKind,
    inspect_source,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardStep {
    Source,
    Artifacts,
    Gemini,
    Build,
}

impl WizardStep {
    const ALL: [Self; 4] = [Self::Source, Self::Artifacts, Self::Gemini, Self::Build];

    fn title(self) -> &'static str {
        match self {
            Self::Source => "1. Source Selection",
            Self::Artifacts => "2. Artifact Checklist",
            Self::Gemini => "3. Gemini & Rules",
            Self::Build => "4. Build .exe / .wasm",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceMode {
    FioriLibrary,
    CustomZip,
    CustomDir,
}

enum BgEvent {
    MetadataSynthesized(Result<String, String>),
    RulesEnhanced(Result<RuleEnhancementSpec, String>),
    BuildLog(String),
    BuildDone(Result<(GeneratedProject, Option<BuildOutcome>), String>),
}

struct GeneratorWizardApp {
    step: WizardStep,
    dark_mode: bool,

    // Step 1: Source
    source_mode: SourceMode,
    fiori_ref: String,
    zip_path: String,
    dir_path: String,
    source_status: String,

    // Step 2: Inspection & Artifacts
    overrides: ArtifactOverrides,
    report: Option<InspectionReport>,
    service_url_input: String,
    app_title_input: String,
    entity_set_input: String,
    metadata_notes: String,

    // Step 3: Gemini & Rules
    api_key_input: String,
    gemini_model: String,
    rules_prompt: String,
    enhancement: RuleEnhancementSpec,

    // Step 4: Toolchain & Build
    toolchain: ToolchainStatus,
    output_dir_input: String,
    package_name_input: String,
    target_cache_input: String,
    build_windows_exe: bool,
    build_native: bool,
    build_wasm: bool,
    release_mode: bool,
    run_tests: bool,
    build_logs: Vec<String>,
    last_generated: Option<GeneratedProject>,
    last_outcome: Option<BuildOutcome>,

    busy_label: Option<String>,
    tx: Sender<BgEvent>,
    rx: Receiver<BgEvent>,
}

impl GeneratorWizardApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_horizon_themes(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Light);

        let api_key_input = std::env::var("GEMINI_API_KEY")
            .unwrap_or_default()
            .trim()
            .to_owned();
        let toolchain = ToolchainStatus::detect();
        let default_out = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("generated-fiori-app");
        let (tx, rx) = mpsc::channel();

        let mut app = Self {
            step: WizardStep::Source,
            dark_mode: false,
            source_mode: SourceMode::FioriLibrary,
            fiori_ref: "F2358".to_owned(),
            zip_path: String::new(),
            dir_path: String::new(),
            source_status: "Select a SAP Fiori Library app ID/URL or upload a custom SAPUI5 .zip."
                .to_owned(),
            overrides: ArtifactOverrides {
                gemini_api_key_supplied: !api_key_input.is_empty(),
                ..Default::default()
            },
            report: None,
            service_url_input: String::new(),
            app_title_input: String::new(),
            entity_set_input: String::new(),
            metadata_notes: String::new(),
            api_key_input,
            gemini_model: "gemini-2.5-flash".to_owned(),
            rules_prompt: String::new(),
            enhancement: RuleEnhancementSpec::default(),
            toolchain,
            output_dir_input: default_out.display().to_string(),
            package_name_input: String::new(),
            target_cache_input: String::new(),
            build_windows_exe: true,
            build_native: !cfg!(windows),
            build_wasm: false,
            release_mode: true,
            run_tests: true,
            build_logs: Vec::new(),
            last_generated: None,
            last_outcome: None,
            busy_label: None,
            tx,
            rx,
        };
        app.build_wasm = app.toolchain.can_build_wasm();
        app
    }

    fn current_source(&self) -> Result<SourceKind, String> {
        match self.source_mode {
            SourceMode::FioriLibrary => {
                let r = self.fiori_ref.trim();
                if r.is_empty() {
                    return Err("Enter a SAP Fiori App ID (e.g. F2358) or URL.".to_owned());
                }
                Ok(SourceKind::FioriLibrary {
                    reference: r.to_owned(),
                })
            }
            SourceMode::CustomZip => {
                let p = self.zip_path.trim();
                if p.is_empty() {
                    return Err("Select a custom SAPUI5 .zip file.".to_owned());
                }
                Ok(SourceKind::CustomZip {
                    path: PathBuf::from(p),
                })
            }
            SourceMode::CustomDir => {
                let p = self.dir_path.trim();
                if p.is_empty() {
                    return Err("Select a SAPUI5 webapp/ folder.".to_owned());
                }
                Ok(SourceKind::CustomDir {
                    path: PathBuf::from(p),
                })
            }
        }
    }

    fn sync_overrides_from_inputs(&mut self) {
        self.overrides.odata_service_url = (!self.service_url_input.trim().is_empty())
            .then(|| self.service_url_input.trim().to_owned());
        self.overrides.app_title = (!self.app_title_input.trim().is_empty())
            .then(|| self.app_title_input.trim().to_owned());
        self.overrides.primary_entity_set = (!self.entity_set_input.trim().is_empty())
            .then(|| self.entity_set_input.trim().to_owned());
        self.overrides.gemini_api_key_supplied = !self.api_key_input.trim().is_empty();
        self.overrides.custom_rules_prompt =
            (!self.rules_prompt.trim().is_empty()).then(|| self.rules_prompt.trim().to_owned());
    }

    fn run_inspection(&mut self, advance_to_artifacts: bool) {
        self.sync_overrides_from_inputs();
        match self.current_source() {
            Ok(source) => match inspect_source(&source, &self.overrides) {
                Ok(report) => {
                    if self.app_title_input.trim().is_empty() {
                        self.app_title_input = report.app_title.clone();
                    }
                    if self.service_url_input.trim().is_empty() {
                        self.service_url_input = report.service_url.clone();
                    }
                    if self.entity_set_input.trim().is_empty() {
                        self.entity_set_input =
                            report.primary_entity_set.clone().unwrap_or_default();
                    }
                    self.package_name_input = report.app_id.replace('.', "-");
                    self.enhancement =
                        deterministic_defaults(&report, self.overrides.seed_json.as_deref());
                    self.source_status = format!(
                        "Inspected '{}' ({})",
                        report.app_title, report.odata_version
                    );
                    self.report = Some(report);
                    if advance_to_artifacts {
                        self.step = WizardStep::Artifacts;
                    }
                }
                Err(err) => {
                    self.source_status = format!("Inspection error: {err}");
                }
            },
            Err(err) => {
                self.source_status = err;
            }
        }
    }

    fn poll_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                BgEvent::MetadataSynthesized(res) => {
                    self.busy_label = None;
                    match res {
                        Ok(xml) => {
                            self.overrides.metadata_xml = Some(xml);
                            self.overrides.metadata_synthesized_by_llm = true;
                            self.run_inspection(false);
                            self.source_status =
                                "Gemini synthesized valid OData $metadata XML cleanly!".to_owned();
                        }
                        Err(err) => {
                            self.source_status =
                                format!("Gemini $metadata synthesis failed: {err}");
                        }
                    }
                }
                BgEvent::RulesEnhanced(res) => {
                    self.busy_label = None;
                    match res {
                        Ok(enh) => {
                            self.enhancement = enh;
                            self.source_status =
                                "Enhanced button/data rules and seed records via Gemini!"
                                    .to_owned();
                        }
                        Err(err) => {
                            self.source_status = format!("Gemini rule enhancement failed: {err}");
                        }
                    }
                }
                BgEvent::BuildLog(line) => {
                    self.build_logs.push(line);
                }
                BgEvent::BuildDone(res) => {
                    self.busy_label = None;
                    match res {
                        Ok((proj, outcome)) => {
                            self.last_generated = Some(proj);
                            self.last_outcome = outcome;
                            self.source_status =
                                "Generation & compilation completed successfully!".to_owned();
                        }
                        Err(err) => {
                            self.build_logs.push(format!("ERROR: {err}"));
                            self.source_status = format!("Build failed: {err}");
                        }
                    }
                }
            }
        }
    }
}

impl eframe::App for GeneratorWizardApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_events();
        if self.busy_label.is_some() {
            ui.ctx().request_repaint();
        }

        // Top Shell Bar
        egui::Panel::top("gen_top").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Rust Fiori Generator")
                        .size(19.0)
                        .strong()
                        .color(ui.visuals().hyperlink_color),
                );
                ui.separator();
                ui.label("SAPUI5 / Fiori Library  -->  Standalone Rust .exe + WASM");

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if self.dark_mode {
                        "☀ Light"
                    } else {
                        "🌙 Dark"
                    };
                    if ui.button(lbl).clicked() {
                        self.dark_mode = !self.dark_mode;
                        ui.ctx().set_theme(if self.dark_mode {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                    }
                    if let Some(ref busy) = self.busy_label {
                        ui.spinner();
                        ui.label(RichText::new(busy).small());
                    }
                });
            });
            ui.add_space(4.0);
        });

        // Bottom Wizard Navigation Bar
        egui::Panel::bottom("gen_bottom").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&self.source_status).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let cur_idx = WizardStep::ALL
                        .iter()
                        .position(|s| *s == self.step)
                        .unwrap_or(0);
                    if cur_idx + 1 < WizardStep::ALL.len() && ui.button("Next Step -->").clicked() {
                        if self.step == WizardStep::Source && self.report.is_none() {
                            self.run_inspection(true);
                        } else {
                            self.step = WizardStep::ALL[cur_idx + 1];
                        }
                    }
                    if cur_idx > 0 && ui.button("<-- Back").clicked() {
                        self.step = WizardStep::ALL[cur_idx - 1];
                    }
                });
            });
            ui.add_space(4.0);
        });

        // Left Wizard Steps Sidebar
        egui::Panel::left("wizard_steps")
            .default_size(230.0)
            .min_size(190.0)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.heading("Generator Steps");
                ui.separator();
                for s in WizardStep::ALL {
                    let selected = self.step == s;
                    if ui.selectable_label(selected, s.title()).clicked() {
                        self.step = s;
                    }
                }
                ui.add_space(16.0);
                if let Some(ref report) = self.report {
                    ui.separator();
                    ui.label(RichText::new("Active Project").strong());
                    ui.label(RichText::new(&report.app_title).small());
                    ui.label(
                        RichText::new(format!(
                            "OData {} | Entity: {}",
                            report.odata_version,
                            report.primary_entity_set.as_deref().unwrap_or("-")
                        ))
                        .small(),
                    );
                    if report.has_all_required() {
                        ui.label(
                            RichText::new("✓ Required artifacts ready")
                                .color(Color32::from_rgb(35, 134, 54))
                                .small(),
                        );
                    } else {
                        ui.label(
                            RichText::new("⚠ Missing $metadata XML")
                                .color(Color32::from_rgb(200, 110, 10))
                                .small(),
                        );
                    }
                }
            });

        // Central Step Workspace
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match self.step {
                WizardStep::Source => self.ui_step_source(ui),
                WizardStep::Artifacts => self.ui_step_artifacts(ui),
                WizardStep::Gemini => self.ui_step_gemini(ui),
                WizardStep::Build => self.ui_step_build(ui),
            });
        });
    }
}

impl GeneratorWizardApp {
    fn ui_step_source(&mut self, ui: &mut egui::Ui) {
        ui.heading("Step 1 — Select Fiori Library Reference or Custom SAPUI5 Bundle");
        ui.label("Start from a SAP Fiori Apps Library ID/URL or upload a custom SAPUI5 .zip / webapp folder.");
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.source_mode,
                SourceMode::FioriLibrary,
                "SAP Fiori Library Reference",
            );
            ui.selectable_value(
                &mut self.source_mode,
                SourceMode::CustomZip,
                "Custom SAPUI5 .zip",
            );
            ui.selectable_value(
                &mut self.source_mode,
                SourceMode::CustomDir,
                "Custom webapp/ Folder",
            );
        });
        ui.separator();

        match self.source_mode {
            SourceMode::FioriLibrary => {
                ui.horizontal(|ui| {
                    ui.label("Fiori ID or Library URL:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.fiori_ref)
                            .hint_text("F2358 or https://fioriappslibrary.hana.ondemand.com/.../#/detail/Apps('F2358')")
                            .desired_width(480.0),
                    );
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Built-in Fiori Library Catalog Templates:").strong());
                for tpl in builtin_templates() {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .button(format!("Select {} — {}", tpl.id, tpl.title))
                                .clicked()
                            {
                                self.fiori_ref = tpl.id.clone();
                                self.overrides = ArtifactOverrides::default();
                                self.app_title_input.clear();
                                self.service_url_input.clear();
                                self.entity_set_input.clear();
                                self.run_inspection(true);
                            }
                            ui.label(
                                RichText::new(format!("[{}] {}", tpl.odata_version, tpl.floorplan))
                                    .small(),
                            );
                        });
                        ui.label(RichText::new(&tpl.subtitle).small());
                    });
                }
            }
            SourceMode::CustomZip => {
                ui.horizontal(|ui| {
                    ui.label("SAPUI5 .zip archive:");
                    ui.add(egui::TextEdit::singleline(&mut self.zip_path).desired_width(420.0));
                    if ui.button("Browse .zip...").clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .add_filter("SAPUI5 ZIP Archive", &["zip"])
                            .pick_file()
                    {
                        self.zip_path = p.display().to_string();
                    }
                });
            }
            SourceMode::CustomDir => {
                ui.horizontal(|ui| {
                    ui.label("SAPUI5 project / webapp folder:");
                    ui.add(egui::TextEdit::singleline(&mut self.dir_path).desired_width(420.0));
                    if ui.button("Browse Folder...").clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_folder()
                    {
                        self.dir_path = p.display().to_string();
                    }
                });
            }
        }

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(RichText::new("🔍 Inspect Source & Check Required Artifacts").strong())
                .clicked()
            {
                self.overrides = ArtifactOverrides::default();
                self.app_title_input.clear();
                self.service_url_input.clear();
                self.entity_set_input.clear();
                self.run_inspection(true);
            }

            if ui.button("📦 Export Sample Custom SAPUI5 .zip").clicked()
                && let Some(save_path) = rfd::FileDialog::new()
                    .add_filter("ZIP Archive", &["zip"])
                    .set_file_name("custom_qm_worklist.zip")
                    .save_file()
            {
                match export_sample_custom_zip(&save_path) {
                    Ok(written) => {
                        self.source_mode = SourceMode::CustomZip;
                        self.zip_path = written.display().to_string();
                        self.source_status = format!(
                            "Exported sample QM Worklist bundle to {} — click Inspect!",
                            written.display()
                        );
                    }
                    Err(err) => {
                        self.source_status = format!("Failed to export sample .zip: {err}");
                    }
                }
            }
        });
    }

    fn ui_step_artifacts(&mut self, ui: &mut egui::Ui) {
        ui.heading("Step 2 — Required & Optional Artifacts Checklist");
        if self.report.is_none() {
            ui.label("No active inspection report yet.");
            if ui.button("Run Inspection Now").clicked() {
                self.run_inspection(false);
            }
            return;
        }

        let slots = self
            .report
            .as_ref()
            .map(|r| r.slots.clone())
            .unwrap_or_default();

        for slot in slots {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let (badge, color) = match slot.status {
                        ArtifactStatus::Present => ("PRESENT", Color32::from_rgb(35, 134, 54)),
                        ArtifactStatus::UserProvided => {
                            ("SUPPLIED", Color32::from_rgb(0, 112, 242))
                        }
                        ArtifactStatus::SynthesizedByLlm => {
                            ("GEMINI", Color32::from_rgb(130, 80, 223))
                        }
                        ArtifactStatus::Missing => {
                            if slot.requirement == ArtifactRequirement::Required {
                                ("MISSING REQUIRED", Color32::from_rgb(200, 35, 45))
                            } else {
                                ("OPTIONAL/REC", Color32::from_rgb(145, 100, 20))
                            }
                        }
                    };
                    ui.label(RichText::new(format!("[{badge}]")).strong().color(color));
                    ui.label(RichText::new(&slot.label).strong());
                    ui.label(RichText::new(format!("— {}", slot.detail)).small());
                });
                if slot.status == ArtifactStatus::Missing {
                    ui.label(RichText::new(&slot.prompt_hint).small());
                }
            });
        }

        ui.add_space(10.0);
        ui.heading("Supply / Override Artifacts");
        egui::Grid::new("artifact_overrides_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("App Title:");
                ui.add(egui::TextEdit::singleline(&mut self.app_title_input).desired_width(380.0));
                ui.end_row();

                ui.label("SAP OData Base URL:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.service_url_input).desired_width(380.0),
                );
                ui.end_row();

                ui.label("Primary EntitySet:");
                ui.add(egui::TextEdit::singleline(&mut self.entity_set_input).desired_width(240.0));
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Attach $metadata XML...").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("OData EDMX XML", &["xml", "edmx"])
                    .pick_file()
            {
                match fs::read_to_string(&p) {
                    Ok(xml) => {
                        self.overrides.metadata_xml = Some(xml);
                        self.overrides.metadata_synthesized_by_llm = false;
                        self.run_inspection(false);
                    }
                    Err(e) => self.source_status = format!("Read error: {e}"),
                }
            }
            if ui.button("Attach annotations.xml...").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("XML Annotations", &["xml"])
                    .pick_file()
                && let Ok(xml) = fs::read_to_string(&p)
            {
                self.overrides.annotation_xml = Some(xml);
                self.run_inspection(false);
            }
            if ui.button("Attach Mock Seed JSON...").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Seed JSON", &["json"])
                    .pick_file()
                && let Ok(raw) = fs::read_to_string(&p)
            {
                self.overrides.seed_json = Some(raw);
                self.run_inspection(false);
            }
            if ui.button("↻ Apply Overrides & Re-inspect").clicked() {
                self.run_inspection(false);
            }
        });

        // Offer Gemini $metadata synthesis right here if required metadata is missing
        let missing_meta = self.report.as_ref().is_some_and(|r| !r.has_all_required());
        if missing_meta {
            ui.add_space(10.0);
            ui.group(|ui| {
                ui.label(
                    RichText::new("✨ Missing OData $metadata — Synthesize Starter Schema with Google Gemini")
                        .strong(),
                );
                ui.horizontal(|ui| {
                    ui.label("Domain / Entity Notes:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.metadata_notes)
                            .hint_text("e.g. Usage Decision worklist with Lot ID, Plant, DefectCount, Accepted")
                            .desired_width(420.0),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Gemini API Key:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.api_key_input)
                            .password(true)
                            .desired_width(260.0),
                    );
                    let can_synth =
                        self.busy_label.is_none() && !self.api_key_input.trim().is_empty();
                    if ui
                        .add_enabled(can_synth, egui::Button::new("✨ Generate $metadata XML"))
                        .clicked()
                    {
                        self.busy_label = Some("Calling Gemini to synthesize $metadata...".to_owned());
                        let cfg = GeminiConfig {
                            api_key: self.api_key_input.trim().to_owned(),
                            model: self.gemini_model.clone(),
                        };
                        let app_ref = match self.current_source() {
                            Ok(SourceKind::FioriLibrary { reference }) => reference,
                            _ => self.app_title_input.clone(),
                        };
                        let notes = self.metadata_notes.clone();
                        let tx = self.tx.clone();
                        std::thread::spawn(move || {
                            let res = synthesize_fiori_metadata_xml(&cfg, &app_ref, &notes)
                                .map_err(|e| e.to_string());
                            let _ = tx.send(BgEvent::MetadataSynthesized(res));
                        });
                    }
                });
            });
        }
    }

    fn ui_step_gemini(&mut self, ui: &mut egui::Ui) {
        ui.heading("Step 3 — Google Gemini LLM Key & Live Rule Synthesis (Optional)");
        ui.label("Your API key stays strictly in memory (sent in HTTP header x-goog-api-key only) and is NEVER written into generated Rust binaries.");
        ui.add_space(8.0);

        egui::Grid::new("gemini_cfg_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("Gemini API Key:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.api_key_input)
                        .password(true)
                        .hint_text("AIza... (or set GEMINI_API_KEY env var)")
                        .desired_width(360.0),
                );
                ui.end_row();

                ui.label("Gemini Model:");
                ui.add(egui::TextEdit::singleline(&mut self.gemini_model).desired_width(220.0));
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.label("Custom App Rules / Controller Behavior Prompt:");
        ui.add(
            egui::TextEdit::multiline(&mut self.rules_prompt)
                .hint_text("Example: Hide Approve button when Status == BLOCKED. When DefectCount > 0 set Status to REVIEW_REQUIRED. Generate realistic German & US plant seed rows.")
                .desired_rows(4)
                .desired_width(640.0),
        );

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let can_llm = self.busy_label.is_none()
                && self.report.is_some()
                && !self.api_key_input.trim().is_empty();
            if ui
                .add_enabled(
                    can_llm,
                    egui::Button::new("✨ Enhance Rules & Seed Data with Gemini"),
                )
                .clicked()
                && let Some(report) = self.report.clone()
            {
                self.busy_label =
                    Some("Generating typed rules & seed rows with Gemini...".to_owned());
                let cfg = GeminiConfig {
                    api_key: self.api_key_input.trim().to_owned(),
                    model: self.gemini_model.clone(),
                };
                let instr = self.rules_prompt.clone();
                let base = self.enhancement.clone();
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    let res = enhance_app_with_gemini(&cfg, &report, &instr, base)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(BgEvent::RulesEnhanced(res));
                });
            }
            if ui.button("↻ Recompute Offline Defaults").clicked()
                && let Some(ref report) = self.report
            {
                self.enhancement =
                    deterministic_defaults(report, self.overrides.seed_json.as_deref());
            }
        });

        ui.add_space(10.0);
        ui.group(|ui| {
            ui.label(
                RichText::new(format!(
                    "Active Rule Preview: {} button rule(s), {} data-action rule(s), {} seed rows",
                    self.enhancement.button_rules.len(),
                    self.enhancement.data_action_rules.len(),
                    self.enhancement.seed_rows.len()
                ))
                .strong(),
            );
            for br in &self.enhancement.button_rules {
                ui.label(
                    RichText::new(format!(
                        "• Button '{}': hide={:?}, disable={:?}",
                        br.action_name, br.hide_when, br.disable_when
                    ))
                    .small(),
                );
            }
            for dr in &self.enhancement.data_action_rules {
                ui.label(
                    RichText::new(format!(
                        "• Rule '{}': WHEN {} {} '{}' -> SET {} = '{}'",
                        dr.name,
                        dr.condition.field,
                        dr.condition.op,
                        dr.condition.value,
                        dr.target_field,
                        dr.set_value
                    ))
                    .small(),
                );
            }
            for note in &self.enhancement.notes {
                ui.label(RichText::new(format!("  {note}")).small());
            }
        });
    }

    fn ui_step_build(&mut self, ui: &mut egui::Ui) {
        ui.heading("Step 4 — Toolchain Doctor & Compile Single .exe / WASM");

        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong("Local Toolchain Check:");
                if ui.button("↻ Re-check").clicked() {
                    self.toolchain = ToolchainStatus::detect();
                }
            });
            ui.label(format!(
                "Cargo: {}  |  Windows GNU Target: {}  |  MinGW GCC: {}  |  WASM Target: {}  |  Trunk: {}",
                self.toolchain.cargo_version.as_deref().unwrap_or("Missing"),
                self.toolchain.has_windows_gnu_target,
                self.toolchain.has_mingw_gcc,
                self.toolchain.has_wasm_target,
                self.toolchain.trunk_version.as_deref().unwrap_or("Missing"),
            ));
        });

        ui.add_space(8.0);
        egui::Grid::new("build_cfg_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Output Crate Directory:");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.output_dir_input).desired_width(360.0),
                    );
                    if ui.button("Browse...").clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_folder()
                    {
                        self.output_dir_input = p.display().to_string();
                    }
                });
                ui.end_row();

                ui.label("Rust Package Name:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.package_name_input).desired_width(240.0),
                );
                ui.end_row();

                ui.label("Optional CARGO_TARGET_DIR cache:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.target_cache_input)
                        .hint_text("Leave empty for <output>/target")
                        .desired_width(360.0),
                );
                ui.end_row();
            });

        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.build_windows_exe, "Build Standalone Windows .exe");
            if !cfg!(windows) {
                ui.checkbox(&mut self.build_native, "Build Linux Native Binary");
            }
            ui.checkbox(&mut self.build_wasm, "Build WebAssembly (Trunk)");
            ui.checkbox(&mut self.release_mode, "Release Mode (--release)");
            ui.checkbox(&mut self.run_tests, "Run Generated Tests");
        });

        ui.add_space(8.0);
        let ready = self.busy_label.is_none()
            && self
                .report
                .as_ref()
                .is_some_and(InspectionReport::has_all_required);

        if ui
            .add_enabled(
                ready,
                egui::Button::new(
                    RichText::new("🚀 Generate Rust Project & Compile")
                        .size(15.0)
                        .strong(),
                ),
            )
            .clicked()
        {
            self.sync_overrides_from_inputs();
            if let Some(report) = self.report.clone() {
                self.build_logs.clear();
                self.last_generated = None;
                self.last_outcome = None;
                self.busy_label =
                    Some("Generating & compiling strongly-typed Rust app...".to_owned());

                let out_dir = PathBuf::from(self.output_dir_input.trim());
                let pkg = (!self.package_name_input.trim().is_empty())
                    .then(|| self.package_name_input.trim().to_owned());
                let svc_url = (!self.service_url_input.trim().is_empty())
                    .then(|| self.service_url_input.trim().to_owned());
                let target_cache = (!self.target_cache_input.trim().is_empty())
                    .then(|| PathBuf::from(self.target_cache_input.trim()));
                let enhancement = self.enhancement.clone();
                let build_win = self.build_windows_exe;
                let build_nat = self.build_native;
                let build_wasm = self.build_wasm;
                let rel = self.release_mode;
                let do_test = self.run_tests;
                let tx = self.tx.clone();

                std::thread::spawn(move || {
                    let result =
                        (|| -> Result<(GeneratedProject, Option<BuildOutcome>), String> {
                            let proj = generate_rust_project(
                                &report,
                                &enhancement,
                                &GenerateOptions {
                                    output_dir: out_dir.clone(),
                                    package_name: pkg,
                                    service_url_override: svc_url,
                                },
                            )
                            .map_err(|e| e.to_string())?;
                            let readme = generated_project_readme(&proj, &proj.output_dir);
                            let _ = fs::write(proj.output_dir.join("README.md"), readme);
                            let _ = tx.send(BgEvent::BuildLog(format!(
                                "Generated crate '{}' at {} ({} files)",
                                proj.package_name,
                                proj.output_dir.display(),
                                proj.files_written.len()
                            )));

                            if do_test {
                                run_generated_tests(
                                    &proj.output_dir,
                                    target_cache.as_deref(),
                                    |line| {
                                        let _ = tx.send(BgEvent::BuildLog(line.to_owned()));
                                    },
                                )
                                .map_err(|e| e.to_string())?;
                            }

                            let outcome = if build_win || build_nat || build_wasm {
                                let res = build_generated_project(
                                    &BuildOptions {
                                        project_dir: proj.output_dir.clone(),
                                        package_name: proj.package_name.clone(),
                                        target_cache_dir: target_cache,
                                        build_native: build_nat,
                                        build_windows_exe: build_win,
                                        build_wasm,
                                        release_mode: rel,
                                    },
                                    |line| {
                                        let _ = tx.send(BgEvent::BuildLog(line.to_owned()));
                                    },
                                )
                                .map_err(|e| e.to_string())?;
                                Some(res)
                            } else {
                                None
                            };

                            Ok((proj, outcome))
                        })();

                    let _ = tx.send(BgEvent::BuildDone(result));
                });
            }
        }

        if let Some(ref outcome) = self.last_outcome {
            ui.add_space(6.0);
            ui.group(|ui| {
                ui.label(
                    RichText::new("Build Artifacts Ready:")
                        .strong()
                        .color(Color32::from_rgb(35, 134, 54)),
                );
                if let Some(ref exe) = outcome.windows_exe_path {
                    ui.label(format!("Windows .exe: {}", exe.display()));
                }
                if let Some(ref nat) = outcome.native_bin_path {
                    ui.label(format!("Native binary: {}", nat.display()));
                }
                if let Some(ref wasm) = outcome.wasm_dist_dir {
                    ui.label(format!("WebAssembly bundle: {}", wasm.display()));
                }
            });
        }

        ui.add_space(8.0);
        ui.label(RichText::new("Build Console").strong());
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let text = self.build_logs.join("\n");
                ui.add(
                    egui::TextEdit::multiline(&mut text.as_str())
                        .code_editor()
                        .desired_width(f32::INFINITY),
                );
            });
    }
}

fn install_horizon_themes(ctx: &egui::Context) {
    let mut light = egui::Visuals::light();
    light.panel_fill = Color32::from_rgb(245, 246, 247);
    light.window_fill = Color32::WHITE;
    light.hyperlink_color = Color32::from_rgb(0, 112, 242);
    light.selection.bg_fill = Color32::from_rgb(209, 232, 255);
    light.selection.stroke = Stroke::new(1.0, Color32::from_rgb(0, 112, 242));
    light.widgets.inactive.corner_radius = CornerRadius::same(6);
    light.widgets.hovered.corner_radius = CornerRadius::same(6);
    light.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals_of(egui::Theme::Light, light);

    let mut dark = egui::Visuals::dark();
    dark.panel_fill = Color32::from_rgb(18, 23, 28);
    dark.window_fill = Color32::from_rgb(28, 34, 41);
    dark.hyperlink_color = Color32::from_rgb(77, 177, 255);
    dark.selection.bg_fill = Color32::from_rgb(18, 59, 98);
    dark.selection.stroke = Stroke::new(1.0, Color32::from_rgb(77, 177, 255));
    dark.widgets.inactive.corner_radius = CornerRadius::same(6);
    dark.widgets.hovered.corner_radius = CornerRadius::same(6);
    dark.widgets.active.corner_radius = CornerRadius::same(6);
    ctx.set_visuals_of(egui::Theme::Dark, dark);
}

fn main() -> eframe::Result<()> {
    env_logger::init();
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 780.0])
            .with_min_inner_size([860.0, 580.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Rust Fiori Generator — SAPUI5 / OData to Native .exe & WASM",
        native_options,
        Box::new(|cc| Ok(Box::new(GeneratorWizardApp::new(cc)))),
    )
}
