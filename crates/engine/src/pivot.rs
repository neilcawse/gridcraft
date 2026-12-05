//! PivotTables: reading the source list, grouping and aggregating, laying out the report and
//! writing it onto the sheet as static, styled cells.
//!
//! Behaviour follows Excel's documented PivotTable model (rows/columns/values/filters areas,
//! Compact/Outline/Tabular layouts, subtotals, grand totals, show-values-as); the code and the
//! look (our own palette) are original.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use gridcraft_core::date::datetime_from_serial;
pub use gridcraft_core::quote_sheet;
use gridcraft_core::{CellError, CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value, number_to_text, split_sheet};
use gridcraft_model::{
    Cell, Chart, Color, HAlign, NumFmt, PivotDataCell, PivotDateGroup, PivotField, PivotFilter, PivotFunc, PivotIndexError, PivotItemRef,
    PivotLayout, PivotLookup, PivotRowRole, PivotShowAs, PivotSort, PivotSource, PivotStyleGrid, PivotStyleLayout, PivotTable, PivotValue, Series,
    SlicerCrossFilter, Style, StyleId, Workbook,
};

use crate::pivot_calc::CalcSet;

#[cfg(test)]
mod binding_tests;
mod cached;
mod charts;
mod compute;
mod items;
mod output;
mod style;

#[cfg(test)]
pub use cached::SCENARIO_REFRESH;
pub use charts::{chart_link, chart_series, clear_output, links_to, parse_chart_link};
use compute::compute_from;
pub use compute::{NOT_A_VALUE_CELL, detail_cells, detail_records};
pub use items::{SlicerTile, distinct_labels, func_caption, item_label, slicer_tiles};
use output::cell_style;
#[cfg(test)]
use output::data_cols_exceed_sheet;
pub use output::{CellKind, OutCell, Output, RowKind};
pub use style::{BuiltinPivotLook, builtin_look, parse_pivot_style_name, pivot_cell_style};
/// Largest source block read (cells).
pub const MAX_SOURCE_CELLS: u64 = 10_000_000;
/// Largest report written (cells).
pub const MAX_OUTPUT_CELLS: u64 = 2_000_000;
/// Most fields in the Rows plus Columns areas.
pub const MAX_AXIS_FIELDS: usize = 32;
/// Most fields in the Values area.
pub const MAX_VALUE_FIELDS: usize = 256;
/// Most report value cells a report may have (every one is indexed for GETPIVOTDATA; bigger
/// reports are rejected).
pub const MAX_INDEXED_CELLS: usize = 1_000_000;

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

// ---------------------------------------------------------------- source

/// Where a source list's records come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceAt {
    /// The `range` (header row included) of the `sheet`th sheet.
    Sheet { sheet: usize, range: RangeRef },
    /// A consolidation's ranges, read now.
    Ranges,
    /// The PivotTable's cached records (consolidation ranges or scenarios).
    Cache,
}

/// The source list: header names, per-column number formats and the records.
#[derive(Clone, Debug)]
pub struct Source {
    pub at: SourceAt,
    pub headers: Vec<String>,
    pub formats: Vec<NumFmt>,
    /// Every non-blank value in the column is a number.
    pub numeric: Vec<bool>,
    /// Numeric with a date number format.
    pub dates: Vec<bool>,
    pub rows: Vec<Vec<Value>>,
    /// The sheet row of each record (blank rows are skipped); empty for records not on a sheet.
    pub record_rows: Vec<u32>,
}

impl Source {
    pub fn col(&self, name: &str) -> Option<usize> {
        let sought = name.trim();
        self.headers
            .iter()
            .position(|h| h.eq_ignore_ascii_case(sought))
            .or_else(|| self.headers.iter().position(|h| h.trim().eq_ignore_ascii_case(sought)))
    }
    /// Per record: the column's cell is a number whose own format is a date (Excel caches such
    /// a number as `<d>` and sorts it after errors), and no cell of the column holds that number
    /// with a non-date format: a number in any General cell is a number item, whatever the row
    /// order or report filter. Looks up each distinct style once. All false for records that
    /// aren't on a sheet.
    pub fn date_cells(&self, wb: &Workbook, col: usize) -> Vec<bool> {
        let SourceAt::Sheet { sheet, range } = self.at else { return vec![false; self.rows.len()] };
        let (Some(sh), Ok(off)) = (wb.sheet(sheet), u32::try_from(col)) else {
            return vec![false; self.rows.len()];
        };
        let c = range.start.col + off;
        let mut memo: HashMap<StyleId, bool> = HashMap::new();
        let mut dates: Vec<bool> = self
            .rows
            .iter()
            .zip(&self.record_rows)
            .map(|(rec, &row)| {
                rec.get(col).is_some_and(Value::is_number)
                    && *memo
                        .entry(sh.style_id(CellRef::new(row, c)))
                        .or_insert_with_key(|id| crate::display::number_format(wb.styles.get(*id).num_fmt.as_str()).is_date())
            })
            .collect();
        if !dates.contains(&true) {
            return dates;
        }
        let number = |rec: &Vec<Value>| match rec.get(col) {
            Some(Value::Number(n)) => Some(n.to_bits()),
            _ => None,
        };
        let general: HashSet<u64> = dates.iter().zip(&self.rows).filter(|(d, _)| !**d).filter_map(|(_, rec)| number(rec)).collect();
        if !general.is_empty() {
            for (d, rec) in dates.iter_mut().zip(&self.rows) {
                if *d && number(rec).is_some_and(|n| general.contains(&n)) {
                    *d = false;
                }
            }
        }
        dates
    }
}

/// Absolute reference text for a range on a sheet: `Sheet1!$A$1:$E$20`.
pub fn range_text(sheet_name: &str, r: RangeRef) -> String {
    let abs = |c: CellRef| format!("${}${}", gridcraft_core::col_to_letters(c.col), c.row as u64 + 1);
    format!("{}!{}:{}", quote_sheet(sheet_name), abs(r.start), abs(r.end))
}

/// Resolves source text (range, table name or defined name) to (sheet, range including header).
pub fn resolve_source(wb: &Workbook, text: &str, default_sheet: usize) -> Result<(usize, RangeRef), String> {
    resolve_inner(wb, text, default_sheet, 0)
}

/// Resolves the source of `pt`, a PivotTable on the `host`th sheet, to (sheet, range including
/// header): what it stands for ([`Workbook::pivot_source`]: the definition an imported source is
/// bound to, or the one of the same kind that took its place), else its text. The XLSX writer
/// saves the PivotTable from the same definition.
pub fn resolve_pivot(wb: &Workbook, pt: &PivotTable, host: usize) -> Result<(usize, RangeRef), String> {
    match wb.pivot_source(pt, host)?.source {
        PivotSource::Text(text) if pt.binding.unresolved(text) => Err(INVALID.into()),
        PivotSource::Text(text) => resolve_source(wb, text, host),
        PivotSource::Table { sheet, table, .. } => {
            let tb = wb.sheet(sheet).and_then(|s| s.tables.get(table)).ok_or_else(|| INVALID.to_string())?;
            Ok((sheet, table_range(tb)?))
        }
        PivotSource::Name { name, from, .. } => resolve_inner(wb, &name.formula, from, 1),
    }
}

const INVALID: &str = "The reference isn't valid.";

/// A table's source range: its header row and data, not its totals row.
fn table_range(tb: &gridcraft_model::Table) -> Result<RangeRef, String> {
    if !tb.header_row {
        return Err("The table needs a header row to be used as a PivotTable source.".into());
    }
    let end_row = tb.range.end.row.saturating_sub(tb.totals_row as u32).max(tb.range.start.row);
    Ok(RangeRef::new(tb.range.start, CellRef::new(end_row, tb.range.end.col)))
}

fn resolve_inner(wb: &Workbook, text: &str, default_sheet: usize, depth: u32) -> Result<(usize, RangeRef), String> {
    let t = text.trim().trim_start_matches('=').trim();
    if t.is_empty() || depth > 4 {
        return Err(INVALID.into());
    }
    if let Some((si, ti)) = wb.table(t)
        && let Some(tb) = wb.sheet(si).and_then(|s| s.tables.get(ti))
    {
        return Ok((si, table_range(tb)?));
    }
    let (sheet, body) = split_sheet(t);
    if let Some(r) = RangeRef::parse(body) {
        let si = match sheet {
            Some(n) => wb.sheet_index(&n).ok_or_else(|| INVALID.to_string())?,
            None => default_sheet,
        };
        let sh = wb.sheet(si).ok_or_else(|| INVALID.to_string())?;
        let r = if r.is_full_cols() || r.is_full_rows() {
            let used = sh.used_range().ok_or_else(|| INVALID.to_string())?;
            r.intersection(&used).ok_or_else(|| INVALID.to_string())?
        } else {
            r
        };
        return Ok((si, r));
    }
    match sheet {
        // `Data!rData`: the name of sheet `Data` only, never a same-named one of another scope.
        Some(s) => {
            let si = wb.sheet_index(&s).ok_or_else(|| INVALID.to_string())?;
            if let Some(n) = wb.name_in_scope(body, Some(si)) {
                let f = n.formula.clone();
                return resolve_inner(wb, &f, si, depth + 1);
            }
        }
        None => {
            if let Some(n) = wb.name(t, default_sheet) {
                let f = n.formula.clone();
                return resolve_inner(wb, &f, default_sheet, depth + 1);
            }
        }
    }
    Err(INVALID.into())
}

const FIELD_NAME_ERR: &str =
    "The PivotTable field name is not valid. To create a PivotTable, you must use data that is organized as a list with labeled columns.";

/// Reads the source list.
pub fn read_source(wb: &Workbook, text: &str, default_sheet: usize) -> Result<Source, String> {
    read_range(wb, resolve_source(wb, text, default_sheet)?)
}

/// Reads the source list of `pt`, a PivotTable on the `host`th sheet ([`resolve_pivot`]), or, for
/// one made from consolidation ranges or scenarios, its records ([`cached`]).
pub fn read_pivot_source(wb: &Workbook, pt: &PivotTable, host: usize) -> Result<Source, String> {
    pivot_source(wb, pt, host, false)
}

fn pivot_source(wb: &Workbook, pt: &PivotTable, host: usize, reload: bool) -> Result<Source, String> {
    if let Some(c) = &pt.cached {
        return cached::cached_source(wb, host, c, reload);
    }
    read_range(wb, resolve_pivot(wb, pt, host)?)
}

/// Reads the source list in range `r` of the `si`th sheet.
fn read_range(wb: &Workbook, (si, r): (usize, RangeRef)) -> Result<Source, String> {
    let sh = wb.sheet(si).ok_or("The reference isn't valid.")?;
    if r.count() > MAX_SOURCE_CELLS {
        return Err("The source range is too large for a PivotTable.".into());
    }
    let mut headers: Vec<String> = Vec::new();
    // Names taken so far (lower-case), and the next suffix to try for each repeated header, so
    // that thousands of equal headers don't take cubic time.
    let mut taken: HashSet<String> = HashSet::new();
    let mut next_suffix: HashMap<String, usize> = HashMap::new();
    let mut formats = Vec::new();
    let mut cf = crate::cf::CfCache::new();
    for c in r.start.col..=r.end.col {
        let h = crate::display::cell_text_with_cf(wb, si, sh, CellRef::new(r.start.row, c), &mut cf).trim().to_string();
        if h.is_empty() {
            return Err(FIELD_NAME_ERR.into());
        }
        let key = h.to_ascii_lowercase();
        let mut n = h.clone();
        let mut k = next_suffix.get(&key).copied().unwrap_or(2);
        while taken.contains(&n.to_ascii_lowercase()) {
            n = format!("{h}{k}");
            k += 1;
        }
        next_suffix.insert(key, k);
        taken.insert(n.to_ascii_lowercase());
        headers.push(n);
        let fmt =
            if r.end.row > r.start.row { wb.styles.get(sh.style_id(CellRef::new(r.start.row + 1, c))).num_fmt.clone() } else { NumFmt::default() };
        formats.push(fmt);
    }
    let w = headers.len();
    let mut rows = Vec::new();
    let mut record_rows = Vec::new();
    let mut numeric = vec![true; w];
    let mut any = vec![false; w];
    if r.end.row > r.start.row {
        for row in r.start.row + 1..=r.end.row {
            let rec: Vec<Value> = (r.start.col..=r.end.col).map(|c| sh.value(CellRef::new(row, c)).scalar()).collect();
            if rec.iter().all(Value::is_empty) {
                continue;
            }
            for (i, v) in rec.iter().enumerate() {
                if !v.is_empty() {
                    if let Some(a) = any.get_mut(i) {
                        *a = true;
                    }
                    if !v.is_number()
                        && let Some(n) = numeric.get_mut(i)
                    {
                        *n = false;
                    }
                }
            }
            record_rows.push(row);
            rows.push(rec);
        }
    }
    for (n, a) in numeric.iter_mut().zip(any.iter()) {
        *n = *n && *a;
    }
    let dates = numeric.iter().zip(formats.iter()).map(|(n, f)| *n && crate::display::parsed(f.as_str()).is_date()).collect();
    Ok(Source { at: SourceAt::Sheet { sheet: si, range: r }, headers, formats, numeric, dates, rows, record_rows })
}

/// Computes a PivotTable report from the workbook.
pub fn compute(wb: &Workbook, pt: &PivotTable, pivot_sheet: usize) -> Result<Output, String> {
    let src = read_pivot_source(wb, pt, pivot_sheet)?;
    compute_from(wb, pt, &src, None)
}

/// Recomputes a pivot and writes its report. With `replace` false, refuses when the target area
/// holds other data. Returns the written area.
pub fn refresh(wb: &mut Workbook, sheet: usize, idx: usize, replace: bool) -> Result<RangeRef, String> {
    let pt = wb.sheet(sheet).and_then(|s| s.pivots.get(idx)).ok_or("There's no such PivotTable.")?;
    let src = read_pivot_source(wb, pt, sheet)?;
    render_report(wb, sheet, idx, replace, src)
}

/// Explicit Refresh (as opposed to re-rendering after a layout edit).
pub(crate) fn reload(wb: &mut Workbook, sheet: usize, idx: usize, replace: bool) -> Result<usize, String> {
    let pt = wb.sheet(sheet).and_then(|s| s.pivots.get(idx)).ok_or("There's no such PivotTable.")?;
    let src = pivot_source(wb, pt, sheet, true)?;
    let count = src.rows.len();
    render_report(wb, sheet, idx, replace, src)?;
    Ok(count)
}

pub(crate) fn render_report(wb: &mut Workbook, sheet: usize, idx: usize, replace: bool, src: Source) -> Result<RangeRef, String> {
    let pt = wb.sheet(sheet).and_then(|s| s.pivots.get(idx)).cloned().ok_or("There's no such PivotTable.")?;
    let out = compute_from(wb, &pt, &src, None)?;
    let h = out.height().max(1);
    let w = out.width.max(1);
    let k = out.body_offset;
    let origin_row = if pt.anchor.row >= k { pt.anchor.row - k } else { pt.anchor.row };
    let origin = CellRef::new(origin_row, pt.anchor.col);
    let end_row = origin.row as u64 + h as u64 - 1;
    let end_col = origin.col as u64 + w as u64 - 1;
    if end_row >= MAX_ROWS as u64 || end_col >= MAX_COLS as u64 {
        return Err("The PivotTable report will not fit on the sheet. Choose a different location.".into());
    }
    let area = RangeRef::new(origin, CellRef::new(end_row as u32, end_col as u32));
    let sh = wb.sheet(sheet).ok_or("There's no such sheet.")?;
    for (j, other) in sh.pivots.iter().enumerate() {
        if j != idx && other.last_range.is_some_and(|r| r.intersects(&area)) {
            return Err("A PivotTable report cannot overlap another PivotTable report.".into());
        }
    }
    if sh.is_protected() {
        return Err("The cell or chart you're trying to change is on a protected sheet.".into());
    }
    // The source (a consolidation's ranges) may not be under the report.
    let overlaps = |(ssi, sr): (usize, RangeRef)| ssi == sheet && sr.intersects(&area);
    if match &pt.cached {
        None => resolve_pivot(wb, &pt, sheet).is_ok_and(overlaps),
        Some(_) => pt.consolidation_ranges().iter().any(|r| resolve_source(wb, &r.source, sheet).is_ok_and(overlaps)),
    } {
        return Err("The PivotTable report can't overlap its source data. Choose a different location.".into());
    }
    if sh.tables.iter().any(|t| t.range.intersects(&area)) {
        return Err("A PivotTable report cannot overlap a table.".into());
    }
    if !replace {
        for (c, cell) in sh.cells.iter_range(area) {
            if cell.has_content() && !pt.last_range.is_some_and(|r| r.contains(c)) {
                return Err(format!(
                    "There's already data in {}!{}. Do you want to replace it? (Run again with replace: true to overwrite.)",
                    quote_sheet(&sh.name),
                    c.a1()
                ));
            }
        }
        if let Some(c) = sh.spill.keys().find(|c| area.contains(**c) && !pt.last_range.is_some_and(|r| r.contains(**c))) {
            return Err(format!(
                "There's already data in {}!{}. Do you want to replace it? (Run again with replace: true to overwrite.)",
                quote_sheet(&sh.name),
                c.a1()
            ));
        }
    }
    // Styles first (the style table is workbook-wide).
    let mut cache: HashMap<Style, StyleId> = HashMap::new();
    let mut cells: Vec<(CellRef, Cell)> = Vec::new();
    for (ri, row) in out.grid.iter().enumerate() {
        let rk = out.row_kinds.get(ri).copied().unwrap_or(RowKind::Blank);
        if rk == RowKind::Blank {
            continue;
        }
        for (ci, oc) in row.iter().enumerate() {
            if rk == RowKind::Filter && oc.value.is_empty() {
                continue;
            }
            if rk == RowKind::Placeholder && oc.value.is_empty() {
                continue;
            }
            let st = cell_style(rk, oc);
            let id = match cache.get(&st) {
                Some(id) => *id,
                None => {
                    let id = wb.styles.intern(st.clone());
                    cache.insert(st, id);
                    id
                }
            };
            if oc.value.is_empty() && id == StyleId::default() {
                continue;
            }
            cells.push((
                CellRef::new(origin.row + ri as u32, origin.col + ci as u32),
                Cell { value: oc.value.clone(), formula: None, style: id, rich: Default::default(), py: None },
            ));
        }
    }
    // Column widths that fit the labels.
    let mut widths: HashMap<u32, f32> = HashMap::new();
    for (c, cell) in &cells {
        if cell.value.is_empty() {
            continue;
        }
        let st = wb.styles.get(cell.style);
        let text = crate::display::format(&cell.value, st.num_fmt.display_code(wb.region), wb).text;
        let wpt = crate::cmd::format::approx_text_width(&text, st.font.size, st.font.bold) + st.align.indent as f32 * 9.0 + 14.0;
        let e = widths.entry(c.col).or_insert(0.0);
        *e = e.max(wpt.min(320.0));
    }
    // The charts' label formats by series items, read while their names still point at the old
    // report.
    let sheet_name = wb.sheet(sheet).ok_or("There's no such sheet.")?.name.clone();
    let report = pt.last_range.map(|area| charts::OldReport { area, top: pt.anchor.row });
    let label_formats = charts::chart_label_formats(wb, &pt, &sheet_name, sheet, report, out.chart_value_item);
    let shm = wb.sheet_mut(sheet).ok_or("There's no such sheet.")?;
    if let Some(old) = pt.last_range {
        shm.take_cells(old);
    }
    shm.take_cells(area);
    for (c, cell) in cells {
        shm.set_cell(c, cell);
    }
    for (col, wpt) in widths {
        if wpt > shm.col_width(col) && !shm.is_col_hidden(col) {
            shm.cols.entry(col).or_default().size = Some(wpt);
        }
    }
    let style_layout = style_layout_from_output(origin, area, k, &out);
    if let Some(p) = shm.pivots.get_mut(idx) {
        p.last_range = Some(area);
        p.style_grid = PivotStyleGrid(Some(std::sync::Arc::new(style_layout)));
        if src.at == SourceAt::Ranges
            && let Some(c) = p.cached.as_mut()
        {
            c.set_records(src.rows);
        }
    }
    charts::rebind_charts(wb, &pt, &sheet_name, sheet, origin, &out, label_formats);
    // The index of the new report; its lookup hash is built on the first GETPIVOTDATA.
    if let Some(p) = wb.sheet_mut(sheet).and_then(|s| s.pivots.get_mut(idx)) {
        let index = PivotLookup::default();
        index.set_cells(out.data);
        p.data_index = index;
    }
    Ok(area)
}

fn style_layout_from_output(origin: CellRef, area: RangeRef, body_offset: u32, out: &Output) -> PivotStyleLayout {
    let body_start_row = origin.row.saturating_add(body_offset).min(area.end.row);
    let body_range = RangeRef::new(CellRef::new(body_start_row, area.start.col), area.end);
    let body_kinds = out.row_kinds.get(body_offset as usize..).unwrap_or(&[]);
    let first_data_row = body_kinds.iter().take_while(|k| **k == RowKind::Header).count() as u32;
    let mut row_roles = Vec::new();
    let mut row_subheading = Vec::new();
    for rk in body_kinds.get(first_data_row as usize..).unwrap_or(&[]) {
        match *rk {
            RowKind::Subtotal => {
                row_roles.push(PivotRowRole::Subtotal(0));
                row_subheading.push(None);
            }
            RowKind::Grand => {
                row_roles.push(PivotRowRole::GrandTotal);
                row_subheading.push(None);
            }
            RowKind::Blank => {
                row_roles.push(PivotRowRole::Blank);
                row_subheading.push(None);
            }
            RowKind::Item(parent) => {
                row_roles.push(PivotRowRole::Data);
                row_subheading.push(parent.then_some(0));
            }
            _ => {
                row_roles.push(PivotRowRole::Data);
                row_subheading.push(None);
            }
        }
    }
    let page_rows = body_offset.saturating_sub(1);
    PivotStyleLayout {
        body_range: Some(body_range),
        first_header_row: 0,
        first_data_row,
        first_data_col: out.row_label_cols,
        page_rows,
        page_cols: 1,
        row_roles,
        row_subheading,
        col_roles: vec![],
        col_subheading: vec![],
    }
}

/// The value cells of a PivotTable's report, for GETPIVOTDATA when a refresh did not set the
/// index (a workbook just opened from XLSX). The positions must describe the report as it is
/// stored on the sheet, not as the current source would render it: the source is recomputed only
/// to learn the layout, and the result is accepted when every label and header cell of that
/// layout equals the stored cell at the same place. A source changed since the last refresh gives
/// a different layout, so there is no trustworthy index and the lookup fails until a refresh.
pub fn index_cells(wb: &Workbook, sheet: usize, pt: &PivotTable) -> Result<Vec<PivotDataCell>, PivotIndexError> {
    let report = pt.last_range.ok_or_else(|| PivotIndexError::Other("The PivotTable has no report.".into()))?;
    let out = compute(wb, pt, sheet).map_err(PivotIndexError::Other)?;
    let sh = wb.sheet(sheet).ok_or_else(|| PivotIndexError::Other("There's no such sheet.".into()))?;
    let rows = u64::from(report.end.row) - u64::from(report.start.row) + 1;
    let cols = u64::from(report.end.col) - u64::from(report.start.col) + 1;
    if rows != u64::from(out.height().max(1)) || cols != u64::from(out.width.max(1)) {
        return Err(PivotIndexError::Stale);
    }
    let labels = [CellKind::Header, CellKind::RowLabel, CellKind::ColLabel, CellKind::Filter];
    for (r, row) in out.grid.iter().enumerate() {
        for (c, oc) in row.iter().enumerate() {
            if labels.contains(&oc.kind) && sh.value(CellRef::new(report.start.row + r as u32, report.start.col + c as u32)) != oc.value {
                return Err(PivotIndexError::Stale);
            }
        }
    }
    Ok(out.data)
}

#[cfg(test)]
mod fit_tests {
    use super::charts::{joined_match_count, joined_name_match, rebuilt_item_set, same_items, value_item_match};
    use super::data_cols_exceed_sheet;

    #[test]
    fn column_budget_counts_value_fields_and_grand_total() {
        assert!(!data_cols_exceed_sheet(64, true, 128));
        assert!(data_cols_exceed_sheet(64, true, 256));
        assert!(!data_cols_exceed_sheet(64, false, 256));
        assert!(!data_cols_exceed_sheet(16_384, false, 0));
        assert!(data_cols_exceed_sheet(16_385, false, 0));
    }
    #[test]
    fn joined_item_names_with_separator_are_rejected_when_ambiguous() {
        let saved = ["A - B - C"].map(String::from);
        let rebuilt = [["A", "B - C"].map(String::from), ["A - B", "C"].map(String::from)];
        let candidates: Vec<&[String]> = rebuilt.iter().map(|items| &items[..]).collect();
        assert_eq!(joined_match_count(&saved, &candidates), 2);
        assert!(same_items(&saved, &saved, false));
    }
    #[test]
    fn joined_match_count_precomputes_key_matches() {
        let unique = [String::from("A - B - C")];
        let ambiguous = [String::from("A - B"), String::from("C")];
        let candidates = [unique.as_slice(), ambiguous.as_slice()];
        assert_eq!(joined_match_count(&[String::from("A - B - C")], &candidates), 1);
    }
    #[test]
    fn unique_joined_item_name_matches_single_rebuilt_sequence() {
        let saved = [String::from("A - B - C")];
        let first = [String::from("A - B"), String::from("C")];
        let second = [String::from("X"), String::from("Y")];
        let candidates = [first.as_slice(), second.as_slice()];
        assert!(same_items(&saved, &first, false));
        assert_eq!(joined_match_count(&saved, &candidates), 1);
    }
    #[test]
    fn value_item_match_is_not_gated_by_joined_match() {
        let saved = [String::from("Sales"), String::from("A")];
        let value_items = [String::from("A"), String::from("Sales")];
        let joined_items = [String::from("Sales - A")];
        let candidates = [value_items.as_slice(), joined_items.as_slice()];
        assert!(value_item_match(&saved, &value_items, true));
        assert!(joined_name_match(&saved, &joined_items));
        assert_eq!(joined_match_count(&saved, &candidates), 1);
        assert!(same_items(&saved, &value_items, true));
    }
    #[test]
    fn rebuilt_item_set_matches_content() {
        let first = [String::from("A")];
        let second = [String::from("B")];
        let items = [first.as_slice(), second.as_slice()];
        let set = rebuilt_item_set(items);
        assert!(set.contains(first.as_slice()));
        assert!(!set.contains([String::from("C")].as_slice()));
    }
    #[test]
    fn style_layout_carries_tabular_and_outline_row_label_cols_with_zero_data_fields() {
        use super::*;

        for layout_mode in [PivotLayout::Tabular, PivotLayout::Outline] {
            let mut wb = Workbook::new();
            let sh = wb.sheet_mut(0).unwrap();
            for (r, row) in [
                [Value::text("Region"), Value::text("Item")],
                [Value::text("North"), Value::text("Widget")],
                [Value::text("South"), Value::text("Gadget")],
            ]
            .into_iter()
            .enumerate()
            {
                for (c, v) in row.into_iter().enumerate() {
                    sh.set_value(CellRef::new(r as u32, c as u32), v);
                }
            }
            let pt = PivotTable {
                id: 1,
                name: "Pivot1".into(),
                source: "Sheet1!$A$1:$B$3".into(),
                anchor: CellRef::new(0, 3),
                layout: layout_mode,
                rows: vec![
                    PivotField { source_col: "Region".into(), ..Default::default() },
                    PivotField { source_col: "Item".into(), ..Default::default() },
                ],
                ..Default::default()
            };
            sh.pivots.push(pt);

            let area = refresh(&mut wb, 0, 0, true).unwrap();
            let sh = wb.sheet(0).unwrap();
            let pt = &sh.pivots[0];
            let sl = pt.style_grid.0.as_ref().expect("refresh populates style_grid");
            let body = sl.body_range.unwrap();
            let body_cols = body.end.col - body.start.col + 1;
            assert_eq!(body_cols, 2, "{layout_mode:?}: 2 row fields and 0 data fields => 2 body cols (area={area})");
            assert_eq!(sl.first_data_col, 2, "{layout_mode:?}: first_data_col must equal row-label column count (2)");
            assert!(!(sl.first_data_col < body_cols), "{layout_mode:?}: has_data_cols must be false");
        }
    }
}

#[cfg(test)]
mod source_tests {
    use std::sync::Arc;

    use gridcraft_core::{RangeRef, quote_sheet};
    use gridcraft_model::{DefinedName, PivotTable, Sheet, Workbook};
    use serde_json::json;

    use super::resolve_source;

    fn name(name: &str, scope: Option<usize>, formula: &str) -> DefinedName {
        DefinedName {
            name: name.into(),
            scope,
            formula: formula.into(),
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid: false,
        }
    }

    /// Sheets `Report` and `data`; `rData` of sheet `data` is its A1:B3, the workbook's `rData`
    /// is Report!D1:E3.
    fn book(data: &str) -> Workbook {
        let mut wb = Workbook::new();
        Arc::make_mut(&mut wb.sheets[0]).name = "Report".into();
        wb.sheets.push(Arc::new(Sheet::new(data.to_string())));
        wb.names.push(name("rData", Some(1), &format!("{}!$A$1:$B$3", quote_sheet(data))));
        wb.names.push(name("rData", None, "Report!$D$1:$E$3"));
        wb
    }

    fn range(a: &str) -> RangeRef {
        RangeRef::parse(a).unwrap()
    }

    #[test]
    fn a_qualified_source_is_that_sheets_name_only() {
        let mut wb = book("Data");
        assert_eq!(resolve_source(&wb, "Data!rData", 0), Ok((1, range("A1:B3"))), "the local name, not the workbook's");
        // A bare name is looked up from the PivotTable's sheet, as before.
        assert_eq!(resolve_source(&wb, "rData", 0), Ok((0, range("D1:E3"))));
        assert_eq!(resolve_source(&wb, "rData", 1), Ok((1, range("A1:B3"))));
        // The local name deleted: the workbook's same-named one is not taken for it.
        wb.names.retain(|n| n.scope.is_none());
        assert!(resolve_source(&wb, "Data!rData", 0).is_err());
        assert!(resolve_source(&wb, "Nowhere!rData", 0).is_err());
    }

    #[test]
    fn a_qualified_source_on_a_sheet_that_needs_quotes() {
        let sheet = "My 'Data'";
        let wb = book(sheet);
        let source = format!("{}!rData", quote_sheet(sheet));
        assert_eq!(source, "'My ''Data'''!rData");
        assert_eq!(resolve_source(&wb, &source, 0), Ok((1, range("A1:B3"))));
    }

    #[test]
    fn renaming_the_source_sheet_renames_the_source_and_undo_reverts_it() {
        let mut s = crate::Session::new();
        s.new_workbook();
        {
            let d = s.doc_mut().unwrap();
            let wb = Arc::make_mut(&mut d.wb);
            *wb = book("Data");
            Arc::make_mut(&mut wb.sheets[0]).pivots.push(PivotTable { name: "P".into(), source: "Data!rData".into(), ..PivotTable::default() });
        }
        let source = |s: &crate::Session| s.doc().unwrap().wb.sheet(0).unwrap().pivots[0].source.clone();
        s.execute("sheet.rename", json!({"sheet": 1, "name": "O'Brien Data"})).unwrap();
        assert_eq!(source(&s), "'O''Brien Data'!rData");
        let wb = &s.doc().unwrap().wb;
        assert_eq!(resolve_source(wb, &source(&s), 0), Ok((1, range("A1:B3"))));
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(source(&s), "Data!rData");
        // Deleted, the sheet takes its name with it: the source no longer resolves.
        s.execute("home.deleteSheet", json!({"sheet": 1})).unwrap();
        assert!(resolve_source(&s.doc().unwrap().wb, &source(&s), 0).is_err());
    }
}
