use egui::{Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Vec2};

use crate::theme::HorizonPalette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhatsNewAction {
    CreatePlanned,
    CreateUnplanned,
    OpenFirstObjectPage,
    ToggleInspector,
}

struct FeatureHighlight<'a> {
    badge: &'a str,
    title: &'a str,
    subtitle: &'a str,
    bullets: &'a [&'a str],
}

const FEATURES: &[FeatureHighlight<'_>] = &[
    FeatureHighlight {
        badge: "PLANNED & UNPLANNED",
        title: "01 · Planned & Unplanned Inspection Characteristics (+ Create & + Unplanned)",
        subtitle: "Add reusable master inspection criteria or ad-hoc shop-floor characteristics on the fly.",
        bullets: &[
            "Click \"+ Create\" to author reusable Master Inspection Characteristics (DIM-*, MECH-*, VIS-*) with target values, LSL/USL tolerances, measurement units, and catalog sets.",
            "Click \"+ Unplanned\" (or switch mode inside the dialog) to record ad-hoc Unplanned Inspection Characteristics (UNPL-*) during lot execution with Origin badging.",
            "Includes full EDM type validation (Edm.Decimal, Edm.Int32, Edm.Boolean, Edm.Date) and duplicate key protection.",
        ],
    },
    FeatureHighlight {
        badge: "UI.SelectionFields",
        title: "02 · Dynamic Filter Bar & Instant Global Search",
        subtitle: "Every filter input is generated dynamically from OData CSDL annotations — zero hardcoded fields.",
        bullets: &[
            "Compiles <Annotation Term=\"UI.SelectionFields\"> directly into interactive filters for Plant, Type, Release Status, and Inspection Method.",
            "Combine field filters with the global Search box across all 20 properties and see exact millisecond query execution timing in the status footer.",
            "On live OData endpoints, queries translate automatically into $filter=contains(...) and $search query strings.",
        ],
    },
    FeatureHighlight {
        badge: "Common.ValueList",
        title: "03 · Metadata-Driven Value Helps (Plant & Inspection Method)",
        subtitle: "Searchable F4 lookup modals bound straight from Common.ValueList annotations.",
        bullets: &[
            "Click \"...\" next to Plant (1010 Walldorf, 1710 Palo Alto, 2010 Shanghai, 3010 Tokyo) or Inspection Method (M-CALIPER, M-MICROM, M-CMM-3D, M-VISUAL, M-TENSILE, M-HARDNESS).",
            "Value Helps work identically across the List Report Filter Bar, Object Page inline Edit mode, and the Create / Unplanned dialogs.",
            "Displays ValueListParameterDisplayOnly columns (Plant Name, Country, Instrument Category) alongside the bound key.",
        ],
    },
    FeatureHighlight {
        badge: "UI.DataFieldForAction",
        title: "04 · Bound OData V4 Actions (Release & New Version)",
        subtitle: "Execute lifecycle transitions from either the List Report toolbar or Object Page header.",
        bullets: &[
            "\"Release\" (ReleaseCharacteristic) promotes In Preparation or Blocked characteristics to Released with positive green semantic criticality and bumps the ETag.",
            "\"New Version\" (CreateNewVersion) clones any characteristic into the next sequential 6-digit version (000002, 000003, ...) in In Preparation state.",
            "On live OData V4 services, bound actions dispatch POST requests with composite OData key predicates.",
        ],
    },
    FeatureHighlight {
        badge: "UI.Facets & SPC",
        title: "05 · Dynamic Object Page Facets, ETag Concurrency & SPC Band",
        subtitle: "Drill down into any row to inspect, edit, and validate quantitative tolerance bands.",
        bullets: &[
            "Renders UI.Facets -> UI.FieldGroup sections dynamically: General Data, Quantitative Tolerances (SPC), and Inspection Method & Catalogs.",
            "Switch to Edit mode for typed inline editing (including checkboxes for booleans and Value Help pickers) with optimistic W/\"vN\" ETag versioning.",
            "Quantitative characteristics display a live Specification Band gauge showing nominal Target position between LSL and USL.",
        ],
    },
    FeatureHighlight {
        badge: "OData V4 + IR",
        title: "06 · Live OData V4 Connector & Built-In CSDL / IR Inspector",
        subtitle: "Inspect the compiled AppBlueprint or point the client at any OData V4 service URL.",
        bullets: &[
            "Click \"Inspect IR / CSDL\" to view compiled entity keys, SelectionFields, LineItem columns, Facets, Bound Actions, Value Helps, and the raw EDMX XML.",
            "Click \"Connect OData...\" to fetch and compile live $metadata XML with None, Basic, or Bearer auth via Windows native TLS or browser fetch().",
            "Switch anytime between SAP Fiori Horizon Morning (Light) and Evening (Dark) themes.",
        ],
    },
];

pub fn render_whats_new_window(
    ctx: &egui::Context,
    open: &mut bool,
    p: &HorizonPalette,
) -> Option<WhatsNewAction> {
    if !*open {
        return None;
    }

    let mut action: Option<WhatsNewAction> = None;
    let mut is_open = *open;
    let mut close_clicked = false;

    egui::Window::new("✨ What's New — Inspection Characteristics in Pure Rust")
        .open(&mut is_open)
        .resizable(true)
        .default_width(720.0)
        .min_width(480.0)
        .show(ctx, |ui| {
            ScrollArea::vertical()
                .id_salt("whats_new_scroll")
                .max_height(520.0)
                .show(ui, |ui| {
                    // Hero Banner
                    Frame::new()
                        .fill(p.neutral_bg)
                        .stroke(Stroke::new(1.5, p.accent))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    "SAP Fiori F2358 (Inspection Characteristics) — Reimagined in Pure Rust!",
                                )
                                .strong()
                                .size(17.0)
                                .color(p.accent),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                "Why this is awesome: Zero Electron, zero WebView2, and zero JavaScript UI overhead. \
                                One native Rust codebase (odata-csdl + odata-ui-ir + odata-client + egui/wgpu) compiles \
                                to both a standalone GPU-accelerated Windows .exe and a WebAssembly browser app!",
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "Nothing in this screen is hardcoded — every filter, column, badge, value help, facet, and action is compiled live at startup from OData V4 $metadata and SAP UI.* / Common.* annotations.",
                                )
                                .small()
                                .color(p.muted_text),
                            );
                            ui.add_space(8.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                for pill in [
                                    "Windows x64 Native",
                                    "WebAssembly Ready",
                                    "4-Crate Architecture",
                                    "CSDL v4 + Fiori Annotations",
                                    "Horizon Light & Dark",
                                ] {
                                    Frame::new()
                                        .fill(p.card_bg)
                                        .stroke(Stroke::new(1.0, p.card_border))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::symmetric(8, 3))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(pill).small().strong());
                                        });
                                }
                            });
                        });

                    ui.add_space(10.0);

                    for feat in FEATURES {
                        Frame::new()
                            .fill(p.card_bg)
                            .stroke(Stroke::new(1.0, p.card_border))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    Frame::new()
                                        .fill(p.positive_bg)
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(7, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(feat.badge)
                                                    .small()
                                                    .strong()
                                                    .color(p.positive_fg),
                                            );
                                        });
                                    ui.label(RichText::new(feat.title).strong().size(14.5));
                                });
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(feat.subtitle).small().color(p.muted_text),
                                );
                                ui.add_space(5.0);
                                for bullet in feat.bullets {
                                    ui.horizontal_top(|ui| {
                                        ui.label(RichText::new("•").strong().color(p.accent));
                                        ui.label(*bullet);
                                    });
                                }
                            });
                        ui.add_space(8.0);
                    }
                });

            ui.separator();
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("+ Add Unplanned Characteristic")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(p.accent),
                    )
                    .clicked()
                {
                    action = Some(WhatsNewAction::CreateUnplanned);
                }
                if ui.button("+ Create Master Characteristic").clicked() {
                    action = Some(WhatsNewAction::CreatePlanned);
                }
                if ui.button("Open Sample Object Page").clicked() {
                    action = Some(WhatsNewAction::OpenFirstObjectPage);
                }
                if ui.button("Toggle IR / CSDL Inspector").clicked() {
                    action = Some(WhatsNewAction::ToggleInspector);
                }
    if ui.button("Close").clicked() {
                    close_clicked = true;
                }
            });
        });

    if action.is_some() || close_clicked {
        *open = false;
    } else {
        *open = is_open;
    }
    action
}
