//! Contextual controls for the PivotTable intersecting this window's selection.

use egui::{Context, Id, Popup, Response, Ui};
use gridcraft_engine::core::{CellRef, RangeRef};
use gridcraft_engine::model::{PivotField, PivotLayout, PivotTable};
use serde_json::{Value, json};
use std::sync::Arc;

use super::contextual::{report_range, selected_pivot};
use super::controls::{act, control_keytip, invoke, popup_command, sep};
use crate::SheetApp;
use crate::icons::Icon;
use crate::widgets::{big_button, small_button, small_toggle_button};

pub(crate) const ANALYZE: &str = "PivotTable Analyze";
pub(crate) const DESIGN: &str = "PivotTable Design";

fn field_list_id(app: &SheetApp) -> Id {
    Id::unique(("gridcraft.pivot_field_list_hidden", app.session.active_window()))
}

pub(crate) fn field_list_enabled(app: &SheetApp, ctx: &Context) -> bool {
    !ctx.data(|data| data.get_temp(field_list_id(app)).unwrap_or(false))
}

fn activated(app: &mut SheetApp, ui: &Ui, response: &Response, target: &str) -> bool {
    control_keytip(app, ui, response, target);
    let keyed = invoke(app, target);
    response.enabled() && (response.clicked() || keyed)
}

fn close_menu(ui: &mut Ui, button: &Response) {
    ui.close();
    button.request_focus();
    ui.input_mut(|input| {
        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
        input.consume_key(egui::Modifiers::NONE, egui::Key::Space);
    });
}

pub(super) fn analyze(app: &mut SheetApp, ui: &mut Ui) {
    let Some(pivot) = selected_pivot(app) else { return };
    let id = pivot.id;
    let report = report_range(pivot);
    let anchor = pivot.anchor;
    let lang = app.ui.language;
    let options = ui
        .vertical(|ui| {
            ui.label(lang.tr("PivotTable Name:"));
            ui.add_sized([116.0, 18.0], egui::Label::new(&pivot.name).truncate()).on_hover_text(&pivot.name);
            small_button(ui, Icon::Settings, "PivotTable Options", "PivotTable Options", false)
        })
        .inner;
    if activated(app, ui, &options, "pivot.options") {
        app.open_dialog("pivotOptions", json!({}));
    }
    sep(ui);
    active_field(app, ui, id);
    sep(ui);
    super::insert::slicer_button(app, ui, Some(id));
    sep(ui);
    let refresh = big_button(ui, Icon::Redo, "Refresh", "Refresh the PivotTable", false);
    if activated(app, ui, &refresh, "pivot.refresh") {
        act(app, "pivot.refresh", json!({"pivot": id}));
    }
    let source = big_button(ui, Icon::Table, "Change Data\nSource", "Change Data Source", false);
    if activated(app, ui, &source, "pivot.changeSource") {
        app.open_dialog("pivotChangeSource", json!({}));
    }
    sep(ui);
    let chart = big_button(ui, Icon::Chart, "PivotChart", "Insert PivotChart", false);
    if activated(app, ui, &chart, "insert.pivotChart") {
        act(app, "insert.pivotChart", json!({"pivot": id}));
    }
    sep(ui);
    ui.vertical(|ui| {
        let select = small_button(ui, Icon::PivotTable, "Select Entire PivotTable", "Select Entire PivotTable", false);
        if activated(app, ui, &select, "pivot.selectReport") {
            act(app, "selection.set", json!({"range": report.a1()}));
        }
        field_list(app, ui, anchor, report);
        let delete = small_button(ui, Icon::Delete, "Delete PivotTable", "Clear the report and remove the PivotTable", false);
        if activated(app, ui, &delete, "pivot.delete") {
            act(app, "pivot.delete", json!({"pivot": id}));
        }
    });
}

/// A field can show or hide detail only when it has another field beneath it on that axis.
fn parent_fields(pivot: &PivotTable) -> impl Iterator<Item = &PivotField> {
    pivot.rows.iter().take(pivot.rows.len().saturating_sub(1)).chain(pivot.columns.iter().take(pivot.columns.len().saturating_sub(1)))
}

fn active_field(app: &mut SheetApp, ui: &mut Ui, id: u32) {
    let expand_keyed = invoke(app, "pivot.expand");
    let collapse_keyed = invoke(app, "pivot.collapse");
    let Some(pivot) = selected_pivot(app) else { return };
    let lang = app.ui.language;
    let field_id = ui.scope_id().with(("pivot_active_field", app.session.active_window(), id));
    let saved = ui.data(|data| data.get_temp::<Arc<str>>(field_id));
    let initial = saved.as_deref().and_then(|name| parent_fields(pivot).find(|f| f.source_col == name)).or_else(|| parent_fields(pivot).next());
    let mut selected = initial;
    let enabled = selected.is_some();
    let (expand, collapse) = ui
        .vertical(|ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.horizontal(|ui| {
                    let label = ui.label(lang.tr("Active Field:"));
                    egui::ComboBox::from_id_salt("pivot_active_field")
                        .width(112.0)
                        .selected_text(selected.map_or(lang.tr("No group fields"), PivotField::header))
                        .show_ui(ui, |ui| {
                            for field in parent_fields(pivot) {
                                ui.selectable_value(&mut selected, Some(field), field.header());
                            }
                        })
                        .response
                        .labelled_by(label.id);
                });
                let expand = small_button(ui, Icon::Plus, "Expand Entire Field", "Expand all items in the active field", false);
                let collapse = small_button(ui, Icon::Minus, "Collapse Entire Field", "Collapse all items in the active field", false);
                (expand, collapse)
            })
            .inner
        })
        .inner;
    if enabled {
        control_keytip(app, ui, &expand, "pivot.expand");
        control_keytip(app, ui, &collapse, "pivot.collapse");
    }
    if let Some(field) = selected {
        if initial.is_some_and(|initial| initial.source_col != field.source_col) {
            ui.data_mut(|data| data.insert_temp(field_id, Arc::<str>::from(field.source_col.as_str())));
        }
        let collapse = collapse.clicked() || collapse_keyed;
        if expand.clicked() || expand_keyed || collapse {
            act(app, "pivot.collapse", json!({"pivot": id, "field": field.source_col, "collapse": collapse}));
        }
    }
}

fn field_list(app: &mut SheetApp, ui: &mut Ui, anchor: CellRef, report: RangeRef) {
    let state_id = field_list_id(app);
    let enabled = field_list_enabled(app, ui.ctx());
    let Some(active) = app.session.active().map(|doc| doc.selection.active) else { return };
    let inside = active == anchor || report.contains(active);
    let on = enabled && inside;
    let button = small_toggle_button(ui, Icon::Table, "Field List", "Show or hide the PivotTable Fields pane", on);
    if !activated(app, ui, &button, "pivot.fieldList") {
        return;
    }
    if !inside {
        // The existing pane follows the active cell. Move it into the selected part of the
        // report without replacing the selection that made the contextual ribbon appear.
        let Some(doc) = app.session.active() else { return };
        if let Some(cell) = doc
            .selection
            .ranges
            .iter()
            .rev()
            .find_map(|range| report.intersection(range).map(|r| r.start).or_else(|| range.contains(anchor).then_some(anchor)))
        {
            act(app, "selection.set", json!({"range": doc.selection.a1(), "active": cell.a1()}));
        }
    }
    ui.data_mut(|data| data.insert_temp(state_id, on));
}

struct LayoutMenu {
    command: &'static str,
    label: &'static str,
    icon: Icon,
    param: &'static str,
    options: &'static [(&'static str, &'static str)],
}

const SUBTOTALS: LayoutMenu = LayoutMenu {
    command: "pivot.subtotals",
    label: "Subtotals",
    icon: Icon::Subtotal,
    param: "mode",
    options: &[("none", "Do Not Show Subtotals"), ("top", "Show Subtotals at Top of Group"), ("bottom", "Show Subtotals at Bottom of Group")],
};

const GRAND_TOTALS: LayoutMenu = LayoutMenu {
    command: "pivot.grandTotals",
    label: "Grand Totals",
    icon: Icon::Sum,
    param: "mode",
    options: &[
        ("off", "Off for Rows and Columns"),
        ("on", "On for Rows and Columns"),
        ("rows", "On for Rows Only"),
        ("columns", "On for Columns Only"),
    ],
};

const REPORT_LAYOUT: LayoutMenu = LayoutMenu {
    command: "pivot.reportLayout",
    label: "Report Layout",
    icon: Icon::PageLayout,
    param: "layout",
    options: &[("compact", "Show in Compact Form"), ("outline", "Show in Outline Form"), ("tabular", "Show in Tabular Form")],
};

impl LayoutMenu {
    fn show(&self, app: &mut SheetApp, ui: &mut Ui, id: u32, current: &str) {
        let button = big_button(ui, self.icon, self.label, self.label, true);
        control_keytip(app, ui, &button, self.command);
        let keyed = invoke(app, self.command);
        let lang = app.ui.language;
        let picked = Popup::menu(&button)
            .open_memory(popup_command(keyed, button.clicked()))
            .show(|ui| {
                for &(value, label) in self.options {
                    let response = ui.selectable_label(value == current, lang.tr(label));
                    if keyed && value == current {
                        response.request_focus();
                    }
                    if response.clicked() {
                        close_menu(ui, &button);
                        return Some(value);
                    }
                }
                None
            })
            .and_then(|popup| popup.inner);
        if let Some(value) = picked {
            let mut params = json!({"pivot": id});
            params[self.param] = Value::from(value);
            act(app, self.command, params);
        }
    }
}

pub(super) fn design(app: &mut SheetApp, ui: &mut Ui) {
    let Some(pivot) = selected_pivot(app) else { return };
    let id = pivot.id;
    let (subtotals, totals, layout) = (
        if !pivot.subtotals {
            "none"
        } else if pivot.subtotals_top {
            "top"
        } else {
            "bottom"
        },
        match (pivot.grand_totals_rows, pivot.grand_totals_cols) {
            (false, false) => "off",
            (false, true) => "columns",
            (true, false) => "rows",
            (true, true) => "on",
        },
        match pivot.layout {
            PivotLayout::Compact => "compact",
            PivotLayout::Outline => "outline",
            PivotLayout::Tabular => "tabular",
        },
    );
    let headers = pivot.show_headers;
    SUBTOTALS.show(app, ui, id, subtotals);
    GRAND_TOTALS.show(app, ui, id, totals);
    REPORT_LAYOUT.show(app, ui, id, layout);
    sep(ui);
    let header_button = small_toggle_button(ui, Icon::Header, "Show Headers", "Show or hide row and column headers", headers);
    if activated(app, ui, &header_button, "pivot.layout") {
        act(app, "pivot.layout", json!({"pivot": id, "showHeaders": !headers}));
    }
    sep(ui);
    style_gallery(app, ui, id);
}

fn style_gallery(app: &mut SheetApp, ui: &mut Ui, id: u32) {
    let button = big_button(ui, Icon::FormatTable, "PivotTable\nStyles", "PivotTable Styles", true);
    control_keytip(app, ui, &button, "pivot.style");
    let keyed = invoke(app, "pivot.style");
    let lang = app.ui.language;
    let Some(pivot) = selected_pivot(app) else { return };
    let chosen = Popup::menu(&button)
        .open_memory(popup_command(keyed, button.clicked()))
        .show(|ui| {
            let mut focus = None;
            for family in ["Light", "Medium", "Dark"] {
                ui.label(lang.tr(family));
                for first in [1, 8, 15, 22] {
                    let picked = ui
                        .horizontal(|ui| {
                            for number in first..first + 7 {
                                let style = format!("PivotStyle{family}{number}");
                                let current = pivot.style == style;
                                let response = ui.selectable_label(current, format!("{} {number}", lang.tr(family))).on_hover_text(&style);
                                if keyed && (current || focus.is_none()) {
                                    focus = Some(response.id);
                                }
                                if response.clicked() {
                                    return Some(style);
                                }
                            }
                            None
                        })
                        .inner;
                    if picked.is_some() {
                        close_menu(ui, &button);
                        return picked;
                    }
                }
            }
            if let Some(id) = focus {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            None
        })
        .and_then(|popup| popup.inner);
    if let Some(style) = chosen {
        act(app, "pivot.style", json!({"pivot": id, "style": style}));
    }
}
