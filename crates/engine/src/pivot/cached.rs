//! PivotTables made from consolidation ranges or scenarios: their records come from the
//! PivotTable's cache ([`PivotCachedSource`]), or, for a consolidation, from its ranges.
//!
//! Consolidation follows Microsoft's "Consolidate multiple worksheets into one PivotTable": each
//! range is a cross-tab whose first row holds the column labels and whose first column holds the
//! row labels, and the report has the generic fields Row, Column and Value plus one field per
//! page field (Page1 to Page4), whose item for a range the user named. Every other cell of a
//! range is a record: its row's label, its column's label, the cell's value and, for each page
//! field, the range's item, ranges in order, then rows, then columns. The documentation settles
//! this only for a range whose labels are text and whose other cells are numbers, with page
//! fields the user named: a blank, text, logical or error value cell, a label that isn't text,
//! and the items of a page field created for the user (`autoPage`) are not described. For those
//! the PivotTable keeps the records it was last refreshed with, and Refresh says why it can't.
//!
//! A scenario PivotTable report isn't refreshed here: Microsoft's "Switch between various sets of
//! values by using scenarios" says scenario reports don't automatically recalculate and changed
//! scenarios show up in a new report, but not what a manual Refresh of one does (whether Excel
//! reads the sheet's current scenarios, refuses, or keeps the cache). Until an Excel probe settles
//! it, its report is computed from the cached records alone and Refresh says it can't.

use super::{CellRef, PivotTable, Source, SourceAt, Value, Workbook, quote_sheet, resolve_source};
use gridcraft_model::{NumFmt, PivotCacheKind, PivotCachedSource, PivotConsolidation};

/// Why Refresh leaves a scenario PivotTable as it is.
pub const SCENARIO_REFRESH: &str = "GridCraft can't refresh a PivotTable made from scenarios: it keeps the scenario data the report was made with. To show changed scenarios, create a new scenario PivotTable report in Excel.";

/// Why a cached PivotTable without saved records can't be recomputed.
const NO_RECORDS: &str = "The file didn't save this PivotTable's data, so its report can't be changed here.";

/// Most range cells read for one consolidation.
const MAX_CELLS: u64 = super::MAX_SOURCE_CELLS;

/// The records of consolidation `c` read from its ranges (a PivotTable on the `host`th sheet with
/// `fields` cache fields: Row, Column, Value and one per page field). An error where the
/// documented rule doesn't settle a record, or a range doesn't resolve.
pub fn consolidate(wb: &Workbook, host: usize, c: &PivotConsolidation, fields: usize) -> Result<Vec<Vec<Value>>, String> {
    let keep = "so the PivotTable keeps the data it was last refreshed with.";
    if c.auto_page {
        return Err(format!("The items of a page field created for the consolidation ranges aren't documented, {keep}"));
    }
    if fields != 3 + c.pages.len() {
        return Err(format!("The PivotTable's fields don't match its consolidation ranges, {keep}"));
    }
    let mut cells: u64 = 0;
    let mut out = Vec::new();
    for rs in &c.ranges {
        let (si, r) = resolve_source(wb, &rs.source, host)?;
        let sh = wb.sheet(si).ok_or("The reference isn't valid.")?;
        cells = cells.saturating_add(r.count());
        if cells > MAX_CELLS {
            return Err("The source range is too large for a PivotTable.".into());
        }
        if r.height() < 2 || r.width() < 2 {
            return Err(format!(
                "The consolidation range {}!{} needs a row of column labels, a column of row labels and values.",
                quote_sheet(&sh.name),
                r.a1()
            ));
        }
        let mut pages = Vec::with_capacity(c.pages.len());
        for (p, items) in c.pages.iter().enumerate() {
            let item = rs.items.get(p).copied().flatten().and_then(|i| items.get(i as usize));
            let Some(item) = item else {
                return Err(format!(
                    "The consolidation range {}!{} has no item of page field {}, {keep}",
                    quote_sheet(&sh.name),
                    r.a1(),
                    p + 1
                ));
            };
            pages.push(Value::text(item.as_str()));
        }
        let undocumented = |at: CellRef, what: &str| {
            format!("{}!{} holds {what}, and how a consolidation reads it isn't documented, {keep}", quote_sheet(&sh.name), at.a1())
        };
        let label = |at: CellRef| -> Result<Value, String> {
            match sh.value(at).scalar() {
                Value::Text(t) if !t.trim().is_empty() => Ok(Value::Text(t)),
                Value::Empty | Value::Text(_) => Err(undocumented(at, "a blank label")),
                _ => Err(undocumented(at, "a label that isn't text")),
            }
        };
        let columns = (r.start.col + 1..=r.end.col).map(|col| label(CellRef::new(r.start.row, col))).collect::<Result<Vec<_>, _>>()?;
        for row in r.start.row + 1..=r.end.row {
            let row_label = label(CellRef::new(row, r.start.col))?;
            for (col, column) in (r.start.col + 1..=r.end.col).zip(&columns) {
                let at = CellRef::new(row, col);
                let v = sh.value(at).scalar();
                match v {
                    Value::Number(_) => {}
                    Value::Empty => return Err(undocumented(at, "a blank value")),
                    _ => return Err(undocumented(at, "a value that isn't a number")),
                }
                let mut rec = Vec::with_capacity(fields);
                rec.push(row_label.clone());
                rec.push(column.clone());
                rec.push(v);
                rec.extend(pages.iter().cloned());
                out.push(rec);
            }
        }
    }
    Ok(out)
}

/// Why Refresh can't refresh `pt`, a PivotTable on the `host`th sheet; `None` when it can (a
/// worksheet source, or a consolidation the documentation settles).
pub fn refresh_refusal(wb: &Workbook, pt: &PivotTable, host: usize) -> Option<String> {
    let cached = pt.cached.as_ref()?;
    match &cached.kind {
        PivotCacheKind::Scenario => Some(SCENARIO_REFRESH.into()),
        PivotCacheKind::Consolidation(c) => consolidate(wb, host, c, cached.fields.len()).err(),
    }
}

/// The source list of a cached PivotTable on the `host`th sheet: a consolidation's records read
/// from its ranges where the documentation settles them, else the cached records.
pub(super) fn cached_source(wb: &Workbook, host: usize, cached: &PivotCachedSource) -> Result<Source, String> {
    let (rows, at) = match &cached.kind {
        PivotCacheKind::Consolidation(c) => match consolidate(wb, host, c, cached.fields.len()) {
            Ok(rows) => (rows, SourceAt::Ranges),
            Err(why) => (cached.records.as_deref().cloned().ok_or(why)?, SourceAt::Cache),
        },
        PivotCacheKind::Scenario => (cached.records.as_deref().cloned().ok_or(NO_RECORDS)?, SourceAt::Cache),
    };
    let headers: Vec<String> = cached.fields.iter().map(|f| f.name.clone()).collect();
    let numeric = (0..headers.len())
        .map(|i| {
            let mut values = rows.iter().filter_map(|r| r.get(i)).filter(|v| !v.is_empty()).peekable();
            values.peek().is_some() && values.all(Value::is_number)
        })
        .collect();
    Ok(Source {
        at,
        formats: vec![NumFmt::default(); headers.len()],
        dates: vec![false; headers.len()],
        headers,
        numeric,
        rows,
        record_rows: Vec::new(),
    })
}
