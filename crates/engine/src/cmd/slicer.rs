//! Slicers: on-sheet widgets that filter a table column or a PivotTable field by clicking value
//! tiles.
//!
//! A table slicer writes a [`FilterCriterion::Values`] to its table's AutoFilter. A PivotTable
//! slicer sets each connected PivotTable's [`PivotFilter`] and refreshes the PivotTables.
//! Creating a slicer (`insert.slicer` / `table.insertSlicer`) selects everything.

use std::collections::HashSet;

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::{Anchor, AnchorMode, FilterCriterion, PivotSort, PivotTable, Slicer, SlicerPivot, SlicerSource, Workbook};
use serde_json::{Value as Json, json};

use super::{
    CommandSpec, EngineError, Result, Session, bad, bool_param, cell_param_on, cmd, edit, f64_param, has_doc, str_param, target_sheet, u32_param,
};
use crate::pivot::{self as pv, SlicerTile};

const SELECT_SOURCE: &str = "Select a cell inside a Table or PivotTable to insert a slicer.";
const MISSING_PIVOT: &str = "The PivotTable for this slicer no longer exists.";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "insert.slicer",
            "Slicer",
            ["Insert", "Filters"],
            None,
            "{pivot?: name | id, field?: source field, table?, column?: \"Region\", columns?: 1, at?: \"H2\", width?, height?}",
            has_doc,
            insert_slicer
        ),
        cmd!(
            "table.insertSlicer",
            "Insert Slicer",
            ["Table", "Tools"],
            None,
            "{table?, column?: \"Region\", columns?: 1, at?, width?, height?}",
            has_doc,
            insert_table_slicer
        ),
        cmd!(
            "slicer.toggle",
            "Toggle Slicer Value",
            [],
            None,
            "{slicer?: id, value: \"East\", multi?: false, replace?: false}; table slicers match a key, then an unambiguous label",
            has_doc,
            slicer_toggle
        ),
        cmd!("slicer.selectAll", "Clear Slicer Filter", [], None, "{slicer?: id, replace?: false}", has_doc, slicer_select_all),
        cmd!("slicer.clear", "Clear Slicer Filter", [], None, "{slicer?: id, replace?: false}", has_doc, slicer_select_all),
        cmd!("slicer.delete", "Delete Slicer", [], None, "{slicer?: id}", has_doc, slicer_delete),
    ]
}

/// Distinct, non-blank values of a table column as their tile keys, in first-seen order. Used to
/// detect "everything selected".
pub fn column_values(wb: &Workbook, sheet: usize, table: &str, column: &str) -> Vec<String> {
    column_tiles(wb, sheet, table, column).into_iter().map(|(key, _)| key).collect()
}

/// Distinct, non-blank values of a table column as `(key, label)` tiles, in first-seen order: the
/// key is region-independent (it names the tile's `s:` identity), the label is what the slicer shows.
fn column_tiles(wb: &Workbook, sheet: usize, table: &str, column: &str) -> Vec<(String, String)> {
    let (si, sh, t) = match wb.sheet(sheet).and_then(|sh| sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(table)).map(|t| (sheet, sh, t))) {
        Some(triple) => triple,
        None => match wb.table(table).and_then(|(si, ti)| {
            let sh = wb.sheet(si)?;
            Some((si, sh, sh.tables.get(ti)?))
        }) {
            Some(triple) => triple,
            None => return vec![],
        },
    };
    let Some(ci) = t.column_index(column) else { return vec![] };
    let Some(dr) = t.data_range() else { return vec![] };
    let col = dr.start.col + ci as u32;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let mut cf = crate::cf::CfCache::new();
    for row in dr.start.row..=dr.end.row {
        let Some(tile) = super::data::slicer_tile_text(wb, si, sh, CellRef::new(row, col), &mut cf) else {
            continue;
        };
        if seen.insert(tile.0.to_lowercase()) {
            out.push(tile);
        }
    }
    out
}

/// A slicer's tiles, for the UI. Every tile is selected when the slicer has no filter.
pub fn slicer_items(wb: &Workbook, sheet: usize, sl: &Slicer) -> Vec<SlicerTile> {
    match &sl.source {
        SlicerSource::Table { table, column, selected } => column_tiles(wb, sheet, table, column)
            .into_iter()
            .map(|(key, label)| {
                let on = match selected {
                    None => true,
                    Some(set) => set.iter().any(|x| same_tile(x, &key)),
                };
                SlicerTile { key, label, selected: on, has_data: true }
            })
            .collect(),
        SlicerSource::Pivot { pivots, field, sort, cross_filter, .. } => {
            let Some((si, pi)) = slicer_pivots(wb, pivots).next() else { return vec![] };
            let Some(pt) = wb.sheet(si).and_then(|sh| sh.pivots.get(pi)) else { return vec![] };
            pv::slicer_tiles(wb, pt, si, field, *sort, *cross_filter)
        }
    }
}

/// Whether two tile values name the same tile: surrounding spaces and (Unicode) case don't count.
fn same_tile(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The connected PivotTables that exist, as (sheet, index).
fn slicer_pivots<'a>(wb: &'a Workbook, pivots: &'a [SlicerPivot]) -> impl Iterator<Item = (usize, usize)> + 'a {
    pivots.iter().filter_map(move |link| {
        let si = wb.sheet_index(&link.sheet)?;
        let pi = wb.sheet(si)?.pivots.iter().position(|pt| report_matches(link, pt))?;
        Some((si, pi))
    })
}

pub(super) fn report_matches(link: &SlicerPivot, pt: &PivotTable) -> bool {
    link.name.eq_ignore_ascii_case(&pt.name) && link.id.is_none_or(|id| id == pt.id)
}

/// Prefer the report at the active cell, then an intersection with the most recent selection area.
pub fn pivot_in_selection<'a>(pivots: &'a [PivotTable], selection: &crate::Selection) -> Option<(usize, &'a PivotTable)> {
    let reports = || pivots.iter().enumerate();
    let at = selection.active;
    reports().find(|(_, pt)| pt.anchor == at || pt.last_range.is_some_and(|range| range.contains(at))).or_else(|| {
        selection
            .ranges
            .iter()
            .rev()
            .find_map(|area| reports().find(|(_, pt)| area.contains(pt.anchor) || pt.last_range.is_some_and(|range| range.intersects(area))))
    })
}

fn pivot_selection<'a>(pt: &'a PivotTable, field: &str) -> Option<&'a [String]> {
    let group = pt.field_group(field);
    pt.filters.iter().find(|f| f.source_col.eq_ignore_ascii_case(field) && pt.filter_group(f) == group)?.selected.as_deref()
}

/// Whether the slicer controls an active filter, including a selection absent from today's source.
pub fn slicer_is_filtered(wb: &Workbook, sl: &Slicer) -> bool {
    match &sl.source {
        SlicerSource::Table { selected, .. } => selected.is_some(),
        SlicerSource::Pivot { pivots, field, .. } => {
            slicer_pivots(wb, pivots).next().is_some_and(|(si, pi)| wb.sheet(si).and_then(|sh| pivot_selection(&sh.pivots[pi], field)).is_some())
        }
    }
}

fn same_pivot_tile(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() { a.eq_ignore_ascii_case(b) } else { a.to_lowercase() == b.to_lowercase() }
}

/// The selection after clicking `value` among `all`: a single click shows only that value (or,
/// on the sole selected value, clears the filter); `multi` toggles it, except that the last
/// selected value stays selected, as in Excel. Everything selected is the same as no filter.
fn next_selection(current: Option<Vec<String>>, all: &[String], value: &str, multi: bool, same: fn(&str, &str) -> bool) -> Option<Vec<String>> {
    if multi {
        let mut set: Vec<String> = current.unwrap_or_else(|| all.to_vec());
        match set.iter().position(|x| same(x, value)) {
            Some(pos) if set.len() > 1 => {
                set.remove(pos);
            }
            Some(_) => {}
            None => set.push(value.to_string()),
        }
        if set.len() == all.len() && all.iter().all(|a| set.iter().any(|x| same(x, a))) { None } else { Some(set) }
    } else {
        match &current {
            Some(set) if set.len() == 1 && set.iter().any(|x| same(x, value)) => None,
            _ => Some(vec![value.to_string()]),
        }
    }
}

/// Remove slicers whose backing table or column was deleted. Do this before syncing headers:
/// a surviving column could otherwise be assigned the deleted column's name during that sync.
pub(crate) fn remove_orphaned_table_slicers(before: &Workbook, wb: &mut Workbook) {
    let has_column = |book: &Workbook, sheet: Option<usize>, table: &str, column: &str| {
        sheet
            .and_then(|i| book.sheets[i].tables.iter().find(|t| t.name.eq_ignore_ascii_case(table)))
            .or_else(|| book.table(table).map(|(si, ti)| &book.sheets[si].tables[ti]))
            .is_some_and(|t| t.column_index(column).is_some())
    };
    for si in 0..wb.sheets.len() {
        let sh = &wb.sheets[si];
        let removed: Vec<_> = sh
            .slicers
            .iter()
            .enumerate()
            .filter_map(|(i, sl)| {
                let SlicerSource::Table { table, column, .. } = &sl.source else { return None };
                // Preserve slicers that were already unbound; their fallback commands still work.
                (!has_column(wb, Some(si), table, column) && has_column(before, before.sheet_index(&sh.name), table, column)).then_some(i)
            })
            .collect();
        if !removed.is_empty()
            && let Some(sh) = wb.sheet_mut(si)
        {
            let mut removed = removed.into_iter().peekable();
            let mut i = 0;
            sh.slicers.retain(|_| {
                let keep = removed.next_if_eq(&i).is_none();
                i += 1;
                keep
            });
        }
    }
}

fn table_filter_target(wb: &Workbook, sheet: usize, table: &str, column: &str) -> Option<(usize, usize, u32)> {
    let (si, ti) =
        wb.sheet(sheet)?.tables.iter().position(|t| t.name.eq_ignore_ascii_case(table)).map(|ti| (sheet, ti)).or_else(|| wb.table(table))?;
    let col = wb.sheet(si)?.tables[ti].column_index(column)?;
    Some((si, ti, col as u32))
}

fn set_table_filter(wb: &mut Workbook, sheet: usize, table: usize, column: u32, selected: Option<Vec<String>>) {
    let Some(sh) = wb.sheet_mut(sheet) else { return };
    sh.adopt_table_autofilter(table);
    let t = &mut sh.tables[table];
    t.filter.retain(|(off, _)| *off != column);
    if let Some(values) = selected {
        let identities = values.iter().map(|v| super::data::slicer_identity_token(v)).collect();
        t.filter.push((column, FilterCriterion::Values { values, blanks: false, identities }));
    }
    super::data::apply_filters(wb, sheet, Some(table), false);
}

fn reapply_slicer(wb: &mut Workbook, sheet: usize, id: u32) {
    let Some(slicer) = wb.sheet(sheet).and_then(|sh| sh.slicers.iter().find(|s| s.id == id)) else { return };
    let SlicerSource::Table { table, column, selected } = &slicer.source else { return };
    if let Some((si, ti, col)) = table_filter_target(wb, sheet, table, column) {
        set_table_filter(wb, si, ti, col, selected.clone());
    }
}

fn explicit_pivot(s: &Session, target: &Json) -> Result<(usize, usize)> {
    let d = s.doc()?;
    let active = d.wb.active_sheet();
    std::iter::once(active)
        .chain((0..d.wb.sheets.len()).filter(|&si| si != active))
        .find_map(|si| {
            let pi = d.wb.sheet(si)?.pivots.iter().position(|pt| match target {
                Json::String(name) => pt.name.eq_ignore_ascii_case(name),
                Json::Number(id) => id.as_u64() == Some(u64::from(pt.id)),
                _ => false,
            })?;
            Some((si, pi))
        })
        .ok_or_else(|| bad("insert.slicer", format!("no PivotTable named or numbered {target}")))
}

fn insert_slicer(s: &mut Session, p: &Json) -> Result<Json> {
    let target = p.get("pivot").filter(|v| !v.is_null());
    if str_param(p, "table").is_some() {
        if target.is_some() {
            return Err(bad("insert.slicer", "choose either a Table or a PivotTable"));
        }
        return insert_table_slicer(s, p);
    }
    let (sheet, pi) = if let Some(target) = target {
        explicit_pivot(s, target)?
    } else {
        let sheet = target_sheet(s, p)?;
        let d = s.doc()?;
        if sheet != d.wb.active_sheet() {
            return insert_table_slicer(s, p);
        }
        let sh = d.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
        let Some((pi, _)) = pivot_in_selection(&sh.pivots, &d.selection) else {
            return insert_table_slicer(s, p);
        };
        (sheet, pi)
    };
    let d = s.doc()?;
    let sh = d.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
    let pt = &sh.pivots[pi];
    let src = pv::read_pivot_source(&d.wb, pt, sheet).map_err(EngineError::Other)?;
    let col = match str_param(p, "field") {
        Some(field) => src.col(field).ok_or_else(|| bad("insert.slicer", format!("the PivotTable source has no field '{field}'")))?,
        None => pt.rows.iter().chain(&pt.columns).find_map(|f| src.col(&f.source_col)).unwrap_or(0),
    };
    let field = src.headers.get(col).cloned().ok_or_else(|| bad("insert.slicer", "the PivotTable has no source fields"))?;
    let pivots = vec![SlicerPivot { sheet: sh.name.clone(), name: pt.name.clone(), id: Some(pt.id) }];
    let range = pt.last_range.unwrap_or_else(|| RangeRef::new(pt.anchor, pt.anchor));
    let source = SlicerSource::Pivot { pivots, field: field.clone(), sort: PivotSort::Asc, cross_filter: Default::default(), show_missing: true };
    add_slicer(s, p, sheet, range, source, field)
}

fn insert_table_slicer(s: &mut Session, p: &Json) -> Result<Json> {
    let named = match str_param(p, "table") {
        Some(name) => Some(s.doc()?.wb.table(name).ok_or_else(|| bad("insert.slicer", format!("no table named `{name}`")))?),
        None => None,
    };
    let sheet = match named {
        Some((si, _)) => si,
        None => target_sheet(s, p)?,
    };
    let d = s.doc()?;
    let sh = d.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
    let t = match named {
        Some((_, ti)) => sh.tables.get(ti),
        None => sh.table_at(d.selection.active),
    }
    .ok_or_else(|| EngineError::Other(SELECT_SOURCE.into()))?;
    let column = match str_param(p, "column") {
        Some(c) => t
            .columns
            .iter()
            .find(|tc| tc.name.eq_ignore_ascii_case(c))
            .map(|tc| tc.name.clone())
            .ok_or_else(|| bad("insert.slicer", format!("table has no column `{c}`")))?,
        None => {
            // Default to the active cell's column within the table, else the first column.
            let idx = d.selection.active.col.checked_sub(t.range.start.col).map(|o| o as usize).filter(|o| *o < t.columns.len()).unwrap_or(0);
            t.columns.get(idx).map(|tc| tc.name.clone()).ok_or_else(|| bad("insert.slicer", "the table has no columns"))?
        }
    };
    let source = SlicerSource::Table { table: t.name.clone(), column: column.clone(), selected: None };
    let range = t.range;
    add_slicer(s, p, sheet, range, source, column)
}

fn add_slicer(s: &mut Session, p: &Json, sheet: usize, range: RangeRef, source: SlicerSource, caption: String) -> Result<Json> {
    let at = cell_param_on(s, p, "at", sheet)?
        .unwrap_or_else(|| CellRef::new(range.start.row, range.end.col.saturating_add(2).min(gridcraft_core::MAX_COLS - 1)));
    let columns = u32_param(p, "columns").unwrap_or(1).clamp(1, 10);
    let width = f64_param(p, "width").unwrap_or(168.0).clamp(60.0, 10000.0) as f32;
    let height = f64_param(p, "height").unwrap_or(200.0).clamp(60.0, 10000.0) as f32;
    let id = s.doc()?.wb.next_object_id();
    let slicer = Slicer {
        id,
        source,
        caption,
        anchor: Anchor { cell: at, dx: 4.0, dy: 4.0, width, height, mode: AnchorMode::MoveOnly },
        columns,
        name: String::new(),
        style: String::new(),
        row_height: None,
        imported_cache: Default::default(),
    };
    edit(s, |cx| {
        cx.sheet_mut(sheet)?.slicers.push(slicer);
        Ok(json!({"slicer": id}))
    })
}

/// The target slicer: by `slicer` id, else the last one on the active sheet.
fn find_slicer(s: &Session, p: &Json) -> Result<(usize, u32)> {
    let d = s.doc()?;
    let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
    let idx = match u32_param(p, "slicer") {
        Some(id) => sh.slicers.iter().position(|x| x.id == id),
        None => sh.slicers.len().checked_sub(1),
    };
    idx.and_then(|i| sh.slicers.get(i).map(|x| (i, x.id))).ok_or_else(|| bad("slicer", "no slicer on this sheet"))
}

/// UI clicks carry stable table keys; a label is only an alias when no key matches it.
fn table_tile<'a>(tiles: &'a [SlicerTile], value: &str) -> Result<Option<&'a SlicerTile>> {
    let mut keys = tiles.iter().filter(|t| same_tile(&t.key, value));
    if let Some(tile) = keys.next() {
        if keys.next().is_some() {
            return Err(bad("slicer.toggle", "ambiguous table slicer key"));
        }
        return Ok(Some(tile));
    }
    let mut labels = tiles.iter().filter(|t| same_tile(&t.label, value));
    let tile = labels.next();
    if labels.next().is_some() {
        return Err(bad("slicer.toggle", "ambiguous table slicer label; pass a tile key"));
    }
    Ok(tile)
}

fn slicer_toggle(s: &mut Session, p: &Json) -> Result<Json> {
    let (idx, id) = find_slicer(s, p)?;
    let value = str_param(p, "value").ok_or_else(|| bad("slicer.toggle", "missing `value`"))?;
    let multi = bool_param(p, "multi").unwrap_or(false);
    let d = s.doc()?;
    let sheet = d.wb.active_sheet();
    let sl = &d.wb.active().ok_or(EngineError::NoDocument)?.slicers[idx];
    let tiles = slicer_items(&d.wb, sheet, sl);
    let table = matches!(sl.source, SlicerSource::Table { .. });
    let same = if table { same_tile } else { same_pivot_tile };
    let Some(tile) = (if table {
        table_tile(&tiles, value)?
    } else {
        tiles.iter().find(|t| same(&t.key, value)).or_else(|| tiles.iter().find(|t| same(&t.label, value)))
    }) else {
        return Err(bad("slicer.toggle", "value is not one of the slicer's items"));
    };
    let all: Vec<String> = tiles.iter().map(|t| t.key.clone()).collect();
    let current = slicer_is_filtered(&d.wb, sl).then(|| tiles.iter().filter(|t| t.selected).map(|t| t.key.clone()).collect());
    let selected = next_selection(current, &all, &tile.key, multi, same);
    if let SlicerSource::Pivot { pivots, field, .. } = &sl.source {
        return update_pivot_slicer(s, pivots.clone(), field.clone(), selected, bool_param(p, "replace").unwrap_or(false));
    }
    update_table_slicer(s, sheet, idx, id, selected)
}

fn update_table_slicer(s: &mut Session, sheet: usize, idx: usize, id: u32, selection: Option<Vec<String>>) -> Result<Json> {
    edit(s, |cx| {
        if let SlicerSource::Table { selected, .. } = &mut cx.sheet_mut(sheet)?.slicers[idx].source {
            *selected = selection;
        }
        reapply_slicer(&mut cx.wb, sheet, id);
        cx.structural = true;
        Ok(Json::Null)
    })
}

fn update_pivot_slicer(s: &mut Session, pivots: Vec<SlicerPivot>, field: String, selected: Option<Vec<String>>, replace: bool) -> Result<Json> {
    edit(s, |cx| {
        let targets: Vec<_> = slicer_pivots(&cx.wb, &pivots).collect();
        if targets.is_empty() {
            return Err(EngineError::Other(MISSING_PIVOT.into()));
        }
        let mut seen = HashSet::new();
        for (si, pi) in targets.into_iter().filter(|&target| seen.insert(target)) {
            let pt = &mut cx.sheet_mut(si)?.pivots[pi];
            if pivot_selection(pt, &field) == selected.as_deref() {
                continue;
            }
            let group = pt.field_group(&field);
            pt.set_filter(&field, selected.clone(), group);
            cx.refresh_pivot_report(si, pi, replace).map_err(EngineError::Other)?;
        }
        Ok(Json::Null)
    })
}

fn slicer_select_all(s: &mut Session, p: &Json) -> Result<Json> {
    let (idx, id) = find_slicer(s, p)?;
    let d = s.doc()?;
    let sheet = d.wb.active_sheet();
    let sl = &d.wb.active().ok_or(EngineError::NoDocument)?.slicers[idx];
    if let SlicerSource::Pivot { pivots, field, .. } = &sl.source {
        return update_pivot_slicer(s, pivots.clone(), field.clone(), None, bool_param(p, "replace").unwrap_or(false));
    }
    update_table_slicer(s, sheet, idx, id, None)
}

/// Deletes a slicer. A table slicer's filter is cleared; a PivotTable slicer leaves its
/// PivotTables filtered, as Excel does.
fn slicer_delete(s: &mut Session, p: &Json) -> Result<Json> {
    let (idx, id) = find_slicer(s, p)?;
    let sheet = s.doc()?.wb.active_sheet();
    // Resolve the table column before deleting the slicer binding.
    let target = s.doc().ok().and_then(|d| {
        let sh = d.wb.active()?;
        let SlicerSource::Table { table, column, .. } = &sh.slicers.get(idx)?.source else { return None };
        table_filter_target(&d.wb, sheet, table, column)
    });
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        sh.slicers.retain(|x| x.id != id);
        if let Some((si, ti, col)) = target {
            set_table_filter(&mut cx.wb, si, ti, col, None);
        }
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// Disconnects the PivotTable `name` on sheet `sheet` from its slicers; slicers left with no
/// PivotTable are deleted (used when the PivotTable is deleted).
pub(crate) fn drop_pivot(wb: &mut Workbook, sheet: &str, name: &str) {
    let linked = |p: &SlicerPivot| p.sheet.eq_ignore_ascii_case(sheet) && p.name.eq_ignore_ascii_case(name);
    let links = |sl: &Slicer| matches!(&sl.source, SlicerSource::Pivot { pivots, .. } if pivots.iter().any(linked));
    for i in 0..wb.sheets.len() {
        if !wb.sheet(i).is_some_and(|sh| sh.slicers.iter().any(links)) {
            continue;
        }
        let Some(sh) = wb.sheet_mut(i) else { continue };
        for sl in sh.slicers.iter_mut() {
            if let SlicerSource::Pivot { pivots, .. } = &mut sl.source {
                pivots.retain(|p| !linked(p));
            }
        }
        sh.slicers.retain(|sl| !matches!(&sl.source, SlicerSource::Pivot { pivots, .. } if pivots.is_empty()));
    }
}

/// Retarget only slicers that named the renamed report sheet. Also used for a copy's own links.
pub(super) fn rename_report_sheet(slicers: &mut [Slicer], old: &str, name: &str) {
    for sl in slicers {
        if let SlicerSource::Pivot { pivots, .. } = &mut sl.source {
            for link in pivots.iter_mut().filter(|link| link.sheet.eq_ignore_ascii_case(old)) {
                link.sheet = name.into();
            }
        }
    }
}

pub(super) fn follows_report_sheet(sl: &Slicer, sheet: &str) -> bool {
    matches!(&sl.source, SlicerSource::Pivot { pivots, .. } if pivots.iter().any(|link| link.sheet.eq_ignore_ascii_case(sheet)))
}

#[cfg(test)]
mod parity_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn table_slicer_rejects_ambiguous_keys_and_labels() {
        let tile = |key: &str, label: &str| SlicerTile { key: key.into(), label: label.into(), selected: true, has_data: true };
        let mut tiles = [tile("first", "shared"), tile("second", "shared")];
        assert!(table_tile(&tiles, "shared").unwrap_err().to_string().contains("ambiguous table slicer label"));
        tiles[1].key = "FIRST".into();
        assert!(table_tile(&tiles, "first").unwrap_err().to_string().contains("ambiguous table slicer key"));
    }

    fn assert_slicer_rows(totals: bool, sheet_filter: bool) {
        let mut s = Session::new();
        s.new_workbook();
        s.execute(
            "range.setValues",
            json!({"range": "A1", "values": [["Region", "Amount"], ["East", 10], ["West", 20], ["East", 30], ["West", 40]]}),
        )
        .unwrap();
        if sheet_filter {
            // The old worksheet-filter proxy can include the totals row already.
            s.execute("data.filter", json!({"range": "A1:B6"})).unwrap();
        }
        s.execute("insert.table", json!({"range": "A1:B5", "name": "Sales", "header": true})).unwrap();
        if totals {
            s.execute("table.totalRow", json!({"table": "Sales", "on": true})).unwrap();
        }
        let id = s.execute("insert.slicer", json!({"table": "Sales", "column": "Region"})).unwrap()["slicer"].clone();
        let assert_rows = |sh: &gridcraft_model::Sheet, expected: &[u32]| {
            assert_eq!((0..6).filter(|&r| sh.is_row_hidden(r)).collect::<Vec<_>>(), expected);
            assert_eq!((0..6).filter(|&r| sh.is_row_filtered(r)).collect::<Vec<_>>(), expected);
        };
        s.execute("slicer.toggle", json!({"slicer": id, "value": "East"})).unwrap();
        assert_rows(&s.doc().unwrap().wb.sheets[0], &[2, 4]);
        s.execute("edit.undo", json!({})).unwrap();
        assert_rows(&s.doc().unwrap().wb.sheets[0], &[]);
        s.execute("edit.redo", json!({})).unwrap();
        assert_rows(&s.doc().unwrap().wb.sheets[0], &[2, 4]);

        let bytes = crate::io::save_bytes(&s.doc().unwrap().wb, "sales.xlsx").unwrap();
        let (back, _) = crate::io::open_bytes("sales.xlsx", &bytes).unwrap();
        assert_rows(&back.sheets[0], &[2, 4]);
    }

    #[test]
    fn slicer_leaves_totals_visible_through_undo_redo_and_reopen() {
        assert_slicer_rows(true, false);
    }

    #[test]
    fn slicer_leaves_totals_visible_with_existing_worksheet_filter() {
        assert_slicer_rows(true, true);
    }

    #[test]
    fn slicer_filters_all_data_rows_without_totals() {
        assert_slicer_rows(false, false);
    }

    #[test]
    /// Verifies same-sheet and cross-sheet slicer filtering/clearing/deletion as well as missing-table fallbacks.
    fn cross_sheet_and_same_sheet_slicer_filters_clears_and_handles_missing_tables() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1:B4", "values": [["Region", "Quarter"], ["East", "Q1"], ["West", "Q2"], ["East", "Q2"]]}))
            .unwrap();
        s.execute("insert.table", json!({"range": "A1:B4", "name": "SalesTable"})).unwrap();
        let region_id = s.execute("insert.slicer", json!({"table": "SalesTable", "column": "Region"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        s.execute("slicer.toggle", json!({"slicer": region_id, "value": "East", "multi": false})).unwrap();

        // 1. Same-sheet slicer on column 2 filters by Quarter, and deleting it preserves column 1's Region filter.
        let same_id = s.execute("insert.slicer", json!({"table": "SalesTable", "column": "Quarter"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        s.execute("slicer.toggle", json!({"slicer": same_id, "value": "Q1", "multi": false})).unwrap();
        assert!(!s.doc().unwrap().wb.sheets[0].is_row_filtered(1), "East/Q1 matches both filters");
        assert!(s.doc().unwrap().wb.sheets[0].is_row_filtered(2), "West/Q2 filtered out");
        assert!(s.doc().unwrap().wb.sheets[0].is_row_filtered(3), "East/Q2 filtered out by Quarter slicer");
        s.execute("slicer.clear", json!({"slicer": same_id})).unwrap();
        assert!(!s.doc().unwrap().wb.sheets[0].is_row_filtered(3), "clearing Quarter slicer unhides East/Q2");
        assert!(s.doc().unwrap().wb.sheets[0].is_row_filtered(2), "Region filter on column 1 still hides West/Q2");
        s.execute("slicer.toggle", json!({"slicer": same_id, "value": "Q1", "multi": false})).unwrap();
        assert!(s.doc().unwrap().wb.sheets[0].is_row_filtered(3));
        s.execute("slicer.delete", json!({"slicer": same_id})).unwrap();
        assert!(!s.doc().unwrap().wb.sheets[0].is_row_filtered(3), "deleting Quarter slicer clears only Quarter criterion");
        assert!(s.doc().unwrap().wb.sheets[0].is_row_filtered(2), "deleting Quarter slicer preserves Region criterion on column 1");
        s.execute("slicer.delete", json!({"slicer": region_id})).unwrap();
        // 2. Cross-sheet slicer filters and clears the target table's sheet.
        s.execute("home.insertSheet", json!({"name": "Dashboard"})).unwrap();
        let id = 42;
        edit(&mut s, |cx| {
            cx.sheet_mut(1)?.slicers.push(Slicer {
                id,
                source: SlicerSource::Table { table: "SalesTable".into(), column: "Quarter".into(), selected: None },
                caption: "Quarter".into(),
                anchor: Anchor { cell: CellRef::new(1, 1), dx: 0.0, dy: 0.0, width: 160.0, height: 200.0, mode: AnchorMode::MoveOnly },
                columns: 1,
                name: String::new(),
                style: String::new(),
                row_height: None,
                imported_cache: Default::default(),
            });
            Ok(Json::Null)
        })
        .unwrap();
        let wb = &s.doc().unwrap().wb;
        assert_eq!(column_values(wb, 1, "SalesTable", "Quarter"), vec!["Q1".to_string(), "Q2".to_string()]);
        assert!(column_values(wb, 1, "NoSuchTable", "Quarter").is_empty());
        s.execute("slicer.toggle", json!({"slicer": id, "value": "Q1", "multi": false})).unwrap();
        assert!(s.doc().unwrap().wb.sheets[0].is_row_filtered(2), "row 3 (Q2) on Sheet1 should be filtered out");
        s.execute("slicer.delete", json!({"slicer": id})).unwrap();
        assert!(!s.doc().unwrap().wb.sheets[0].is_row_filtered(2), "deleting cross-sheet slicer clears filter on Sheet1");

        // 3. Unknown table on a slicer: reapply_slicer, selectAll, and delete are safe no-ops/removals.
        let orphan_id = 99;
        edit(&mut s, |cx| {
            cx.sheet_mut(1)?.slicers.push(Slicer {
                id: orphan_id,
                source: SlicerSource::Table { table: "MissingTable".into(), column: "Quarter".into(), selected: Some(vec!["Q1".into()]) },
                caption: "Quarter".into(),
                anchor: Anchor { cell: CellRef::new(1, 1), dx: 0.0, dy: 0.0, width: 160.0, height: 200.0, mode: AnchorMode::MoveOnly },
                columns: 1,
                name: String::new(),
                style: String::new(),
                row_height: None,
                imported_cache: Default::default(),
            });
            Ok(Json::Null)
        })
        .unwrap();
        s.execute("slicer.selectAll", json!({"slicer": orphan_id})).unwrap();
        s.execute("slicer.delete", json!({"slicer": orphan_id})).unwrap();
        assert!(s.doc().unwrap().wb.sheets[1].slicers.is_empty());
    }

    fn table_slicer_session() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1:B3", "values": [["Region", "Quarter"], ["East", "Q1"], ["West", "Q2"]]})).unwrap();
        s.execute("insert.table", json!({"range": "A1:B3", "name": "Sales"})).unwrap();
        s.execute("insert.slicer", json!({"table": "Sales", "column": "Region"})).unwrap();
        s.execute("insert.slicer", json!({"table": "Sales", "column": "Quarter"})).unwrap();
        s.execute("home.insertSheet", json!({"name": "Dashboard"})).unwrap();
        edit(&mut s, |cx| {
            let slicers = std::mem::take(&mut cx.sheet_mut(0)?.slicers);
            cx.sheet_mut(1)?.slicers = slicers;
            Ok(())
        })
        .unwrap();
        s
    }

    fn assert_slicer_cascade(command: &str, args: Json, remaining: &[&str]) {
        let mut s = table_slicer_session();
        let sources = |s: &Session| -> Vec<Slicer> {
            let wb = &s.doc().unwrap().wb;
            wb.sheet(wb.sheet_index("Dashboard").unwrap()).unwrap().slicers.clone()
        };
        let before = sources(&s);
        s.execute(command, args).unwrap();
        let after = sources(&s);
        let columns: Vec<_> = after
            .iter()
            .filter_map(|s| match &s.source {
                SlicerSource::Table { column, .. } => Some(column.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(columns, remaining, "{command}");
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(sources(&s), before, "undo {command}");
        s.execute("edit.redo", json!({})).unwrap();
        assert_eq!(sources(&s), after, "redo {command}");
    }

    #[test]
    fn table_slicer_cascade_on_convert() {
        assert_slicer_cascade("table.convertToRange", json!({"table": "Sales", "sheet": "Sheet1"}), &[]);
    }

    #[test]
    fn table_slicer_cascade_on_sheet_delete() {
        assert_slicer_cascade("home.deleteSheet", json!({"sheet": "Sheet1"}), &[]);
    }

    #[test]
    fn table_slicer_cascade_on_row_delete() {
        assert_slicer_cascade("home.deleteRows", json!({"rows": "1:3", "sheet": "Sheet1"}), &[]);
    }

    #[test]
    fn table_slicer_cascade_on_column_delete() {
        assert_slicer_cascade("home.deleteColumns", json!({"cols": "A:A", "sheet": "Sheet1"}), &["Quarter"]);
    }

    #[test]
    fn table_slicer_cascade_on_cell_delete() {
        assert_slicer_cascade("home.deleteCells", json!({"range": "A1:A3", "shift": "left", "sheet": "Sheet1"}), &["Quarter"]);
    }

    #[test]
    fn table_slicer_cascade_prevents_capture_by_later_rename() {
        let mut s = table_slicer_session();
        s.execute("table.convertToRange", json!({"table": "Sales", "sheet": "Sheet1"})).unwrap();
        s.execute("insert.table", json!({"range": "A1:B3", "name": "Replacement", "sheet": "Sheet1"})).unwrap();
        s.execute("table.rename", json!({"table": "Replacement", "name": "Sales", "sheet": "Sheet1"})).unwrap();
        assert!(s.doc().unwrap().wb.sheet(1).unwrap().slicers.is_empty());
    }

    #[test]
    fn table_slicer_cascade_preserves_slicer_on_header_rename() {
        let mut s = table_slicer_session();
        s.execute("range.setValues", json!({"sheet": "Sheet1", "range": "A1", "values": [["Area"]]})).unwrap();
        assert!(matches!(&s.doc().unwrap().wb.sheets[1].slicers[0].source, SlicerSource::Table { column, .. } if column == "Area"));
    }
}

#[cfg(test)]
mod tests;
