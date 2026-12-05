//! Hit targets for the filter controls on a rendered PivotTable report.

use std::collections::HashMap;

use gridcraft_engine::model::{PivotField, PivotLayout, PivotTable};

use super::{CellRef, Geo, Rect, Sheet, Value, pos2, vec2};

#[derive(Clone, Copy)]
pub(crate) enum Fields<'a> {
    One(&'a str),
    Axis(&'a [PivotField]),
}

impl<'a> Fields<'a> {
    pub(super) fn names(self) -> impl Iterator<Item = &'a str> {
        let (one, axis) = match self {
            Self::One(field) => (Some(field), &[][..]),
            Self::Axis(fields) => (None, fields),
        };
        one.into_iter().chain(axis.iter().map(|f| f.source_col.as_str()))
    }
}

pub(crate) struct Button<'a> {
    pub(super) pivot: u32,
    pub(super) fields: Fields<'a>,
    pub(super) active: bool,
}

pub(crate) type Buttons<'a> = HashMap<CellRef, Button<'a>>;

pub(crate) fn on_sheet(sh: &Sheet) -> Buttons<'_> {
    let mut buttons = Buttons::new();
    for pivot in &sh.pivots {
        add_buttons(sh, pivot, &mut buttons);
    }
    buttons
}

fn has_caption(sh: &Sheet, cell: CellRef, caption: &str) -> bool {
    matches!(sh.value_ref(cell), Some(Value::Text(text)) if text.eq_ignore_ascii_case(caption)
        || ((!text.is_ascii() || !caption.is_ascii()) && text.to_lowercase() == caption.to_lowercase()))
}

fn add_buttons<'a>(sh: &Sheet, pivot: &'a PivotTable, buttons: &mut Buttons<'a>) {
    let Some(area) = pivot.last_range else { return };
    let (r, c) = (area.start.row, area.start.col);
    let mut add = |cell, fields: Fields<'a>| {
        if area.contains(cell) {
            let active = fields.names().any(|field| crate::pivot_filter::selection(&pivot.filters, field).is_some());
            buttons.insert(cell, Button { pivot: pivot.id, fields, active });
        }
    };
    let axes = |field: &str| pivot.rows.iter().chain(&pivot.columns).any(|axis| axis.source_col.eq_ignore_ascii_case(field));
    // The renderer writes page filters in its first two columns, then one blank row. Check the
    // saved report's captions so unused source fields and differing imported layouts do not
    // turn data cells into filter buttons.
    let mut body = r;
    for filter in pivot.filters.iter().filter(|f| !f.hidden && !axes(&f.source_col)) {
        if !area.contains(CellRef::new(body, c + 1)) || !has_caption(sh, CellRef::new(body, c), &filter.source_col) {
            continue;
        }
        add(CellRef::new(body, c + 1), Fields::One(&filter.source_col));
        body += 1;
    }
    if body != r {
        body += 1;
    }
    if pivot.show_headers {
        add_axis_buttons(sh, pivot, body, c, add);
    }
}

fn add_axis_buttons<'a>(sh: &Sheet, pivot: &'a PivotTable, body: u32, col: u32, mut add: impl FnMut(CellRef, Fields<'a>)) {
    // These are the caption slots written by engine pivot::compute::write_headers. The
    // report body can begin below its anchor when page filters don't fit above it.
    let compact = pivot.layout == PivotLayout::Compact;
    let on_rows = pivot.values_on_rows && pivot.values.len() > 1;
    let row_levels = pivot.rows.len() as u32 + u32::from(on_rows);
    let mut row_header = body;
    if let Some(first) = pivot.columns.first() {
        let label_cols = if compact { 1 } else { row_levels.max(1) };
        let cell = CellRef::new(body, col + label_cols);
        let caption = if compact { pivot.col_header_caption.as_deref().unwrap_or("Column Labels") } else { first.header() };
        if has_caption(sh, cell, caption) {
            add(cell, Fields::Axis(&pivot.columns));
        }
        row_header += pivot.columns.len() as u32 + u32::from(pivot.values.len() > 1 && !on_rows);
    } else if !compact && (pivot.values.len() == 1 && pivot.classic_layout || pivot.values.len() > 1 && !on_rows && pivot.show_values_row) {
        row_header += 1;
    }
    if pivot.rows.is_empty() {
        return;
    }
    if compact {
        let cell = CellRef::new(row_header, col);
        if has_caption(sh, cell, pivot.row_header_caption.as_deref().unwrap_or("Row Labels")) {
            add(cell, Fields::Axis(&pivot.rows));
        }
    } else {
        let values_at = pivot.values_position.unwrap_or(pivot.rows.len());
        for (i, field) in pivot.rows.iter().enumerate() {
            let cell = CellRef::new(row_header, col + i as u32 + u32::from(on_rows && i >= values_at));
            if has_caption(sh, cell, field.header()) {
                add(cell, Fields::One(&field.source_col));
            }
        }
    }
}

pub(super) fn rect(geo: &Geo, sh: &Sheet, cell: CellRef) -> Option<Rect> {
    let r = geo.cell_rect(sh, cell);
    let pad = 2.0 * geo.z;
    let s = (r.height().min(r.width()) - 2.0 * pad).min(18.0);
    (s >= 6.0).then(|| Rect::from_min_size(pos2(r.right() - s - pad, r.bottom() - s - pad), vec2(s, s)))
}

#[cfg(test)]
mod tests {
    use egui::Vec2;
    use gridcraft_engine::Session;
    use serde_json::json;

    use super::{CellRef, Geo, Rect, on_sheet, pos2, rect};

    #[test]
    fn filter_buttons_follow_the_rendered_report_and_active_fields() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute(
            "range.setValues",
            json!({"range": "A1", "values": [
                ["Region", "Quarter", "Café", "Sales"], ["East", "Q1", "Web", 2], ["West", "Q2", "Store", 3]
            ]}),
        )
        .unwrap();
        s.execute(
            "insert.pivotTable",
            json!({
                "source": "Sheet1!A1:D3", "destination": "Sheet1!F2", "rows": ["Region"],
                "columns": ["Quarter"], "filters": ["Café"], "values": ["Sales"]
            }),
        )
        .unwrap();
        s.execute("pivot.filter", json!({"field": "Quarter", "selected": ["Q1"]})).unwrap();
        // An imported field may use different casing from the saved grid caption.
        let wb = std::sync::Arc::make_mut(&mut s.active_mut().unwrap().wb);
        wb.sheet_mut(0).unwrap().pivots[0].filters.iter_mut().find(|f| f.source_col == "Café").unwrap().source_col = "CAFÉ".into();
        let sh = s.active().unwrap().wb.active().unwrap();
        let geo = Geo::new(sh, Rect::from_min_max(pos2(0.0, 0.0), pos2(900.0, 500.0)), Vec2::ZERO);
        let buttons = on_sheet(sh);
        for (at, field, active) in [("G2", "CAFÉ", false), ("G4", "Quarter", true), ("F5", "Region", false)] {
            let cell = CellRef::parse(at).unwrap();
            let b = &buttons[&cell];
            assert_eq!(b.fields.names().collect::<Vec<_>>(), [field]);
            assert_eq!(b.active, active, "{field}");
            assert!(geo.cell_rect(sh, cell).contains_rect(rect(&geo, sh, cell).unwrap()));
        }
        assert!(!buttons.contains_key(&CellRef::parse("F2").unwrap()), "the report field label is not the button");
    }
}
