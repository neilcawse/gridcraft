use super::{
    Arc, CellRef, Ctx, EngineError, Json, Result, Session, Sheet, Visibility, bad, bool_param, edit, json, mark_changed_name_spans, ok,
    spans_changed, str_param, target_sheet,
};

pub(super) fn insert_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let name = match str_param(p, "name") {
        Some(n) => n.to_string(),
        None => s.doc()?.wb.next_sheet_name(),
    };
    s.doc()?.wb.check_sheet_name(&name, None).map_err(EngineError::Other)?;
    let d = s.doc_mut()?;
    let before = p.get("before").and_then(Json::as_u64).map(|v| v as usize);
    let idx = edit_doc(d, |cx| {
        // Excel inserts before the active sheet; the "+" button appends after it.
        let at = before.unwrap_or(cx.wb.active_sheet() + 1).min(cx.wb.sheets.len());
        cx.wb.sheets.insert(at, Arc::new(Sheet::new(name.clone())));
        // Names scoped to later sheets shift.
        for n in cx.wb.names.iter_mut() {
            if let Some(sc) = n.scope.as_mut()
                && *sc >= at
            {
                *sc += 1;
            }
        }
        cx.wb.set_active_sheet(at);
        *cx.sel = crate::Selection::default();
        cx.structural = true;
        Ok(at)
    })?;
    d.sheet_selections.insert(idx.min(d.sheet_selections.len()), crate::Selection::default());
    Ok(json!({"index": idx, "name": name}))
}

fn edit_doc<R>(d: &mut crate::DocState, f: impl FnOnce(&mut Ctx) -> Result<R>) -> Result<R> {
    crate::cmd::commit(d, f)
}

pub(super) fn delete_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let d = s.doc()?;
    if d.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    if d.wb.sheets.iter().filter(|s| s.visibility == Visibility::Visible).count() <= 1 {
        return Err(EngineError::Other("A workbook must contain at least one visible worksheet.".into()));
    }
    let name = d.wb.sheet(i).map(|s| s.name.clone()).unwrap_or_default();
    let order: Vec<String> = d.wb.sheets.iter().map(|s| s.name.clone()).collect();
    let before = Arc::clone(&d.wb);
    let d = s.doc_mut()?;
    edit_doc(d, |cx| {
        // Rewrite drop-down sources while a deleted source still resolves to its old length.
        // References to the deleted sheet become #REF!, like formulas; the deleted sheet's own
        // objects are not rewritten. Charts and linked cells follow `rewrite_references` below.
        crate::cmd::edit::rewrite_cell_links(&mut cx.wb, Some(i), |_, e| gridcraft_formula::adjust::delete_sheet(e, &name, &order));
        cx.wb.sheets.remove(i);
        super::super::slicer::remove_orphaned_table_slicers(&before, &mut cx.wb);
        let new_order: Vec<String> = cx.wb.sheets.iter().map(|s| s.name.clone()).collect();
        let mut forgotten = Vec::new();
        for (si, sh) in cx.wb.sheets.iter().enumerate() {
            for (c, cell) in sh.cells.iter() {
                let Some(f) = cell.formula.as_ref() else { continue };
                // Only formulas whose tree or 3-D span changes are forgotten.
                let reads_changed = f.with_expr(|e| {
                    let ne = gridcraft_formula::adjust::delete_sheet(e.clone(), &name, &order);
                    ne != *e || spans_changed(e, &order, &new_order)
                });
                if reads_changed == Some(true) {
                    forgotten.push((si, c));
                }
            }
        }

        cx.wb.names.retain(|n| n.scope != Some(i));
        // Every reference into the deleted sheet becomes #REF!.
        cx.wb.rewrite_references(&|_, e| gridcraft_formula::adjust::delete_sheet(e, &name, &order));
        crate::cmd::edit::rewrite_python_refs(&mut cx.wb, &|_, e| gridcraft_formula::adjust::delete_sheet(e, &name, &order))?;
        // A PivotTable source naming the deleted sheet's name (`Data!rData`), which the formula
        // rewrite leaves as a name, can't be found either: it becomes #REF! like a range source.
        let on_deleted = |pt: &gridcraft_model::PivotTable| gridcraft_core::split_sheet(&pt.source).0.is_some_and(|s| s.eq_ignore_ascii_case(&name));
        for si in 0..cx.wb.sheets.len() {
            if !cx.wb.sheets[si].pivots.iter().any(on_deleted) {
                continue;
            }
            let Some(sh) = cx.wb.sheet_mut(si) else { continue };
            for pt in sh.pivots.iter_mut().filter(|pt| on_deleted(pt)) {
                pt.source = gridcraft_core::CellError::Ref.as_str().to_owned();
            }
        }
        for &(si, c) in &forgotten {
            if let Some(cell) = cx.wb.sheet_mut(si).and_then(|sh| sh.cells.get_mut(c)) {
                super::edit::forget_value(cell);
            }
        }
        cx.changed.extend(forgotten);
        for n in cx.wb.names.iter_mut() {
            if let Some(sc) = n.scope.as_mut()
                && *sc > i
            {
                *sc -= 1;
            }
        }
        mark_changed_name_spans(cx, &order, &new_order);
        if cx.wb.active_sheet() >= cx.wb.sheets.len() || cx.wb.active_sheet() > i {
            cx.wb.set_active_sheet(cx.wb.active_sheet().saturating_sub(1).min(cx.wb.sheets.len().saturating_sub(1)));
        }
        *cx.sel = crate::Selection::default();
        cx.structural = true;
        Ok(())
    })?;
    if i < d.sheet_selections.len() {
        d.sheet_selections.remove(i);
    }
    ok()
}

pub(super) fn rename_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    let Some(name) = str_param(p, "name").map(|n| n.trim_matches(|c: char| c.is_whitespace() && !c.is_ascii_control()).to_string()) else {
        return Err(bad("sheet.rename", "missing `name`"));
    };
    s.doc()?.wb.check_sheet_name(&name, Some(i)).map_err(EngineError::Other)?;
    edit(s, |cx| {
        let old = cx.wb.sheet(i).map(|s| s.name.clone()).unwrap_or_default();
        cx.sheet_mut(i)?.name = name.clone();
        // Every reference the workbook holds follows the sheet.
        cx.wb.rewrite_references(&|_, e| gridcraft_formula::adjust::rename_sheet(e, &old, &name));
        let on_old = |sheet: Option<String>| sheet.is_some_and(|s| s.eq_ignore_ascii_case(&old));
        // A PivotTable source that names the sheet (`Data!$A$1:$C$9`, `Data!rData`) was rewritten
        // above; one bound to a definition stays bound to it under the new text. A PivotChart and
        // a slicer follow their PivotTable's sheet. Only a sheet holding one of these is copied,
        // so the others stay shared with undo snapshots.
        let stale_binding = |pt: &gridcraft_model::PivotTable| {
            pt.binding.0.as_ref().is_some_and(|b| {
                let (sheet, body) = gridcraft_core::split_sheet(&b.text);
                b.text != pt.source && on_old(sheet) && pt.source == format!("{}!{body}", gridcraft_core::quote_sheet(&name))
            })
        };
        let reaches = |sh: &Sheet| {
            sh.pivots.iter().any(stale_binding)
                || sh.charts.iter().any(|ch| on_old(ch.pivot.as_deref().and_then(crate::pivot::parse_chart_link).map(|(sheet, _)| sheet)))
                || sh.slicers.iter().any(|sl| {
                    matches!(&sl.source, gridcraft_model::SlicerSource::Pivot { pivots, .. } if pivots.iter().any(|p| p.sheet.eq_ignore_ascii_case(&old)))
                })
        };
        for si in 0..cx.wb.sheets.len() {
            if !cx.wb.sheets.get(si).is_some_and(|sh| reaches(sh)) {
                continue;
            }
            let Some(sh) = cx.wb.sheet_mut(si) else { continue };
            for ch in sh.charts.iter_mut() {
                if let Some((sheet, pivot)) = ch.pivot.as_deref().and_then(crate::pivot::parse_chart_link)
                    && sheet.eq_ignore_ascii_case(&old)
                {
                    ch.pivot = Some(crate::pivot::chart_link(&name, &pivot));
                }
            }
            for sl in sh.slicers.iter_mut() {
                if let gridcraft_model::SlicerSource::Pivot { pivots, .. } = &mut sl.source {
                    for p in pivots.iter_mut().filter(|p| p.sheet.eq_ignore_ascii_case(&old)) {
                        p.sheet = name.clone();
                    }
                }
            }
            for pt in sh.pivots.iter_mut() {
                if stale_binding(pt)
                    && let Some(b) = pt.binding.0.as_mut()
                {
                    b.text.clone_from(&pt.source);
                }
            }
        }
        // Kept content: PivotTables kept as read whose source was renamed above, kept tabs'
        // sheet-scoped names, and the chart formulas behind kept tabs (patched in place; one that
        // can't be is left as read, and the save leaves that tab out).
        gridcraft_xlsx::rename_kept_pivot_sources(&mut cx.wb, &old, &name);
        gridcraft_xlsx::rewrite_kept_names(&mut cx.wb, |e| gridcraft_formula::adjust::rename_sheet(e, &old, &name));
        gridcraft_xlsx::rename_kept_chart_refs(&mut cx.wb, &old, &name);
        crate::cmd::edit::rewrite_cell_links(&mut cx.wb, None, |_, e| gridcraft_formula::adjust::rename_sheet(e, &old, &name));
        for n in &cx.wb.names {
            if gridcraft_formula::parse_name(&n.formula).is_ok() {
                // The same cells, under the sheet's new name.
                cx.moved_names.push(n.name.to_lowercase());
            }
        }
        crate::cmd::edit::rewrite_python_refs(&mut cx.wb, &|_, e| gridcraft_formula::adjust::rename_sheet(e, &old, &name))?;
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// Points a copied sheet's chart references at the copy: text naming `base` names `copy`.
/// Text that names no other sheet is kept as written (a leading `=` included).
fn retarget_copied_charts(sh: &mut gridcraft_model::Sheet, base: &str, copy: &str) {
    let fix = |t: &mut String| {
        let Ok(e) = gridcraft_formula::parse(t.trim_start_matches('=')) else { return };
        let before = gridcraft_formula::print(&e);
        let after = gridcraft_formula::print(&gridcraft_formula::adjust::rename_sheet(e, base, copy));
        if after != before {
            *t = if t.starts_with('=') { format!("={after}") } else { after };
        }
    };
    for ch in &mut sh.charts {
        for se in &mut ch.series {
            fix(&mut se.values);
            for t in [&mut se.categories, &mut se.name, &mut se.bubble_sizes].into_iter().flatten() {
                fix(t);
            }
        }
        if let Some(t) = ch.source.as_mut() {
            fix(t);
        }
    }
}

pub(super) fn move_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    let copy = bool_param(p, "copy").unwrap_or(false);
    let to = p.get("to").and_then(Json::as_u64).map(|v| v as usize).ok_or_else(|| bad("sheet.move", "missing `to`"))?;
    let old_order: Vec<String> = s.doc()?.wb.sheets.iter().map(|sh| sh.name.clone()).collect();
    edit(s, |cx| {
        let n = cx.wb.sheets.len();
        let Some(src) = cx.wb.sheets.get(i).cloned() else { return Err(bad("sheet.move", "no such sheet")) };
        if copy {
            let mut sh = (*src).clone();
            // The copy is a sheet of its own, not the one it was copied from.
            sh.uid = gridcraft_model::SheetUid::fresh();
            sh.copied_in_session = true;
            let base = sh.name.clone();
            sh.name = copied_sheet_name(&cx.wb, &base);
            // A copied sheet's charts plot the copy's own data, as Excel's do (its formulas keep
            // what they name).
            let copy_name = sh.name.clone();
            retarget_copied_charts(&mut sh, &base, &copy_name);
            // The tables come along under names of their own (table names are unique).
            let renames = copied_table_names(&cx.wb, &sh.tables);
            sh.preserved = None; // kept file content (form controls, OLE objects…) stays with the original
            // Object ids are unique across the workbook (selection and the `{kind, id}` commands
            // rely on it), so the copied objects get fresh ones (free ones, even when a file used
            // the largest id).
            let count = sh.charts.len()
                + sh.images.len()
                + sh.shapes.len()
                + sh.tables.len()
                + sh.slicers.len()
                + sh.controls.len()
                + sh.groups.len()
                + sh.opaque_drawings.len();
            let ids = cx.wb.free_object_ids(count);
            if ids.len() < count {
                return Err(bad("sheet.move", "no free object ids are left for the copied objects"));
            }
            let mut ids = ids.into_iter();
            let mut fresh = || ids.next().unwrap_or(u32::MAX);
            use gridcraft_model::DrawingRef;
            let mut remap = std::collections::HashMap::new();
            let mut reassign = |id: &mut u32, reference: fn(u32) -> DrawingRef| {
                let old = reference(*id);
                *id = fresh();
                remap.insert(old, reference(*id));
            };
            sh.charts.iter_mut().for_each(|o| reassign(&mut o.id, DrawingRef::Chart));
            sh.images.iter_mut().for_each(|o| reassign(&mut o.id, DrawingRef::Image));
            sh.shapes.iter_mut().for_each(|o| reassign(&mut o.id, DrawingRef::Shape));
            sh.opaque_drawings.iter_mut().for_each(|o| reassign(&mut o.id, DrawingRef::Opaque));
            sh.groups.iter_mut().for_each(|g| reassign(&mut g.id, DrawingRef::Group));
            for g in &mut sh.groups {
                g.members.retain_mut(|r| {
                    remap.get(r).is_some_and(|&new| {
                        *r = new;
                        true
                    })
                });
                g.member_rotations.retain_mut(|(r, _)| {
                    remap.get(r).is_some_and(|&new| {
                        *r = new;
                        true
                    })
                });
                if let Some(file) = &mut g.file {
                    for member in &mut file.members {
                        if let Some(&new) = remap.get(&member.reference) {
                            member.reference = new;
                        }
                    }
                    for (r, _) in &mut file.member_rotations {
                        if let Some(&new) = remap.get(r) {
                            *r = new;
                        }
                    }
                }
            }
            for slicer in &mut sh.slicers {
                let old = slicer.id;
                slicer.id = fresh();
                slicer.imported_cache = Default::default();
                remap.insert(DrawingRef::Slicer(old), DrawingRef::Slicer(slicer.id));
            }
            sh.drawing_files = sh.drawing_files.drain().filter_map(|(r, f)| remap.get(&r).map(|&new| (new, f))).collect();
            sh.drawing_names = sh.drawing_names.drain().filter_map(|(r, name)| remap.get(&r).map(|&new| (new, name))).collect();
            sh.drawing_order = sh.drawing_order.drain().filter_map(|(r, order)| remap.get(&r).map(|&new| (new, order))).collect();
            // Tables of their own: nothing bound to the original's (a PivotTable's source) is bound to them.
            let mut retargets = Vec::with_capacity(renames.len());
            for (t, name) in sh.tables.iter_mut().zip(renames) {
                t.id = fresh();
                t.uid = Default::default();
                t.xlsx_name = None;
                retargets.push((std::mem::replace(&mut t.name, name), t.name.clone()));
            }
            let mut control_files = std::mem::take(&mut sh.control_files);
            for c in &mut sh.controls {
                let old = c.id;
                c.id = fresh();
                if let Some(file) = control_files.remove(&old) {
                    sh.control_files.insert(c.id, file);
                }
            }
            let at = to.min(n);
            // The copy gets its own copies of the sheet's names, referring to the copy, and of
            // the workbook's names that refer to the sheet (`Data (2)!Global` beside workbook
            // `Global`), unless a name of the sheet shadows them there.
            // A legacy-grid `.xls` name's copy stays on the BIFF8 grid: its relative parts are the
            // same offsets from the cell using it.
            let local_copy = |nm: &gridcraft_model::DefinedName, formula: String| gridcraft_model::DefinedName {
                name: nm.name.clone(),
                scope: Some(at),
                formula,
                comment: nm.comment.clone(),
                hidden: nm.hidden,
                uid: Default::default(),
                legacy_grid: nm.legacy_grid,
            };
            let rename = |e| gridcraft_formula::adjust::rename_sheet(e, &base, &sh.name);
            let mut seen = std::collections::HashSet::new();
            let mut copies = Vec::new();
            // Source locals take priority regardless of where they occur in the workbook's list.
            // Readers can retain duplicate definitions; as in Workbook::name, the first wins.
            for nm in cx.wb.names.iter().filter(|nm| nm.scope == Some(i)) {
                if seen.insert(nm.name.to_ascii_lowercase()) {
                    let formula = gridcraft_formula::parse_name(&nm.formula)
                        .map(|e| gridcraft_formula::print(&rename(e)))
                        .unwrap_or_else(|_| nm.formula.clone());
                    copies.push(local_copy(nm, formula));
                }
            }
            // Names inherited from an in-session copy keep their original table bindings.
            let retarget_from = if src.copied_in_session { copies.len() } else { 0 };
            for nm in cx.wb.names.iter().filter(|nm| nm.scope.is_none()) {
                if nm.name.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("_xl")) || !seen.insert(nm.name.to_ascii_lowercase()) {
                    continue;
                }
                if let Ok(e) = gridcraft_formula::parse_name(&nm.formula)
                    && refers_to_copied_sheet(&e, &base, &retargets)
                {
                    copies.push(local_copy(nm, gridcraft_formula::print(&rename(e))));
                }
            }
            for nm in cx.wb.names.iter_mut() {
                if let Some(sc) = nm.scope.as_mut()
                    && *sc >= at
                {
                    *sc += 1;
                }
            }
            cx.wb.sheets.insert(at, Arc::new(sh));
            cx.wb.set_active_sheet(at);
            // Cells and other table consumers still follow the newest copy's tables.
            for (old, new) in &retargets {
                cx.wb.retarget_table_on_sheet(at, old, new, &mut copies[retarget_from..]);
            }
            cx.wb.names.extend(copies);
        } else {
            let sh = cx.wb.sheets.remove(i);
            let at = to.min(n - 1);
            cx.wb.sheets.insert(at, sh);
            cx.wb.set_active_sheet(at);
            // Sheet-level names follow their sheet.
            for nm in cx.wb.names.iter_mut() {
                if let Some(sc) = nm.scope.as_mut() {
                    *sc = match *sc {
                        x if x == i => at,
                        x if i < x && x <= at => x - 1,
                        x if at <= x && x < i => x + 1,
                        x => x,
                    };
                }
            }
        }
        let new_order: Vec<String> = cx.wb.sheets.iter().map(|sh| sh.name.clone()).collect();
        for si in 0..cx.wb.sheets.len() {
            let keys: Vec<(CellRef, Arc<gridcraft_model::Formula>)> =
                cx.wb.sheets.get(si).map(|sh| sh.cells.iter().filter_map(|(c, x)| x.formula.clone().map(|f| (c, f))).collect()).unwrap_or_default();
            let Some(sh) = cx.wb.sheet_mut(si) else { continue };
            for (c, f) in keys {
                if let Some(e) = f.expr_arc()
                    && spans_changed(&e, &old_order, &new_order)
                    && let Some(cell) = sh.cells.get_mut(c)
                {
                    super::edit::forget_value(cell);
                    cx.changed.push((si, c));
                }
            }
        }
        mark_changed_name_spans(cx, &old_order, &new_order);
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// A copy starts at ` (2)` or increments the source's trailing `(n)`, keeping its separator
/// if the candidate fits. Otherwise shorten the base to fit a spaced suffix in 31 characters,
/// then trim trailing whitespace. Skip occupied candidates and use `Sheet` for a blank base.
fn copied_sheet_name(wb: &gridcraft_model::Workbook, source: &str) -> String {
    use std::fmt::Write;

    let (mut base, mut separator, mut k) = copy_number(source);
    let mut candidate = String::new();
    loop {
        let keep = gridcraft_model::MAX_SHEET_NAME_UNITS.saturating_sub(k.ilog10() as usize + " (1)".len());
        let prefix = gridcraft_model::sheet_name_prefix(base, keep);
        let (prefix, suffix_separator) =
            if prefix.len() == base.len() || (separator.is_empty() && gridcraft_model::sheet_name_prefix(base, keep + 1).len() == base.len()) {
                (base, separator)
            } else {
                (prefix.trim_end(), " ")
            };
        candidate.clear();
        candidate.push_str(if prefix.trim_start().is_empty() { "Sheet" } else { prefix });
        let tail = candidate.len();
        let _ = write!(candidate, "{suffix_separator}({k})");
        let collides = |name: &str| name.ends_with(&candidate[tail..]) && gridcraft_formula::same_name(name, &candidate);
        // Kept chart, dialog and macro tabs are absent from `wb.sheets`. A worksheet with the
        // same name would displace the kept tab on export.
        let kept_collision = wb.preserved.as_deref().is_some_and(|p| p.sheets.iter().any(|s| collides(&s.name)));
        if !wb.sheets.iter().any(|sh| collides(&sh.name)) && !kept_collision {
            break;
        }
        if let Some(next) = k.checked_add(1) {
            k = next;
        } else {
            // The numbered sequence does not fit in u64. Fall back to the ordinary suffix.
            (base, separator, k) = (source, " ", 2);
        }
    }
    candidate
}

/// Parse a final decimal suffix without confusing an unnumbered sheet with a copy.
fn copy_number(name: &str) -> (&str, &'static str, u64) {
    if let Some((stem, digits)) = name.strip_suffix(')').and_then(|s| s.rsplit_once('('))
        && !stem.trim().is_empty()
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        let (base, separator) = stem.strip_suffix(' ').map_or((stem, ""), |base| (base, " "));
        if !digits.starts_with('0')
            && let Ok(n) = digits.parse::<u64>()
            && let Some(next) = n.checked_add(1)
        {
            return (base, separator, next);
        }
        // Keep the previous behavior for padded and out-of-range spaced suffixes.
        if separator == " " {
            return (base, separator, 2);
        }
    }
    (name, " ", 2)
}

/// Whether a workbook name explicitly uses the source sheet or one of its tables. Match the
/// sheet selectors rewritten by `rename_sheet`, and the structured tokens retargeted by X23.
fn refers_to_copied_sheet(e: &gridcraft_formula::Expr, source: &str, retargets: &[(String, String)]) -> bool {
    use gridcraft_formula::{Expr, SheetSel};
    let matches_source = |name: &str| name.eq_ignore_ascii_case(source);
    let mut found = false;
    let uses_source = |x: &Expr| match x {
        Expr::Ref(r) => match &r.sheet {
            SheetSel::Named(n) => matches_source(n),
            SheetSel::Span(a, b) if !a.starts_with('[') => matches_source(a) || matches_source(b),
            _ => false,
        },
        Expr::Name(n) => n.rsplit_once('!').is_some_and(|(sheet, _)| matches_source(sheet)),
        Expr::Struct(r) => retargets.iter().any(|(old, _)| r.table.eq_ignore_ascii_case(old)),
        _ => false,
    };
    e.walk(&mut |x| found = found || uses_source(x));
    found
}

/// Names for the copies of `tables` (the tables of a sheet being copied), in order.
///
/// In two Excel-saved public files, copied names append one more than the copy's saved table
/// id: `Table6` became `Table69` (id 8) and `Table610` (id 9), and `Table3` became `Table38`
/// (id 7). GridCraft doesn't retain Excel's table ids and writes them in sheet order, so the
/// suffix starts at `N + k + 1` for `N` existing tables and the `k`th copy (from 1).
///
/// The synthetic Excel for Mac probes confirm this order for successive multi-table copies and
/// a skip over a taken defined name. Gapped ids and multi-table collisions remain unmeasured.
fn copied_table_names(wb: &gridcraft_model::Workbook, tables: &[gridcraft_model::Table]) -> Vec<String> {
    if tables.is_empty() {
        return Vec::new();
    }
    use gridcraft_core::valid_table_name;
    use gridcraft_formula::fold_name;
    // Names given to earlier tables of this copy.
    let mut allocated = std::collections::HashSet::new();
    let mut next = wb.sheets.iter().map(|s| s.tables.len()).sum::<usize>() + 1;
    tables
        .iter()
        .map(|t| {
            next += 1;
            let base = if valid_table_name(&t.name) && !gridcraft_model::workbook::reserved_name(&t.name) { t.name.as_str() } else { "Table" };
            let normalized_r = base.eq_ignore_ascii_case("R_");
            let base_len = base.chars().count();
            let fit = |tail: String| {
                // P4: a full-length source was shortened to 254 characters including the suffix.
                let keep = if base_len + tail.len() > 255 { 254 - tail.len() } else { base_len };
                let mut name: String = base.chars().take(keep).collect();
                name.push_str(&tail);
                name
            };
            (next..)
                .map(|n| {
                    // P3: Excel's formula-visible name R_ copied as R__3, not R_3.
                    if !normalized_r {
                        let name = fit(n.to_string());
                        if valid_table_name(&name) {
                            return name;
                        }
                    }
                    fit(format!("_{n}"))
                })
                .find(|name| !wb.table_name_taken(name, None) && allocated.insert(fold_name(name)))
                .unwrap_or_default()
        })
        .collect()
}

pub(super) fn tab_color(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let c = crate::cmd::format::color_param(p.get("color"));
    edit(s, |cx| {
        cx.sheet_mut(i)?.tab_color = c.filter(|c| *c != gridcraft_model::Color::Auto);
        Ok(Json::Null)
    })
}

pub(super) fn hide_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    if s.doc()?.wb.sheets.iter().filter(|s| s.visibility == Visibility::Visible).count() <= 1 {
        return Err(EngineError::Other("A workbook must contain at least one visible worksheet.".into()));
    }
    edit(s, |cx| {
        cx.sheet_mut(i)?.visibility = Visibility::Hidden;
        if cx.wb.active_sheet() == i {
            cx.wb.set_active_sheet(cx.wb.sheets.iter().position(|s| s.visibility == Visibility::Visible).unwrap_or(0));
        }
        Ok(Json::Null)
    })
}

pub(super) fn unhide_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    if p.get("sheet").is_none() {
        let hidden: Vec<String> = s.doc()?.wb.sheets.iter().filter(|s| s.visibility != Visibility::Visible).map(|s| s.name.clone()).collect();
        if hidden.is_empty() {
            return Err(EngineError::Other("No sheets are hidden.".into()));
        }
        s.ui_requests.push(crate::UiRequest::Dialog("unhideSheet".into(), json!({"sheets": hidden})));
        return ok();
    }
    let i = target_sheet(s, p)?;
    edit(s, |cx| {
        cx.sheet_mut(i)?.visibility = Visibility::Visible;
        cx.wb.set_active_sheet(i);
        Ok(Json::Null)
    })
}

pub(super) fn activate(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let d = s.doc_mut()?;
    d.wb_switch_sheet(i);
    Ok(json!({"sheet": i, "name": d.wb.active().map(|s| s.name.clone())}))
}

pub(super) fn step_sheet(s: &mut Session, dir: isize) -> Result<Json> {
    let d = s.doc()?;
    let mut i = d.wb.active_sheet();
    while let Some(next) = i.checked_add_signed(dir) {
        let Some(sheet) = d.wb.sheet(next) else { break };
        if sheet.visibility == Visibility::Visible {
            s.doc_mut()?.wb_switch_sheet(next);
            return ok();
        }
        i = next;
    }
    // No visible sheet in this direction: keep the current sheet and its selection.
    ok()
}
