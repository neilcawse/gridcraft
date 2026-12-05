//! Item checklist shared by the worksheet PivotTable headers and the Fields pane.

use std::collections::HashSet;

use egui::{Id, Popup, PopupCloseBehavior, Rect, SetOpenCommand, Ui};
use gridcraft_engine::model::{PivotFilter, PivotTable};
use gridcraft_engine::pivot::{distinct_labels, read_pivot_source};
use serde_json::json;

use crate::SheetApp;

pub(crate) fn selection<'a>(filters: &'a [PivotFilter], field: &str) -> Option<&'a [String]> {
    filters.iter().find(|f| f.source_col.eq_ignore_ascii_case(field))?.selected.as_deref()
}

struct Choice {
    label: String,
    checked: bool,
}

struct Checklist {
    choices: Vec<Choice>,
    visible: Vec<usize>,
    search: String,
}

impl Checklist {
    fn load(app: &SheetApp, pivot: &PivotTable, field: &str) -> Result<Self, String> {
        let d = app.session.active().ok_or("There's no active workbook.")?;
        let src = read_pivot_source(&d.wb, pivot, d.wb.active_sheet())?;
        let col = src.col(field).ok_or("This field is not in the PivotTable source.")?;
        let group = pivot
            .filters
            .iter()
            .find(|f| f.source_col.eq_ignore_ascii_case(field))
            .map_or_else(|| pivot.implied_group(field), |f| pivot.filter_group(f));
        // Match the command limit. Refuse a partial checklist instead of losing hidden items.
        const LIMIT: usize = 100_000;
        let labels = distinct_labels(&d.wb, &src, col, group, LIMIT + 1);
        if labels.len() > LIMIT {
            return Err("This field has too many items to filter from the checklist.".into());
        }
        let selected: Option<HashSet<String>> = selection(&pivot.filters, field).map(|v| v.iter().map(|s| s.to_lowercase()).collect());
        let mut seen = HashSet::new();
        let choices: Vec<_> = labels
            .into_iter()
            .filter_map(|label| {
                let key = label.to_lowercase();
                let checked = selected.as_ref().is_none_or(|s| s.contains(&key));
                // The command uses display labels, so equivalent labels are one checkbox.
                seen.insert(key).then_some(Choice { label, checked })
            })
            .collect();
        let visible = (0..choices.len()).collect();
        Ok(Self { choices, visible, search: String::new() })
    }

    fn draw(&mut self, ui: &mut Ui, focus: bool) {
        let lang = crate::i18n::current(ui.ctx());
        let search = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(lang.tr("Search")).desired_width(f32::INFINITY));
        if focus {
            search.request_focus();
        }
        if search.changed() {
            let needle = self.search.trim().to_lowercase();
            self.visible.clear();
            self.visible.extend(self.choices.iter().enumerate().filter_map(|(i, c)| c.label.to_lowercase().contains(&needle).then_some(i)));
        }
        let mut all = !self.visible.is_empty() && self.visible.iter().all(|&i| self.choices[i].checked);
        let all_label = if self.search.trim().is_empty() { "(Select All)" } else { "(Select All Search Results)" };
        if ui.add_enabled(!self.visible.is_empty(), egui::Checkbox::new(&mut all, lang.tr(all_label))).changed() {
            for &i in &self.visible {
                self.choices[i].checked = all;
            }
        }
        let row_height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show_rows(ui, row_height, self.visible.len(), |ui, rows| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            for &i in &self.visible[rows] {
                let c = &mut self.choices[i];
                ui.checkbox(&mut c.checked, c.label.as_str());
            }
        });
    }

    fn selected(&self) -> Option<Vec<&str>> {
        (!self.choices.iter().all(|c| c.checked)).then(|| self.choices.iter().filter(|c| c.checked).map(|c| c.label.as_str()).collect())
    }
}

pub(crate) struct Picker {
    place: (u64, u64, usize),
    pivot: u32,
    anchor: Rect,
    fields: Vec<String>,
    field: usize,
    lists: Vec<Option<Result<Checklist, String>>>,
    focus: bool,
}

fn place(app: &SheetApp) -> Option<(u64, u64, usize)> {
    let d = app.session.active()?;
    Some((d.uid, d.revision, d.wb.active_sheet()))
}

pub(crate) fn open(app: &mut SheetApp, pivot: u32, fields: Vec<String>, anchor: Rect) {
    let Some(place) = place(app) else { return };
    if fields.is_empty() || app.editor.is_some() {
        return;
    }
    let lists = (0..fields.len()).map(|_| None).collect();
    app.grid.pivot_filter = Some(Picker { place, pivot, anchor, fields, field: 0, lists, focus: true });
}

#[derive(PartialEq, Eq)]
enum Action {
    KeepOpen,
    Apply,
    Clear,
    Cancel,
}

pub(crate) fn show(app: &mut SheetApp, ui: &Ui) {
    let Some(mut picker) = app.grid.pivot_filter.take() else { return };
    let ctx = ui.ctx();
    let id = Id::unique("pivot_item_filter");
    if place(app) != Some(picker.place) || app.message.is_some() || app.dialog.is_some() || !ctx.input(|i| i.focused) {
        Popup::close_id(ctx, id);
        return;
    }
    let Some(pivot) = app.session.active().and_then(|d| d.wb.active()).and_then(|sh| sh.pivots.iter().find(|p| p.id == picker.pivot)) else {
        Popup::close_id(ctx, id);
        return;
    };
    let first = std::mem::take(&mut picker.focus);
    let action = Popup::new(id, ctx.clone(), picker.anchor, ui.layer_id())
        .width(248.0)
        .open_memory(first.then_some(SetOpenCommand::Bool(true)))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| draw_picker(ui, app, pivot, &mut picker, first))
        .map(|r| r.inner);
    match action {
        Some(Action::Apply | Action::Clear) => {
            Popup::close_id(ctx, id);
            let selected = if action == Some(Action::Apply) {
                picker.lists[picker.field].as_ref().and_then(|r| r.as_ref().ok()).and_then(Checklist::selected)
            } else {
                None
            };
            app.run_or_alert("pivot.filter", json!({"pivot": picker.pivot, "field": picker.fields[picker.field], "selected": selected}));
        }
        Some(Action::KeepOpen) if Popup::is_id_open(ctx, id) => app.grid.pivot_filter = Some(picker),
        _ => Popup::close_id(ctx, id),
    }
}

fn draw_picker(ui: &mut Ui, app: &SheetApp, pivot: &PivotTable, picker: &mut Picker, first: bool) -> Action {
    let lang = crate::i18n::current(ui.ctx());
    ui.label(egui::RichText::new(lang.tr("Filter")).strong());
    if picker.fields.len() == 1 {
        ui.label(&picker.fields[0]);
    } else {
        // egui keeps only one memory popup per viewport; opening a ComboBox would close this picker.
        egui::CollapsingHeader::new(format!("{}: {}", lang.tr("Field"), picker.fields[picker.field])).id_salt("pivot_filter_field").show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(108.0).show(ui, |ui| {
                for (i, field) in picker.fields.iter().enumerate() {
                    ui.radio_value(&mut picker.field, i, field);
                }
            });
        });
    }
    let field = &picker.fields[picker.field];
    let list = picker.lists[picker.field].get_or_insert_with(|| Checklist::load(app, pivot, field));
    let can_apply = match list {
        Ok(checks) => {
            checks.draw(ui, first);
            checks.choices.iter().any(|c| c.checked)
        }
        Err(error) => {
            ui.label(error.as_str());
            false
        }
    };
    ui.separator();
    ui.horizontal(|ui| {
        let clear = ui.add_enabled(selection(&pivot.filters, field).is_some(), egui::Button::new(lang.tr("Clear Filter")));
        let apply = ui.add_enabled(can_apply, egui::Button::new(lang.tr("OK")));
        let cancel = ui.button(lang.tr("Cancel"));
        if clear.clicked() {
            Action::Clear
        } else if apply.clicked() {
            Action::Apply
        } else if cancel.clicked() {
            Action::Cancel
        } else {
            Action::KeepOpen
        }
    })
    .inner
}
