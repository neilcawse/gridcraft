//! What kept sheets name: their sheet-scoped defined names and the chart formulas behind them.
//!
//! A kept sheet is written back as it was, but its names are formulas over the workbook's own
//! sheets and cells (`Rate` = `Data!$A$1`), and the kept macro cells call them. They are rewritten
//! by the edits that move or rename what they name, as the workbook's own names are. The series
//! formulas of a kept chart sheet follow a worksheet's rename too.

use gridcraft_formula::Expr;

use super::{Arc, Workbook};

/// Rewrites the formula of every defined name scoped to a kept sheet of `wb` through `rewrite`:
/// the edit that renamed a sheet, deleted it, or moved the cells a name refers to. A name that
/// `rewrite` leaves as it is stays exactly as the file spelled it, and so does one whose formula
/// can't be read.
pub fn rewrite_kept_names(wb: &mut Workbook, rewrite: impl Fn(Expr) -> Expr) {
    let Some(p) = wb.preserved.as_mut() else { return };
    let mut rewritten: Vec<(usize, usize, String)> = vec![];
    for (si, sheet) in p.sheets.iter().enumerate() {
        for (ni, name) in sheet.names.iter().enumerate() {
            // The names of the workbook are read and written through the same conversions.
            let Ok(expr) = gridcraft_formula::parse_name(&crate::fmla::from_file(name.formula.trim())) else { continue };
            let new = rewrite(expr.clone());
            if new != expr {
                rewritten.push((si, ni, crate::fmla::text_to_file(&gridcraft_formula::print(&new))));
            }
        }
    }
    if rewritten.is_empty() {
        return;
    }
    let p = Arc::make_mut(p);
    for (si, ni, formula) in rewritten {
        if let Some(name) = p.sheets.get_mut(si).and_then(|s| s.names.get_mut(ni)) {
            name.formula = formula;
        }
    }
}

/// After worksheet `old` of `wb` was renamed `new`: the chart formulas (`<c:f>`, ECMA-376 Part 1
/// §21.2.2.65) behind kept tabs that name it name `new`, patched in place by the reader's repair
/// patcher ([`super::repair_kept_chart_refs`]) so the rest of each part is kept byte for byte. A
/// part that can't be patched safely is left as read; the save then leaves out the kept tabs
/// whose charts plot it, with its warning, as it does for any kept chart plotting a sheet no
/// longer in the workbook. Nothing is copied when no kept chart names `old`.
pub fn rename_kept_chart_refs(wb: &mut Workbook, old: &str, new: &str) {
    let Some(p) = wb.preserved.as_mut() else { return };
    let names_old = |q: &gridcraft_model::PreservedPart| {
        q.content_type.contains("chart") && super::write::plotted_sheets(q).is_none_or(|names| names.iter().any(|n| names_sheet(n, old)))
    };
    if p.sheets.is_empty() || !p.parts.iter().any(names_old) {
        return;
    }
    super::repair_kept_chart_refs(Arc::make_mut(p), |a, b| {
        if a.is_empty() || a.starts_with('[') {
            return Ok(None);
        }
        let Some(b) = b else { return Ok(a.eq_ignore_ascii_case(old).then(|| super::sheet_prefix(new, None))) };
        if !a.eq_ignore_ascii_case(old) && !b.eq_ignore_ascii_case(old) {
            return Ok(None);
        }
        let end = |s: &str| if s.eq_ignore_ascii_case(old) { new.to_string() } else { s.to_string() };
        Ok(Some(super::sheet_prefix(&end(a), Some(&end(b)))))
    });
}

/// Whether a chart formula's sheet qualifier (`Data`, or a 3-D span `Jan:Mar`) names `sheet`.
fn names_sheet(qualifier: &str, sheet: &str) -> bool {
    qualifier.eq_ignore_ascii_case(sheet)
        || qualifier.split_once(':').is_some_and(|(a, b)| a.eq_ignore_ascii_case(sheet) || b.eq_ignore_ascii_case(sheet))
}
