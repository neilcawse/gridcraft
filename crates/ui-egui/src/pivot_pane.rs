//! The PivotTable Fields task pane: shown on the right when the active cell is in a pivot
//! report. Fields can be dragged or placed using menus. Everything runs `pivot.*` commands.

use egui::{Ui, vec2};
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::i18n;
use crate::theme::{self, Tokens};

mod field_layout;
use field_layout::FieldLayout;

/// Whether the active cell is inside a pivot report (so the pane should show).
pub fn active_pivot(app: &SheetApp) -> Option<String> {
    let d = app.session.active()?;
    let sh = d.wb.active()?;
    let a = d.selection.active;
    sh.pivots.iter().find(|p| p.last_range.is_some_and(|r| r.contains(a)) || p.anchor == a).map(|p| p.name.clone())
}

/// Draws the PivotTable Fields pane: add/remove fields, move them between areas, sort/group/value settings, refresh, calculated field and report layout.
pub fn show(app: &mut SheetApp, ui: &mut Ui) {
    let Some(name) = active_pivot(app) else { return };
    let t = Tokens::get(ui.ctx());
    let lang = i18n::current(ui.ctx());
    let Some(key) = app.session.active().map(|d| (d.uid, d.revision, name.clone())) else { return };
    if app.grid.pivot_fields.as_ref().is_none_or(|(k, _)| *k != key) {
        let info = match app.session.run("pivot.fields", json!({"pivot": name})) {
            Ok(v) => v,
            Err(_) => return,
        };
        app.grid.pivot_fields = Some((key, info));
    }
    let Some((_, info)) = app.grid.pivot_fields.clone() else { return };
    let Some(pivot_id) = info["id"].as_u64().and_then(|id| u32::try_from(id).ok()) else { return };
    let Some(d) = app.session.active() else { return };
    let layout = FieldLayout::new(&name, &info, egui::Id::unique(("pivot_fields_drag", d.uid, d.revision, d.wb.active_sheet(), pivot_id)));
    egui::Panel::right("pivot_pane").default_size(280.0).resizable(true).frame(egui::Frame::NONE.fill(t.ribbon).inner_margin(10)).show(ui, |ui| {
        ui.label(egui::RichText::new(lang.tr("PivotTable Fields")).font(theme::ui_bold(15.0)));
        ui.label(egui::RichText::new(lang.tr("Choose fields to add to report:")).small().color(t.text_dim));
        ui.add_space(4.0);
        egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).id_salt("pv_fields").show(ui, |ui| {
            for f in layout.fields() {
                let Some(fname) = f["name"].as_str() else { continue };
                let mut on = f["areas"].as_array().is_some_and(|a| !a.is_empty());
                let numeric = f["numeric"].as_bool().unwrap_or(false);
                let calculated = f["calculated"].as_bool() == Some(true);
                let r = ui
                    .horizontal(|ui| {
                        if !calculated {
                            field_filter_button(app, ui, pivot_id, fname, &info["filters"]);
                        }
                        layout.add_menu(app, ui, fname, calculated);
                        ui.checkbox(&mut on, egui::RichText::new(fname).font(theme::ui_font(13.0)))
                    })
                    .inner;
                layout.drag_list_field(ui, &r, fname, calculated);
                if r.changed() {
                    let res = if on {
                        app.run("pivot.addField", json!({"pivot": name, "field": fname, "area": if numeric { "values" } else { "rows" }}))
                    } else {
                        app.run("pivot.removeField", json!({"pivot": name, "field": fname}))
                    };
                    if let Err(e) = res {
                        app.message = Some(("PivotTable".into(), crate::clean_error(&e)));
                    }
                }
                let samples: Vec<&str> = f["samples"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
                r.on_hover_text(samples.join(", "));
            }
        });
        ui.separator();
        ui.label(egui::RichText::new(lang.tr("Drag fields or use their menus to arrange the report:")).small().color(t.text_dim));
        layout.show_wells(app, ui);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(lang.tr("Refresh")).clicked() {
                app.run_or_alert("pivot.refresh", json!({"pivot": name}));
            }
            if ui.button(lang.tr("Calculated Field…")).clicked() {
                app.run_or_alert("pivot.calculatedField", json!({"pivot": name}));
            }
            egui::ComboBox::from_id_salt("pv_layout")
                .selected_text(lang.tr("Report Layout"))
                .show_ui(ui, |ui| {
                    for (l, v) in [("Compact", "compact"), ("Outline", "outline"), ("Tabular", "tabular")] {
                        if ui.button(lang.tr(l)).clicked() {
                            app.run_or_alert("pivot.layout", json!({"pivot": name, "layout": v}));
                        }
                    }
                })
                .response
                .accessible_name(lang.tr("Report Layout"));
        });
    });
}

fn field_filter_button(app: &mut SheetApp, ui: &mut Ui, pivot: u32, field: &str, filters: &Json) {
    let lang = i18n::current(ui.ctx());
    let active = filters.as_array().is_some_and(|filters| {
        filters.iter().any(|f| f["field"].as_str().is_some_and(|name| name.eq_ignore_ascii_case(field)) && f["selected"].is_array())
    });
    let label = format!("{}: {field}", lang.tr(if active { "Filtered" } else { "Filter" }));
    let button = ui.add_sized(vec2(20.0, 20.0), egui::Button::new(()).selected(active));
    let icon = if active { crate::icons::Icon::Filter } else { crate::icons::Icon::Chevron };
    crate::icons::paint(ui.painter(), button.rect.shrink(3.0), icon, ui.visuals().text_color());
    let button = button.on_hover_text(&label).accessible_name(label);
    if button.clicked() {
        crate::pivot_filter::open(app, pivot, vec![field.to_owned()], button.rect);
    }
}
