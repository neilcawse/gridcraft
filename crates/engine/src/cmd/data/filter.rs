use super::sort::sort_key;
use super::{
    AutoFilter, CellRef, EngineError, FilterCriterion, Json, Ordering, RangeRef, Result, Session, Sheet, Value, Workbook, bad, bool_param, col_param,
    data_target, edit, json,
};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------- filter

/// Toggles an AutoFilter on the active table or worksheet selection.
pub(super) fn toggle_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let (sheet, r) = data_target(s, p, "data.filter")?;
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    // The active cell belongs to the active sheet: on another sheet the table is the one at `range`.
    let at = if sheet == s.doc()?.wb.active_sheet() { s.doc()?.selection.active } else { r.start };
    let has = s.doc()?.wb.sheet(sheet).is_some_and(|sh| sh.autofilter.is_some());
    let in_table = s.doc()?.wb.sheet(sheet).and_then(|sh| sh.table_at(at).map(|t| t.name.clone()));
    if let Some(name) = in_table {
        // An explicit range over part of the table is refused, as when installing a filter on it.
        if p.get("range").is_some()
            && let Some(sh) = s.doc()?.wb.sheet(sheet)
            && let Some(t) = sh.tables.iter().find(|t| t.name == name)
            && t.range.intersects(&r)
            && !(t.header_row
                && t.range.start.row == r.start.row
                && t.range.contains(r.start)
                && t.range.contains(r.end)
                && r.start.col == t.range.start.col
                && r.end.col == t.range.end.col
                && t.data_range().is_none_or(|data| r.end.row >= data.end.row))
        {
            return Err(bad("data.filter", "a filter range can't overlap a table; filter inside the table instead"));
        }
        return edit(s, |cx| {
            let sh = cx.sheet_mut(sheet)?;
            let Some(i) = sh.tables.iter().position(|t| t.name == name) else { return Ok(Json::Null) };
            let t = &mut sh.tables[i];
            t.filter_button = !t.filter_button;
            if !t.filter_button && clear_table_filter(sh, i) {
                apply_filters(&mut cx.wb, sheet, Some(i), false);
                cx.structural = true;
            }
            Ok(Json::Null)
        });
    }
    if has {
        return edit(s, |cx| {
            let sh = cx.sheet_mut(sheet)?;
            // Only this worksheet filter is being removed. Other filters remain active.
            if let Some(af) = &mut sh.autofilter
                && !af.criteria.is_empty()
            {
                af.criteria.clear();
                apply_filters(&mut cx.wb, sheet, None, true);
            }
            cx.sheet_mut(sheet)?.autofilter = None;
            cx.structural = true;
            Ok(json!({"filter": false}))
        });
    }
    install_filter(s, p)
}

/// Turn a sheet AutoFilter on over `p.range`, or over the data range of the selection.
///
/// A sheet AutoFilter never overlaps a table, because a file can't hold one (Excel refuses
/// `Range("A1:C8").AutoFilter` over part of a table, and from a cell outside a table it leaves the
/// table's cells out of the region). Inside a table the filter covers the table from its header
/// row, which is saved as the table's own filter, and takes over the criteria the table already
/// had so there is one filter to save.
fn install_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let (sheet, mut r) = data_target(s, p, "data.filter")?;
    {
        let d = s.doc()?;
        let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
        if p.get("range").is_none() && sh.table_at(d.selection.active).is_none() && d.selection.current().is_single() {
            r = crate::selection::current_region_outside_tables(sh, d.selection.active);
        }
        // A selected header row filters the data below it (#201).
        if p.get("range").is_none() && r.height() == 1 {
            let region = match sh.table_at(r.start) {
                Some(t) => t.data_range().map(|dr| RangeRef::new(t.range.start, dr.end)).unwrap_or(t.range),
                None => crate::selection::current_region_outside_tables(sh, r.start),
            };
            if region.end.row > r.end.row {
                r = RangeRef::new(r.start, CellRef::new(region.end.row, r.end.col));
            }
        }
    }
    let Some(sh) = s.doc()?.wb.sheet(sheet) else { return Err(EngineError::NoDocument) };
    // The table whose header row the filter starts on, when it lies inside that table.
    let host =
        sh.tables.iter().position(|t| t.header_row && t.range.start.row == r.start.row && t.range.contains(r.start) && t.range.contains(r.end));
    if host.is_none() && sh.tables.iter().any(|t| t.range.intersects(&r)) {
        return Err(bad("data.filter", "a filter range can't overlap a table; filter inside the table instead"));
    }
    // A narrower range would leave out the table's criteria on the columns it doesn't cover, and saving would drop them.
    if let Some(t) = host.and_then(|i| sh.tables.get(i)) {
        if t.data_range().is_some_and(|data| r.end.row < data.end.row) {
            return Err(bad("data.filter", "filter the table's full data range"));
        }
        let shift = r.start.col.saturating_sub(t.range.start.col);
        if t.filter.iter().any(|(o, _)| o.checked_sub(shift).is_none_or(|c| c >= r.width())) {
            return Err(bad("data.filter", "the table is filtered on a column this range leaves out; filter the table's full width"));
        }
    }
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        let mut criteria = vec![];
        if let Some(t) = host.and_then(|i| sh.tables.get_mut(i)) {
            // The criteria are saved with the table only while its filter buttons are on.
            t.filter_button = true;
            let shift = r.start.col.saturating_sub(t.range.start.col);
            criteria = std::mem::take(&mut t.filter).into_iter().filter_map(|(o, c)| Some((o.checked_sub(shift)?, c))).collect();
        }
        sh.autofilter = Some(AutoFilter { range: r, criteria });
        Ok(json!({"filter": true, "range": r.a1()}))
    })
}

/// Applies, updates, or clears an AutoFilter criterion on a column.
pub(super) fn filter_by(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = s.doc()?.wb.active_sheet();
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    let Some(sh) = s.doc()?.wb.sheet(sheet) else { return Err(EngineError::NoDocument) };
    // Omission keeps the legacy install/proxy behavior. Null or empty explicitly targets the worksheet.
    let (name, worksheet_only) = match p.get("table") {
        None => (None, false),
        Some(Json::Null) => (None, true),
        Some(Json::String(name)) if name.trim().is_empty() => (None, true),
        Some(Json::String(name)) => (Some(name.as_str()), false),
        Some(_) => return Err(bad("data.filterBy", "`table` must be a name, null, or empty")),
    };
    let table = name
        .map(|name| {
            sh.tables
                .iter()
                .position(|t| t.name.eq_ignore_ascii_case(name) && t.filter_button && t.autofilter_range().is_some())
                .ok_or_else(|| bad("data.filterBy", format!("no table named `{name}` with filter buttons on the active sheet")))
        })
        .transpose()?;
    let range = match (table.and_then(|i| sh.tables.get(i)), &sh.autofilter) {
        (Some(t), _) => t.range,
        (None, Some(a)) => a.range,
        (None, None) if worksheet_only => return Err(bad("data.filterBy", "no worksheet AutoFilter on the active sheet")),
        (None, None) => {
            install_filter(s, &json!({}))?;
            s.doc()?.wb.sheet(sheet).and_then(|sh| sh.autofilter.as_ref()).map(|af| af.range).ok_or_else(|| EngineError::Other("no filter".into()))?
        }
    };
    let col = match col_param(p.get("column"), range.start.col) {
        Some(c) => c,
        // A number too large to be a column is outside the filter range, not a missing parameter.
        None if p.get("column").is_some_and(|v| v.as_u64().is_some()) => return Err(bad("data.filterBy", "column outside the filter range")),
        None => return Err(bad("data.filterBy", "missing `column`")),
    };
    let Some(off) = col.checked_sub(range.start.col).filter(|_| col <= range.end.col) else {
        return Err(bad("data.filterBy", "column outside the filter range"));
    };
    let crit = if bool_param(p, "clear").unwrap_or(false) {
        None
    } else if let Some(vals) = p.get("values").and_then(Json::as_array) {
        let mut values: Vec<String> = vals.iter().map(crate::cmd::edit::json_to_input).collect();
        let identities: Vec<String> = p
            .get("identities")
            .and_then(Json::as_array)
            .map(|arr| arr.iter().filter_map(Json::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        // Callers such as programmatic `data.filterBy` pass `values` without `blanks`;
        // since whitespace-only text belongs to the dropdown's `(Blanks)` group, include blanks
        // automatically unless the caller explicitly passed `blanks`.
        let blanks = bool_param(p, "blanks").unwrap_or_else(|| values.iter().any(|v| v.trim().is_empty()));
        values.retain(|v| !v.trim().is_empty());
        Some(FilterCriterion::Values { values, blanks, identities })
    } else if let Some(c) = p.get("custom") {
        let a =
            (c.get("op").and_then(Json::as_str).unwrap_or("=").to_string(), c.get("value").map(crate::cmd::edit::json_to_input).unwrap_or_default());
        let b =
            c.get("op2").and_then(Json::as_str).map(|o| (o.to_string(), c.get("value2").map(crate::cmd::edit::json_to_input).unwrap_or_default()));
        Some(FilterCriterion::Custom { a, b, and: c.get("and").and_then(Json::as_bool).unwrap_or(true) })
    } else if let Some(t) = p.get("top") {
        Some(FilterCriterion::Top10 {
            bottom: t.get("bottom").and_then(Json::as_bool).unwrap_or(false),
            percent: t.get("percent").and_then(Json::as_bool).unwrap_or(false),
            count: t.get("count").and_then(Json::as_u64).unwrap_or(10) as u32,
        })
    } else {
        bool_param(p, "aboveAverage").map(FilterCriterion::AboveAverage)
    };
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        let native =
            table.or_else(|| if worksheet_only { None } else { sh.tables.iter().position(|t| !t.filter.is_empty() && t.matches_autofilter(range)) });
        let criteria = if let Some(i) = native {
            sh.adopt_table_autofilter(i);
            &mut sh.tables.get_mut(i).ok_or_else(|| EngineError::Other("no table".into()))?.filter
        } else {
            &mut sh.autofilter.as_mut().ok_or_else(|| EngineError::Other("no filter".into()))?.criteria
        };
        criteria.retain(|(o, _)| *o != off);
        if let Some(c) = crit {
            criteria.push((off, c));
        }
        apply_filters(&mut cx.wb, sheet, native, native.is_none());
        cx.structural = true;
        Ok(Json::Null)
    })?;
    let hidden = s.doc()?.wb.sheet(sheet).map(|sh| sh.rows.values().filter(|r| r.hidden).count()).unwrap_or(0);
    Ok(json!({"hiddenRows": hidden}))
}

/// Character-wise Unicode lowercase key matching `gridcraft_core::compare_text`'s final tie-breaker
/// (avoiding `str::to_lowercase`'s context-sensitive Greek final sigma).
fn filter_case_key(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// Does a value pass a custom comparison (`>`, `=*abc*`, `<>x`…)?
fn custom_ok(v: &Value, text: &str, op: &str, crit: &str) -> bool {
    let num = gridcraft_core::parse::parse_number_text(crit);
    let cmp = match (v.as_f64(), num) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        // A numeric ordering comparison only matches numbers; blanks and text never do.
        (None, Some(_)) if matches!(op, "<" | "<=" | ">" | ">=") => None,
        _ => {
            let (lhs, rhs) = if matches!(op, "=" | "<>") { (text.trim(), crit.trim()) } else { (text, crit) };
            Some(gridcraft_core::compare_text(lhs, rhs))
        }
    };
    let wild = || crate::cmd::edit::wildcard(&text.trim().to_lowercase(), &crit.trim().to_lowercase());
    match op {
        "=" => {
            if crit.contains(['*', '?']) {
                wild()
            } else {
                cmp == Some(Ordering::Equal)
            }
        }
        "<>" => {
            if crit.contains(['*', '?']) {
                !wild()
            } else {
                cmp != Some(Ordering::Equal)
            }
        }
        ">" => cmp == Some(Ordering::Greater),
        "<" => cmp == Some(Ordering::Less),
        ">=" => matches!(cmp, Some(Ordering::Greater | Ordering::Equal)),
        "<=" => matches!(cmp, Some(Ordering::Less | Ordering::Equal)),
        "beginsWith" => text.to_lowercase().starts_with(&crit.to_lowercase()),
        "endsWith" => text.to_lowercase().ends_with(&crit.to_lowercase()),
        "contains" => text.to_lowercase().contains(&crit.to_lowercase()),
        "notContains" => !text.to_lowercase().contains(&crit.to_lowercase()),
        _ => true,
    }
}

/// Whether a `Values` criterion includes blank and whitespace-only cells, including legacy saved criteria.
fn values_include_blanks(values: &[String], blanks: bool) -> bool {
    blanks || values.iter().any(|x| x.trim().is_empty())
}

/// Percent-encodes arbitrary text into ASCII `[A-Za-z0-9_.-%]` so composite checklist identity
/// tokens never collide on `:` delimiters and serialize cleanly inside XML attributes.
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("%{b:02X}"));
        }
    }
    out
}

/// Decodes `pct_encode` output; `None` when it is not valid UTF-8.
fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Splits a stored identity remainder `<kind>:<val>:<eff>[:<tail>]` into its base key and tail, re-folding the
/// value parts with the Unicode case key. Identities saved with ASCII-only folding (#2912) then compare equal to
/// the current base of every row the dropdown groups under that entry; already-folded identities are unchanged.
fn normalized_identity_base(rest: &str) -> Option<(String, Option<&str>)> {
    let fold = |enc: &str| pct_decode(enc).map_or_else(|| enc.to_string(), |t| pct_encode(&filter_case_key(&t)));
    let mut parts = rest.splitn(4, ':');
    let (kind, val, eff) = (parts.next()?, parts.next()?, parts.next()?);
    Some((format!("{kind}:{}:{}", fold(val), fold(eff)), parts.next()))
}

/// Format-independent, mode-independent `<kind>:<encoded_value>` key of a non-blank cell.
fn typed_value_token(v: &Value) -> String {
    let fold = filter_case_key;
    let (kind, norm) = match v {
        Value::Number(n) => {
            let s = if *n == 0.0 { "0".to_string() } else { fold(v.display().trim()) };
            ("n", s)
        }
        Value::Text(t) => ("t", fold(t.trim())),
        Value::Bool(b) => ("b", if *b { "true".to_string() } else { "false".to_string() }),
        _ => ("e", fold(v.display().trim())),
    };
    format!("{kind}:{}", pct_encode(&norm))
}

/// Non-hidden formula text of `c` (independent of whether `sh.show_formulas` is currently enabled).
/// Canonical text without `=`, as upstream GridCraft spells it, so saved identities stay interchangeable.
fn visible_formula_text<'a>(wb: &Workbook, sh: &'a Sheet, c: CellRef) -> Option<Cow<'a, str>> {
    let f = sh.cell(c).and_then(|x| x.formula.as_ref())?;
    (!crate::display::formula_hidden(wb, sh, c)).then(|| f.text())
}

/// Mode-independent `<kind>:<val>:<eff_disp>` base key of a non-blank cell.
///
/// Cells with distinct non-empty formatted displays (`42` vs `42.00`) stay distinct, whereas a cell
/// whose custom format displays only whitespace falls back to its underlying value (`42`), keeping
/// General `42` stable if later formatted as spaces.
fn cell_base_token(v: &Value, shown: &str) -> String {
    let typed = typed_value_token(v);
    let eff = if shown.trim().is_empty() { filter_case_key(v.display().trim()) } else { filter_case_key(shown.trim()) };
    format!("{typed}:{}", pct_encode(&eff))
}

fn slicer_tile_text_from_shown(v: &Value, shown: &str) -> String {
    if shown.trim().is_empty() { v.display().trim().to_string() } else { shown.trim().to_string() }
}

/// The formatted result a checklist or slicer identity names: the effective (conditional) number
/// format in the default region, so identities saved by one display region (X79) select the same
/// rows in another. Independent of Show Formulas.
fn identity_text(wb: &Workbook, sheet: usize, sh: &Sheet, c: CellRef, v: &Value, cf: &mut crate::cf::CfCache) -> String {
    let code = cf.effective_num_fmt_in(wb, sheet, sh, c, gridcraft_core::region::default_region());
    crate::display::value_text_as(wb, v, &code)
}

/// A table slicer tile for `c` as `(key, label)`: the key is the region-independent formatted
/// result its `s:` identity names, the label that result in the workbook's display region. A
/// nonblank value whose number format shows nothing gets a tile for its underlying value.
pub(crate) fn slicer_tile_text(wb: &Workbook, sheet: usize, sh: &Sheet, c: CellRef, cf: &mut crate::cf::CfCache) -> Option<(String, String)> {
    let v = sh.value_ref(c)?;
    if filter_dropdown_blank(v) {
        return None;
    }
    let shown = identity_text(wb, sheet, sh, c, v, cf);
    let key = slicer_tile_text_from_shown(v, &shown);
    if key.is_empty() {
        return None;
    }
    let label = if wb.region == gridcraft_core::region::default_region() {
        key.clone()
    } else {
        let shown = crate::display::value_text_as(wb, v, &cf.effective_num_fmt(wb, sheet, sh, c));
        slicer_tile_text_from_shown(v, &shown)
    };
    Some((key, label))
}

/// Encodes a tile key with the same spelling as the upstream XLSX checklist extension.
pub(crate) fn slicer_identity_token(tile: &str) -> String {
    format!("s:{}", pct_encode(&tile.trim().to_lowercase()))
}

/// Canonical checklist identity for `c`: `"d:<base>"` when formulas and constants share a value
/// group, `"f:<base>:<formula>"` / `"c:<base>"` when formulas are distinguished, or `"w:<base>:<ws>"`
/// when disambiguating whitespace-formatted cells.
fn cell_identity_token(base: &str, shown: &str, formula: Option<&str>, split_formulas: bool, split_fmtws: bool) -> String {
    if split_fmtws && shown.trim().is_empty() {
        return format!("w:{base}:{}", pct_encode(&shown.to_ascii_lowercase()));
    }
    if !split_formulas {
        return format!("d:{base}");
    }
    match formula {
        Some(ft) => format!("f:{base}:{}", pct_encode(&ft.trim().to_ascii_lowercase())),
        None => format!("c:{base}"),
    }
}

/// Whether stored checklist identity `id` distinguishes formula vs constant rows for `base`.
fn id_splits_base(id: &str, base: &str) -> bool {
    let stored = |rest| normalized_identity_base(rest).filter(|(b, _)| b == base);
    id.strip_prefix("c:").and_then(stored).is_some_and(|(_, tail)| tail.is_none())
        || id.strip_prefix("f:").and_then(stored).is_some_and(|(_, tail)| tail.is_some())
}

/// Checks whether a non-blank cell matches any primary checklist identity.
fn row_matches_primary_identities(wb: &Workbook, sh: &Sheet, c: CellRef, v: &Value, shown: &str, identities: &[String]) -> bool {
    let base = cell_base_token(v, shown);
    // Stored bases are re-folded, so identities saved with ASCII-only folding match every row of their merged entry.
    let stored = |rest| normalized_identity_base(rest).filter(|(b, _)| *b == base).map(|(_, tail)| tail);
    let mut formula_enc: Option<Option<String>> = None;
    let mut slicer_enc: Option<String> = None;
    identities.iter().any(|id| {
        if let Some(rest) = id.strip_prefix("d:") {
            stored(rest) == Some(None)
        } else if let Some(rest) = id.strip_prefix("c:") {
            if stored(rest) != Some(None) {
                return false;
            }
            formula_enc.get_or_insert_with(|| visible_formula_text(wb, sh, c).map(|ft| pct_encode(&ft.trim().to_ascii_lowercase()))).is_none()
        } else if let Some(rest) = id.strip_prefix("f:") {
            let Some(Some(tail)) = stored(rest) else {
                return false;
            };
            formula_enc.get_or_insert_with(|| visible_formula_text(wb, sh, c).map(|ft| pct_encode(&ft.trim().to_ascii_lowercase()))).as_deref()
                == Some(tail)
        } else if let Some(rest) = id.strip_prefix("w:") {
            let Some(Some(tail)) = stored(rest) else {
                return false;
            };
            shown.trim().is_empty() && pct_encode(&shown.to_ascii_lowercase()) == tail
        } else if let Some(rest) = id.strip_prefix("s:") {
            slicer_enc.get_or_insert_with(|| pct_encode(&slicer_tile_text_from_shown(v, shown).to_lowercase())).as_str() == rest
        } else {
            false
        }
    })
}

/// The filter's "(Blanks)" group: truly empty cells and zero-length text such as a `=""` result.
fn filter_blank(v: &Value) -> bool {
    v.is_empty() || matches!(v, Value::Text(t) if t.is_empty())
}

/// Excel AutoFilter's (Blanks) selection also matches whitespace-only text.
/// Do not use this for detecting genuinely empty cells elsewhere.
pub(crate) fn filter_dropdown_blank(v: &Value) -> bool {
    filter_blank(v) || matches!(v, Value::Text(t) if t.trim().is_empty())
}

/// Excel grows an AutoFilter range when a value is entered in the row right below it, in one of its columns (#2342).
/// A table's own filter is left to the table, and a row typed after a blank row does not count.
/// A formula counts before it is calculated: this runs inside the edit, ahead of the recalc.
pub(crate) fn grow_autofilter(sh: &mut Sheet, at: CellRef) {
    // The AutoFilter checks come first: they are cheap, and most sheets have none.
    let Some(af) = sh.autofilter.as_ref() else { return };
    let r = af.range;
    if r.end.row.checked_add(1) != Some(at.row) || at.col < r.start.col || at.col > r.end.col || sh.tables.iter().any(|t| t.matches_autofilter(r)) {
        return;
    }
    if !sh.cells.get(at).is_some_and(|c| !filter_blank(&c.value) || c.formula.is_some()) {
        return;
    }
    let grown = RangeRef::new(r.start, CellRef::new(at.row, r.end.col));
    if let Some(af) = sh.autofilter.as_mut() {
        af.range = grown;
    }
}

/// Whether the worksheet AutoFilter `range` stands for table `t`'s filter: an older GridCraft
/// proxy over the whole table, or a filter installed from the table's header row (a worksheet
/// filter can't otherwise overlap a table).
fn hosts_table_filter(t: &gridcraft_model::Table, range: RangeRef) -> bool {
    t.matches_autofilter(range) || (t.header_row && range.start.row == t.range.start.row && range.intersects(&t.range))
}

/// Clear a table's criteria and any worksheet filter standing for it, returning whether visibility must be recalculated.
pub(crate) fn clear_table_filter(sh: &mut Sheet, table: usize) -> bool {
    let t = &mut sh.tables[table];
    let was_active = !t.filter.is_empty();
    t.filter.clear();
    let proxy = sh.autofilter.take_if(|af| hosts_table_filter(t, af.range));
    was_active || proxy.is_some_and(|af| !af.criteria.is_empty())
}

/// The scopes of the sheet's filters: the worksheet AutoFilter's (when `with_sheet`, or when it has
/// criteria) and each table's (when it is `with_table`, or has criteria).
fn sheet_scopes(sh: &Sheet, with_table: Option<usize>, with_sheet: bool) -> Vec<FilterScope<'_>> {
    let mut scopes = Vec::new();
    if let Some(af) = &sh.autofilter
        && (with_sheet || !af.criteria.is_empty())
    {
        scopes.push(FilterScope::worksheet(sh, af, Cow::Borrowed(&af.criteria)));
    }
    for (i, t) in sh.tables.iter().enumerate() {
        if (with_table == Some(i) || !t.filter.is_empty())
            && let Some(data) = t.data_range()
        {
            scopes.push(FilterScope::new(data.start.col, data.start.row, data.end.row, Cow::Borrowed(&t.filter)));
        }
    }
    scopes
}

/// Apply worksheet and table criteria. Where two ranges cover the same row, either can hide it.
/// Re-evaluate a changed scope even when its last criterion was removed.
pub(crate) fn apply_filters(wb: &mut Workbook, sheet: usize, changed_table: Option<usize>, changed_sheet: bool) {
    let Some(sh) = wb.sheet(sheet) else { return };
    let mut rows = Vec::new();
    let cf = std::cell::RefCell::new(crate::cf::CfCache::new());
    for scope in sheet_scopes(sh, changed_table, changed_sheet) {
        let matcher = FilterMatcher::new(wb, sheet, sh, scope, &cf);
        rows.extend(matcher.scope.rows().map(|row| (row, !matcher.row_shown(row))));
    }
    if rows.is_empty() {
        return;
    }
    let Some(sh) = wb.sheet_mut(sheet) else { return };
    // Apply reveals first and hides second, so intersecting filters combine without depending on order.
    for &(row, hidden) in &rows {
        if !hidden && let Some(info) = sh.rows.get_mut(&row) {
            info.hidden = false;
        }
    }
    for (row, hidden) in rows {
        if hidden {
            sh.rows.entry(row).or_default().hidden = true;
        }
    }
}

/// Migrates legacy saved value criteria that listed whitespace-only strings into `blanks: true`
/// on load, revealing only rows that were excluded by the legacy blank rule and are not excluded
/// by any other filter on the sheet (preserving manually hidden rows).
pub(crate) fn migrate_loaded_autofilters(wb: &mut Workbook) {
    let migrate_list = |criteria: &mut [(u32, FilterCriterion)]| -> bool {
        let mut changed = false;
        for (_, crit) in criteria {
            if let FilterCriterion::Values { values, blanks, identities } = crit
                && values.iter().any(|v| v.trim().is_empty())
            {
                for v in values.iter().filter(|v| v.trim().is_empty()) {
                    let tok = format!("fmtws:{}", pct_encode(&v.to_ascii_lowercase()));
                    if !identities.contains(&tok) {
                        identities.push(tok);
                    }
                }
                *blanks = true;
                values.retain(|v| !v.trim().is_empty());
                changed = true;
            }
        }
        changed
    };
    for si in 0..wb.sheets.len() {
        let Some(before) = wb.sheet(si).map(|sh| sheet_scopes(sh, None, false).into_iter().map(FilterScope::into_owned).collect::<Vec<_>>()) else {
            continue;
        };
        let mut any_changed = false;
        if let Some(sh) = wb.sheet_mut(si) {
            if let Some(af) = sh.autofilter.as_mut() {
                any_changed |= migrate_list(&mut af.criteria);
            }
            for t in &mut sh.tables {
                any_changed |= migrate_list(&mut t.filter);
            }
        }
        if !any_changed {
            continue;
        }
        let unhide: Vec<u32> = match wb.sheet(si) {
            Some(sh) => {
                let cf = std::cell::RefCell::new(crate::cf::CfCache::new());
                let old: Vec<_> = before.into_iter().map(|scope| FilterMatcher::new(wb, si, sh, scope, &cf).pre_migration()).collect();
                let new: Vec<_> = sheet_scopes(sh, None, false).into_iter().map(|scope| FilterMatcher::new(wb, si, sh, scope, &cf)).collect();
                let passes = |m: &FilterMatcher<'_>, row: u32| !m.scope.rows().contains(&row) || m.row_shown(row);
                sh.rows
                    .iter()
                    .filter(|(_, info)| info.hidden)
                    .map(|(&row, _)| row)
                    .filter(|&row| !old.iter().all(|m| passes(m, row)) && new.iter().all(|m| passes(m, row)))
                    .collect()
            }
            None => Vec::new(),
        };
        if !unhide.is_empty()
            && let Some(shm) = wb.sheet_mut(si)
        {
            for row in unhide {
                if let Some(info) = shm.rows.get_mut(&row) {
                    info.hidden = false;
                }
            }
        }
    }
}

/// One filter's criteria over its data rows, with column offsets counted from `col`.
struct FilterScope<'a> {
    col: u32,
    first: u32,
    /// The last data row, within the grid: an imported range can name rows past it, and none of
    /// those exist to hide, count or list.
    last: u32,
    criteria: Cow<'a, [(u32, FilterCriterion)]>,
}

impl<'a> FilterScope<'a> {
    fn new(col: u32, first: u32, last: u32, criteria: Cow<'a, [(u32, FilterCriterion)]>) -> Self {
        Self { col, first, last: last.min(gridcraft_core::MAX_ROWS - 1), criteria }
    }

    /// The data rows below a worksheet AutoFilter's header, bounded like a table's when it proxies one.
    fn worksheet(sh: &Sheet, af: &AutoFilter, criteria: Cow<'a, [(u32, FilterCriterion)]>) -> Self {
        let r = sh.effective_autofilter_range(af.range);
        Self::new(r.start.col, r.start.row.saturating_add(1), r.end.row, criteria)
    }

    /// The same scope holding its own copy of the criteria, to outlive changes to them.
    fn into_owned(self) -> FilterScope<'static> {
        FilterScope { col: self.col, first: self.first, last: self.last, criteria: Cow::Owned(self.criteria.into_owned()) }
    }

    fn rows(&self) -> std::ops::RangeInclusive<u32> {
        self.first..=self.last
    }
}

/// Statistics use the filter's whole data range within the grid, regardless of the other active criteria.
fn filter_stats(sh: &Sheet, scope: &FilterScope<'_>) -> HashMap<usize, (Option<f64>, f64)> {
    // Precompute per-criterion top10 threshold and average once, not per row.
    let mut col_stats = HashMap::new();
    for (i, (off, c)) in scope.criteria.iter().enumerate() {
        if matches!(c, FilterCriterion::Top10 { .. } | FilterCriterion::AboveAverage(_)) {
            let Some(col) = scope.col.checked_add(*off) else { continue };
            let mut nums: Vec<f64> = scope.rows().filter_map(|row| sh.value(CellRef::new(row, col)).as_f64()).collect();
            let avg = if nums.is_empty() { 0.0 } else { nums.iter().sum::<f64>() / nums.len() as f64 };
            let thr = match c {
                FilterCriterion::Top10 { bottom, percent, count } => {
                    nums.sort_by(|a, b| if *bottom { a.partial_cmp(b) } else { b.partial_cmp(a) }.unwrap_or(Ordering::Equal));
                    let k = if *percent { ((nums.len() as f64) * (*count as f64) / 100.0).ceil() as usize } else { *count as usize };
                    let k = k.clamp(1, nums.len().max(1));
                    nums.get(k - 1).copied()
                }
                _ => None,
            };
            col_stats.insert(i, (thr, avg));
        }
    }
    col_stats
}

/// Shared row and checkbox matching, with thresholds and Values lookups prepared once per query.
struct FilterMatcher<'a> {
    wb: &'a Workbook,
    sheet: usize,
    sh: &'a Sheet,
    scope: FilterScope<'a>,
    stats: HashMap<usize, (Option<f64>, f64)>,
    /// Per `Values` criterion: its case-folded values, and whether it takes the (Blanks) group.
    values: HashMap<usize, (HashSet<String>, bool)>,
    /// Plain values with no regional or raw match anywhere in their criterion's range.
    default_values: HashMap<usize, HashSet<String>>,
    /// Evaluate `Values` criteria by the rule files saved before whitespace-only text joined the
    /// (Blanks) group, to find the rows that rule hid ([`migrate_loaded_autofilters`]).
    pre_migration: bool,
    cf: &'a std::cell::RefCell<crate::cf::CfCache>,
}

impl<'a> FilterMatcher<'a> {
    fn new(wb: &'a Workbook, sheet: usize, sh: &'a Sheet, scope: FilterScope<'a>, cf: &'a std::cell::RefCell<crate::cf::CfCache>) -> Self {
        let values = scope
            .criteria
            .iter()
            .enumerate()
            .filter_map(|(i, (_, crit))| match crit {
                FilterCriterion::Values { values, blanks, .. } => {
                    Some((i, (values.iter().map(|v| filter_case_key(v.trim())).collect(), values_include_blanks(values, *blanks))))
                }
                _ => None,
            })
            .collect();
        let stats = filter_stats(sh, &scope);
        let mut matcher = Self { wb, sheet, sh, scope, stats, values, default_values: HashMap::new(), pre_migration: false, cf };
        if wb.region != gridcraft_core::region::default_region() {
            matcher.prepare_default_values();
        }
        matcher
    }

    fn prepare_default_values(&mut self) {
        for (i, (off, crit)) in self.scope.criteria.iter().enumerate() {
            let FilterCriterion::Values { identities, .. } = crit else { continue };
            if identities.iter().any(|id| !id.starts_with("fmtws:")) {
                continue;
            }
            let Some(col) = self.scope.col.checked_add(*off) else { continue };
            let mut missing = self.values[&i].0.clone();
            missing.remove("");
            for row in self.scope.rows() {
                if missing.is_empty() {
                    break;
                }
                let c = CellRef::new(row, col);
                if let Some(v) = self.sh.value_ref(c).filter(|v| !filter_dropdown_blank(v)) {
                    missing.remove(&filter_case_key(self.cell_text(c).trim()));
                    missing.remove(&filter_case_key(v.display().trim()));
                }
            }
            if !missing.is_empty() {
                self.default_values.insert(i, missing);
            }
        }
    }

    fn pre_migration(self) -> Self {
        Self { pre_migration: true, ..self }
    }

    fn cell_text(&self, c: CellRef) -> String {
        crate::display::cell_text_with_cf(self.wb, self.sheet, self.sh, c, &mut self.cf.borrow_mut())
    }

    fn identity_text(&self, c: CellRef, v: &Value) -> String {
        identity_text(self.wb, self.sheet, self.sh, c, v, &mut self.cf.borrow_mut())
    }

    fn row_matches(&self, row: u32, excluded_offset: Option<u32>) -> bool {
        self.scope.criteria.iter().enumerate().all(|(i, (off, crit))| Some(*off) == excluded_offset || self.criterion_matches(row, i, *off, crit))
    }

    /// Whether applying the filter shows `row`. Reapplying a retained icon filter preserves
    /// visibility until icons can be evaluated.
    fn row_shown(&self, row: u32) -> bool {
        let has_icon = self.scope.criteria.iter().any(|(_, c)| matches!(c, FilterCriterion::Icon { .. }));
        self.row_matches(row, None) && !(has_icon && self.sh.is_row_hidden(row))
    }

    /// Whether non-blank `v` in cell `c` is among criterion `i`'s values or identities.
    fn value_listed(&self, i: usize, c: CellRef, v: &Value, identities: &[String]) -> bool {
        if !identities.is_empty() {
            // Conditional number formats count, and Show Formulas doesn't, for saved identities.
            let shown = self.identity_text(c, v);
            if shown.trim().is_empty()
                && identities.iter().filter_map(|id| id.strip_prefix("fmtws:")).any(|enc| pct_encode(&shown.to_ascii_lowercase()) == enc)
            {
                return true;
            }
            if identities.iter().any(|id| !id.starts_with("fmtws:")) {
                return row_matches_primary_identities(self.wb, self.sh, c, v, &shown, identities);
            }
        }
        self.values
            .get(&i)
            .is_some_and(|(set, _)| set.contains(&filter_case_key(v.display().trim())) || set.contains(&filter_case_key(self.cell_text(c).trim())))
            || (!self.pre_migration && self.default_values.get(&i).is_some_and(|set| set.contains(&filter_case_key(self.identity_text(c, v).trim()))))
    }

    fn criterion_matches(&self, row: u32, i: usize, off: u32, crit: &FilterCriterion) -> bool {
        let Some(col) = self.scope.col.checked_add(off) else { return true };
        let c = CellRef::new(row, col);
        let v = self.sh.value_ref(c).unwrap_or(&Value::Empty);
        match crit {
            FilterCriterion::Values { values, blanks, identities } => {
                if self.pre_migration {
                    if filter_blank(v) {
                        *blanks
                    } else if filter_dropdown_blank(v) {
                        *blanks || {
                            let text = self.cell_text(c);
                            values.iter().any(|x| x.eq_ignore_ascii_case(&text))
                        }
                    } else {
                        self.value_listed(i, c, v, identities)
                    }
                } else if filter_dropdown_blank(v) {
                    self.values.get(&i).is_some_and(|(_, blanks)| *blanks)
                } else {
                    self.value_listed(i, c, v, identities)
                }
            }
            FilterCriterion::Custom { a, b, and } => {
                let text = self.cell_text(c);
                let x = custom_ok(v, &text, &a.0, &a.1);
                match b {
                    Some(b) => {
                        let y = custom_ok(v, &text, &b.0, &b.1);
                        if *and { x && y } else { x || y }
                    }
                    None => x,
                }
            }
            FilterCriterion::Top10 { bottom, .. } => match (v.as_f64(), self.stats.get(&i)) {
                (Some(n), Some((thr, _))) => {
                    let thr = thr.unwrap_or(n);
                    if *bottom { n <= thr } else { n >= thr }
                }
                _ => false,
            },
            FilterCriterion::AboveAverage(above) => match (v.as_f64(), self.stats.get(&i)) {
                (Some(n), Some((_, avg))) => {
                    if *above {
                        n > *avg
                    } else {
                        n < *avg
                    }
                }
                _ => false,
            },
            FilterCriterion::FillColor(col) => self.wb.styles.get(self.sh.style_id(c)).fill.fg == *col,
            FilterCriterion::FontColor(col) => self.wb.styles.get(self.sh.style_id(c)).font.color == *col,
            FilterCriterion::AutomaticFontColor => self.wb.styles.get(self.sh.style_id(c)).font.color == gridcraft_model::Color::Auto,
            // Icon criteria are retained from files but cannot be evaluated yet.
            FilterCriterion::Icon { .. } => true,
        }
    }
}

/// Clears all active AutoFilter criteria on the active worksheet.
pub(super) fn clear_filter(s: &mut Session, _: &Json) -> Result<Json> {
    let sheet = s.doc()?.wb.active_sheet();
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        let spans = sh.filter_row_spans();
        if let Some(a) = sh.autofilter.as_mut() {
            a.criteria.clear();
        }
        for t in &mut sh.tables {
            t.filter.clear();
        }
        for (first, last) in spans {
            if first <= last {
                for (_, row) in sh.rows.range_mut(first..=last) {
                    row.hidden = false;
                }
            }
        }
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// Re-evaluates existing AutoFilter criteria against current cell values.
pub(super) fn reapply(s: &mut Session, _: &Json) -> Result<Json> {
    let sheet = s.doc()?.wb.active_sheet();
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    edit(s, |cx| {
        apply_filters(&mut cx.wb, sheet, None, false);
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// One entry in a column's AutoFilter value checklist: its distinct display `label`, the raw
/// criterion `value` (`None` for the `(Blanks)` toggle), its canonical checklist `identity`, and
/// whether it is `checked`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterChoice {
    pub label: String,
    pub value: Option<String>,
    pub identity: Option<String>,
    pub checked: bool,
}

/// Builds the `data.filterBy` parameters from the AutoFilter dropdown's `(choice, checked)` state.
pub fn filter_choices_params(col: &str, active_checks: &[(&FilterChoice, bool)]) -> Json {
    if active_checks.iter().all(|(_, on)| *on) {
        return json!({"column": col, "clear": true});
    }
    let blanks = active_checks.iter().any(|(c, on)| *on && c.value.is_none());
    let vals: Vec<String> = active_checks.iter().filter(|(_, on)| *on).filter_map(|(c, _)| c.value.clone()).collect();
    let ids: Vec<String> = active_checks.iter().filter(|(_, on)| *on).filter_map(|(c, _)| c.identity.clone()).collect();
    json!({"column": col, "values": vals, "identities": ids, "blanks": blanks})
}

/// Builds the `data.filterBy` parameters for filtering `col` by the selected cell `c` ("Filter by Selected Cell's Value").
pub fn filter_by_cell_params(wb: &Workbook, sh: &Sheet, c: CellRef, col: &str) -> Json {
    let v = sh.value_ref(c).unwrap_or(&Value::Empty);
    if filter_dropdown_blank(v) {
        return json!({"column": col, "values": [], "blanks": true});
    }
    let sheet = wb.sheets.iter().position(|s| std::ptr::eq(s.as_ref(), sh));
    let mut cf = crate::cf::CfCache::new();
    let key = match sheet {
        Some(si) => identity_text(wb, si, sh, c, v, &mut cf),
        None => crate::display::value_text_as(wb, v, wb.styles.get(sh.style_id(c)).num_fmt.as_str()),
    };
    let formula = if sh.show_formulas { visible_formula_text(wb, sh, c) } else { None };
    let localized;
    let shown = if wb.region == gridcraft_core::region::default_region() || formula.is_some() {
        key.as_str()
    } else {
        localized = match sheet {
            Some(si) => crate::display::value_text_as(wb, v, &cf.effective_num_fmt(wb, si, sh, c)),
            None => crate::display::shown_value_text(wb, sh, c, v),
        };
        localized.as_str()
    };
    let fallback;
    let raw = if formula.is_some() || shown.trim().is_empty() {
        fallback = v.display();
        fallback.as_str()
    } else {
        shown
    };
    let id = cell_identity_token(&cell_base_token(v, &key), &key, formula.as_deref(), sh.show_formulas, false);
    json!({"column": col, "values": [raw.trim()], "identities": [id], "blanks": false})
}

/// Escapes literal text whose trimmed form is `(Blanks)` or `'...(Blanks)...'` by wrapping one
/// outer pair of single quotes, keeping `(Blanks)`, `'(Blanks)'`, and `''(Blanks)''` distinct.
fn escape_reserved_blanks_label(trimmed: &str) -> String {
    let mut inner = trimmed;
    while inner.len() >= 2 && inner.starts_with('\'') && inner.ends_with('\'') {
        inner = &inner[1..inner.len() - 1];
    }
    if inner.eq_ignore_ascii_case("(Blanks)") { format!("'{trimmed}'") } else { trimmed.to_string() }
}

/// The filter a dropdown query reads, chosen as `data.filterBy`'s `table` parameter chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOwner<'a> {
    /// `table` omitted: the worksheet AutoFilter, falling back to the criteria of the table an
    /// older GridCraft file's worksheet proxy stands for.
    Legacy,
    /// `table` null or empty: the worksheet AutoFilter alone, without a separate table filter's criteria.
    Worksheet,
    /// The named table's own filter, including criteria a legacy worksheet proxy still holds for it.
    Table(&'a str),
}

/// Checklist entries of a worksheet AutoFilter column ([`FilterOwner::Legacy`]); see [`filter_choices_for`].
pub fn filter_choices(wb: &Workbook, sheet: usize, col: u32) -> Vec<FilterChoice> {
    filter_choices_for(wb, sheet, FilterOwner::Legacy, col)
}

/// The whole-column checklist state of a worksheet AutoFilter column ([`FilterOwner::Legacy`]); see [`filter_choices_selection_for`].
pub fn filter_choices_selection(wb: &Workbook, sheet: usize, col: u32, choices: &[FilterChoice]) -> Vec<FilterChoice> {
    filter_choices_selection_for(wb, sheet, FilterOwner::Legacy, col, choices)
}

/// Distinct display values of a worksheet AutoFilter column ([`FilterOwner::Legacy`]); see [`filter_values_for`].
pub fn filter_values(wb: &Workbook, sheet: usize, col: u32) -> Vec<(String, bool)> {
    filter_values_for(wb, sheet, FilterOwner::Legacy, col)
}

/// The whole-column checkbox state of a worksheet AutoFilter column ([`FilterOwner::Legacy`]); see [`filter_selection_for`].
pub fn filter_selection(wb: &Workbook, sheet: usize, col: u32, choices: &[(String, bool)]) -> Vec<(String, bool)> {
    filter_selection_for(wb, sheet, FilterOwner::Legacy, col, choices)
}

/// Distinct checklist entries of `owner`'s column, from rows matching its other columns' criteria
/// (for the dropdown list). The current criterion only determines checkboxes, so its unchecked
/// alternatives stay available. Other filters on the sheet don't restrict the choices.
pub fn filter_choices_for(wb: &Workbook, sheet: usize, owner: FilterOwner<'_>, col: u32) -> Vec<FilterChoice> {
    column_filter_choices(wb, sheet, owner, col, true)
}

/// Applies edited eligible checklist choices to the whole column's checkbox state, retaining choices hidden by other criteria.
pub fn filter_choices_selection_for(wb: &Workbook, sheet: usize, owner: FilterOwner<'_>, col: u32, choices: &[FilterChoice]) -> Vec<FilterChoice> {
    let mut edited: std::collections::BTreeMap<Option<String>, bool> = std::collections::BTreeMap::new();
    for c in choices {
        *edited.entry(c.identity.clone()).or_insert(false) |= c.checked;
    }
    let mut selection = column_filter_choices(wb, sheet, owner, col, false);
    for c in &mut selection {
        if let Some(&checked) = edited.get(&c.identity) {
            c.checked = checked;
        }
    }
    selection
}

/// Distinct display values of `owner`'s column (for the dropdown list); see [`filter_choices_for`].
pub fn filter_values_for(wb: &Workbook, sheet: usize, owner: FilterOwner<'_>, col: u32) -> Vec<(String, bool)> {
    filter_choices_for(wb, sheet, owner, col).into_iter().map(|c| (c.label, c.checked)).collect()
}

/// Applies edited eligible label choices to the whole column's checkbox state, retaining choices hidden by other criteria.
pub fn filter_selection_for(wb: &Workbook, sheet: usize, owner: FilterOwner<'_>, col: u32, choices: &[(String, bool)]) -> Vec<(String, bool)> {
    let mut edited = std::collections::BTreeMap::new();
    for (value, on) in choices {
        *edited.entry(filter_case_key(value)).or_insert(false) |= *on;
    }
    let mut selection: Vec<(String, bool)> = column_filter_choices(wb, sheet, owner, col, false).into_iter().map(|c| (c.label, c.checked)).collect();
    for (value, on) in &mut selection {
        if let Some(checked) = edited.get(&filter_case_key(value)) {
            *on = *checked;
        }
    }
    selection
}

/// Criteria from `primary`, then those of `fallback` on columns `primary` leaves unset.
fn merged_criteria<'a>(primary: &'a [(u32, FilterCriterion)], fallback: &[(u32, FilterCriterion)]) -> Cow<'a, [(u32, FilterCriterion)]> {
    let extra: Vec<_> = fallback.iter().filter(|(o, _)| !primary.iter().any(|(p, _)| p == o)).cloned().collect();
    if extra.is_empty() { Cow::Borrowed(primary) } else { Cow::Owned(primary.iter().cloned().chain(extra).collect()) }
}

/// The scope a dropdown of `owner` lists, with its header range (whose columns bound the query).
fn owner_scope<'a>(sh: &'a Sheet, owner: FilterOwner<'_>) -> Option<(RangeRef, FilterScope<'a>)> {
    match owner {
        FilterOwner::Table(name) => {
            let t = sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name))?;
            let range = t.autofilter_range()?;
            // A worksheet filter standing for the table still holds criteria the table adopts on its next change.
            let proxy = sh.autofilter.as_ref().filter(|af| t.matches_autofilter(af.range)).map_or(&[][..], |af| &af.criteria);
            let criteria = merged_criteria(&t.filter, proxy);
            Some((range, FilterScope::new(range.start.col, range.start.row.saturating_add(1), range.end.row, criteria)))
        }
        FilterOwner::Legacy | FilterOwner::Worksheet => {
            let af = sh.autofilter.as_ref()?;
            let table = sh.tables.iter().find(|t| t.matches_autofilter(af.range)).filter(|_| owner == FilterOwner::Legacy);
            let criteria = merged_criteria(&af.criteria, table.map_or(&[][..], |t| &t.filter));
            Some((sh.effective_autofilter_range(af.range), FilterScope::worksheet(sh, af, criteria)))
        }
    }
}

fn column_filter_choices(wb: &Workbook, sheet: usize, owner: FilterOwner<'_>, col: u32, eligible_only: bool) -> Vec<FilterChoice> {
    let Some(sh) = wb.sheet(sheet) else { return vec![] };
    let Some((range, scope)) = owner_scope(sh, owner) else { return vec![] };
    let Some(off) = col.checked_sub(range.start.col).filter(|_| col <= range.end.col) else { return vec![] };
    // At most a million rows are listed; an imported end row can't add choices beyond the grid either.
    let rows = scope.first..=scope.last.min(scope.first.saturating_add(999_999));
    let cf = std::cell::RefCell::new(crate::cf::CfCache::new());
    let matcher = FilterMatcher::new(wb, sheet, sh, scope, &cf);
    let selected = matcher.scope.criteria.iter().enumerate().find(|(_, (o, _))| *o == off);
    let selected_identities = match selected {
        Some((_, (_, FilterCriterion::Values { identities, .. }))) if !identities.is_empty() => Some(identities.as_slice()),
        _ => None,
    };
    type ChoiceBucket = ((u8, i64, String), FilterChoice, (String, &'static str));
    let mut seen: std::collections::BTreeMap<Option<String>, ChoiceBucket> = std::collections::BTreeMap::new();
    for row in rows {
        if eligible_only && !matcher.row_matches(row, Some(off)) {
            continue;
        }
        let c = CellRef::new(row, col);
        let v = sh.value_ref(c).unwrap_or(&Value::Empty);
        // One choice can represent rows with different colors; keep any matching row checked.
        let on = selected.is_none_or(|(i, (crit_off, crit))| matcher.criterion_matches(row, i, *crit_off, crit));
        if filter_dropdown_blank(v) {
            seen.entry(None).and_modify(|(_, entry, _)| entry.checked |= on).or_insert((
                sort_key(&Value::Empty),
                FilterChoice { label: "(Blanks)".to_string(), value: None, identity: None, checked: on },
                (String::new(), ""),
            ));
            continue;
        }
        let shown = matcher.identity_text(c, v);
        let base = cell_base_token(v, &shown);
        let split_formulas = sh.show_formulas || selected_identities.is_some_and(|ids| ids.iter().any(|id| id_splits_base(id, &base)));
        let formula_src = if split_formulas { visible_formula_text(wb, sh, c) } else { None };
        let has_visible_formula = sh.show_formulas && formula_src.is_some();
        let id = cell_identity_token(&base, &shown, formula_src.as_deref(), split_formulas, true);
        let val_trimmed = v.display().trim().to_string();
        let t = if has_visible_formula || wb.region != gridcraft_core::region::default_region() { matcher.cell_text(c) } else { shown };
        let trimmed = t.trim();
        let disp_empty = trimmed.is_empty();
        let base_label = if disp_empty { escape_reserved_blanks_label(&val_trimmed) } else { escape_reserved_blanks_label(trimmed) };
        let raw_value = Some(if has_visible_formula || disp_empty { val_trimmed.clone() } else { trimmed.to_string() });
        let sort = if matches!(v, Value::Text(_)) { (1, 0, base_label.to_ascii_lowercase()) } else { sort_key(v) };
        let kind_label = match v {
            Value::Number(_) => "number",
            Value::Text(_) => "text",
            Value::Bool(_) => "boolean",
            _ => "error",
        };
        let qualifier = if has_visible_formula {
            format!("result: {val_trimmed}")
        } else if split_formulas && let Some(ft) = formula_src {
            format!("formula: ={ft}")
        } else if disp_empty {
            "formatted blank".to_string()
        } else if !val_trimmed.eq_ignore_ascii_case(base_label.trim()) {
            format!("value: {val_trimmed}")
        } else {
            kind_label.to_string()
        };
        seen.entry(Some(id.clone())).and_modify(|(_, entry, _)| entry.checked |= on).or_insert((
            sort,
            FilterChoice { label: base_label, value: raw_value, identity: Some(id), checked: on },
            (qualifier, kind_label),
        ));
    }
    let mut values: Vec<_> = seen.into_iter().collect();
    values.sort_by(|(id_a, (sort_a, choice_a, _)), (id_b, (sort_b, choice_b, _))| {
        sort_a
            .0
            .cmp(&sort_b.0)
            .then(sort_a.1.cmp(&sort_b.1))
            .then_with(|| gridcraft_core::compare_text(&sort_a.2, &sort_b.2))
            .then_with(|| gridcraft_core::compare_text(&choice_a.label, &choice_b.label))
            .then_with(|| id_a.cmp(id_b))
    });
    let mut label_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (_, (_, choice, _)) in &values {
        *label_counts.entry(choice.label.clone()).or_insert(0) += 1;
    }
    let mut qualified: Vec<(FilterChoice, &'static str)> = values
        .into_iter()
        .map(|(_, (_, mut choice, (qualifier, kind_label)))| {
            if label_counts.get(&choice.label).copied().unwrap_or(0) > 1 && !qualifier.is_empty() {
                choice.label = format!("{} ({qualifier})", choice.label);
            }
            (choice, kind_label)
        })
        .collect();
    let mut qualified_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (choice, _) in &qualified {
        *qualified_counts.entry(choice.label.clone()).or_insert(0) += 1;
    }
    for (choice, kind_label) in &mut qualified {
        if qualified_counts.get(&choice.label).copied().unwrap_or(0) > 1 && !kind_label.is_empty() {
            if let Some(stem) = choice.label.strip_suffix(')') {
                choice.label = format!("{stem}, {kind_label})");
            } else {
                choice.label = format!("{} ({kind_label})", choice.label);
            }
        }
    }
    qualified.into_iter().map(|(choice, _)| choice).collect()
}

#[cfg(test)]
mod unicode_filter_tests {
    use super::*;

    fn is_hidden(s: &Session, row: u32) -> bool {
        s.doc().unwrap().wb.active().unwrap().rows.get(&row).is_some_and(|info| info.hidden)
    }

    /// Unicode-equivalent labels stay visible and checked in value-list filters.
    #[test]
    fn unicode_value_filter_keeps_rows_and_dropdown_in_sync() {
        let mut s = Session::new();
        s.new_workbook();

        s.execute(
            "range.setValues",
            json!({
                "range": "A1",
                "values": [
                    ["Name"],
                    ["ÁRBOL"],
                    ["árbol"],
                    ["ÉCOLE"],
                    ["école"],
                    ["Pino"]
                ]
            }),
        )
        .unwrap();

        s.execute("data.filter", json!({"range": "A1:A6"})).unwrap();

        s.execute("data.filterBy", json!({"column": "A", "values": ["árbol"]})).unwrap();

        // Both uppercase and lowercase forms must match.
        for row in [1, 2] {
            assert!(!is_hidden(&s, row), "row {row} must remain visible");
        }
        for row in [3, 4, 5] {
            assert!(is_hidden(&s, row), "row {row} must be hidden");
        }

        // Case variants share one dropdown entry (as in Excel), and it shows as selected.
        let options = filter_values(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(options.len(), 3, "{options:?}");
        for (label, expected) in [("ÁRBOL", true), ("ÉCOLE", false), ("Pino", false)] {
            let selected = options.iter().find(|(text, _)| text == label).map(|(_, on)| *on);

            assert_eq!(selected, Some(expected), "{label}: {options:?}");
        }

        // Another accented word uses the same comparison.
        s.execute("data.filterBy", json!({"column": "A", "values": ["école"]})).unwrap();

        for row in [1, 2, 5] {
            assert!(is_hidden(&s, row), "row {row} must be hidden");
        }
        for row in [3, 4] {
            assert!(!is_hidden(&s, row), "row {row} must remain visible");
        }

        // Custom filters and value-list filters must agree.
        s.execute(
            "data.filterBy",
            json!({
                "column": "A",
                "custom": {"op": "=", "value": "árbol"}
            }),
        )
        .unwrap();

        for row in [1, 2] {
            assert!(!is_hidden(&s, row));
        }
        for row in [3, 4, 5] {
            assert!(is_hidden(&s, row));
        }
    }

    /// Numeric values and the special Blanks group keep their existing behavior.
    #[test]
    fn unicode_value_filter_preserves_numbers_and_blanks() {
        let mut s = Session::new();
        s.new_workbook();

        s.execute(
            "range.setValues",
            json!({
                "range": "A1",
                "values": [
                    ["Value"],
                    [42],
                    [""],
                    ["Other"]
                ]
            }),
        )
        .unwrap();

        s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();

        s.execute(
            "data.filterBy",
            json!({
                "column": "A",
                "values": ["42"],
                "blanks": true
            }),
        )
        .unwrap();

        assert!(!is_hidden(&s, 1), "numeric value must match");
        assert!(!is_hidden(&s, 2), "blank must remain visible");
        assert!(is_hidden(&s, 3), "unselected text must be hidden");

        let options = filter_values(&s.doc().unwrap().wb, 0, 0);

        for (label, expected) in [("42", true), ("(Blanks)", true), ("Other", false)] {
            let selected = options.iter().find(|(text, _)| text == label).map(|(_, on)| *on);

            assert_eq!(selected, Some(expected), "{label}");
        }
    }

    /// Value keys use character-wise lowercase just like `compare_text`: `"ΟΣ"` matches `"οσ"`
    /// while remaining distinct from final-sigma `"ος"`.
    #[test]
    fn unicode_value_filter_matches_greek_sigma_consistently_with_compare_text() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["ΟΣ"], ["οσ"], ["ος"]]})).unwrap();
        s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();

        s.execute("data.filterBy", json!({"column": "A", "values": ["ΟΣ"]})).unwrap();
        assert!(!is_hidden(&s, 1), "ΟΣ must remain visible");
        assert!(!is_hidden(&s, 2), "οσ must match ΟΣ under compare_text");
        assert!(is_hidden(&s, 3), "final-sigma ος is distinct under compare_text");

        // `ΟΣ`/`οσ` share one entry; final-sigma `ος` stays separate.
        let options = filter_values(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(options.len(), 2, "{options:?}");
        for (label, expected) in [("ΟΣ", true), ("ος", false)] {
            let selected = options.iter().find(|(text, _)| text == label).map(|(_, on)| *on);
            assert_eq!(selected, Some(expected), "{label}: {options:?}");
        }
    }

    /// `filter_selection` keeps comparator-distinct labels (`"ΟΣ"` vs `"ος"`) separate when
    /// round-tripping an unchanged selection.
    #[test]
    fn filter_selection_keeps_greek_final_sigma_distinct() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["ΟΣ"], ["ος"]]})).unwrap();
        s.execute("data.filter", json!({"range": "A1:A3"})).unwrap();
        s.execute("data.filterBy", json!({"column": "A", "values": ["ΟΣ"]})).unwrap();

        let choices = filter_values(&s.doc().unwrap().wb, 0, 0);
        let merged = filter_selection(&s.doc().unwrap().wb, 0, 0, &choices);
        assert_eq!(merged.iter().find(|(t, _)| t == "ΟΣ").map(|(_, on)| *on), Some(true), "{merged:?}");
        assert_eq!(merged.iter().find(|(t, _)| t == "ος").map(|(_, on)| *on), Some(false), "{merged:?}");

        let values: Vec<String> = merged.into_iter().filter_map(|(v, on)| on.then_some(v)).collect();
        s.execute("data.filterBy", json!({"column": "A", "values": values})).unwrap();
        assert!(!is_hidden(&s, 1), "ΟΣ stays visible after unchanged apply");
        assert!(is_hidden(&s, 2), "ος stays excluded after unchanged apply");
    }

    /// A checklist identity saved with ASCII-only folding (`Ä` as `d:t:%C3%84:%C3%84`) still matches its row,
    /// and the dropdown still shows that entry as checked.
    #[test]
    fn legacy_ascii_folded_identity_keeps_matching_its_row() {
        use gridcraft_core::{CellRef, RangeRef};
        use gridcraft_model::AutoFilter;
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["Ä"], ["Other"]]})).unwrap();
        let sh = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
        sh.autofilter = Some(AutoFilter {
            range: RangeRef::new(CellRef::new(0, 0), CellRef::new(2, 0)),
            criteria: vec![(0, FilterCriterion::Values { values: vec!["Ä".into()], blanks: false, identities: vec!["d:t:%C3%84:%C3%84".into()] })],
        });
        s.execute("data.reapply", json!({})).unwrap();
        assert!(!is_hidden(&s, 1), "legacy identity must keep its row visible");
        assert!(is_hidden(&s, 2));
        let options = filter_values(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(options.iter().find(|(t, _)| t == "Ä").map(|(_, on)| *on), Some(true), "{options:?}");
        assert_eq!(options.iter().find(|(t, _)| t == "Other").map(|(_, on)| *on), Some(false), "{options:?}");
    }

    /// A legacy identity for one case variant selects every row of the merged entry, as reapplying the unchanged checklist does.
    #[test]
    fn legacy_ascii_folded_identity_matches_all_case_variants_of_its_entry() {
        use gridcraft_core::{CellRef, RangeRef};
        use gridcraft_model::AutoFilter;
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["Ä"], ["ä"], ["Other"]]})).unwrap();
        let sh = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
        sh.autofilter = Some(AutoFilter {
            range: RangeRef::new(CellRef::new(0, 0), CellRef::new(3, 0)),
            criteria: vec![(0, FilterCriterion::Values { values: vec!["Ä".into()], blanks: false, identities: vec!["d:t:%C3%84:%C3%84".into()] })],
        });
        s.execute("data.reapply", json!({})).unwrap();
        assert!(!is_hidden(&s, 1) && !is_hidden(&s, 2), "both case variants share the checked entry");
        assert!(is_hidden(&s, 3));
        let choices = filter_choices(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(choices.len(), 2, "{choices:?}");
        let again: Vec<String> = choices.iter().filter(|c| c.checked).filter_map(|c| c.identity.clone()).collect();
        let sh = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
        sh.autofilter.as_mut().unwrap().criteria = vec![(0, FilterCriterion::Values { values: vec!["Ä".into()], blanks: false, identities: again })];
        s.execute("data.reapply", json!({})).unwrap();
        assert!(!is_hidden(&s, 1) && !is_hidden(&s, 2) && is_hidden(&s, 3), "reapplying the unchanged checklist keeps the same rows");
    }
}

#[cfg(test)]
mod cf_numfmt_filter_tests {
    use super::*;
    use gridcraft_core::{CellRef, RangeRef};
    use gridcraft_model::{CfOperator, CfRule, CondFormat, NumFmt, Style};

    fn is_hidden(s: &Session, row: u32) -> bool {
        s.doc().unwrap().wb.active().unwrap().is_row_hidden(row)
    }

    /// When two cells share the same underlying value and cell format (`0.25` as `0.00%`) and a CF
    /// `<dxf><numFmt>` (`0.0`) covers only the first cell (so A2 displays `"0.3"` and A3 displays
    /// `"25.00%"`), deselecting `"0.3"` in AutoFilter or a slicer must cleanly hide A2 while keeping
    /// A3 visible and `"0.3"` deselected.
    #[test]
    fn mixed_cf_numfmt_deselect_hides_cf_row_in_autofilter_and_slicer() {
        // (a) AutoFilter: A2 and A3 are both 0.25 formatted `0.00%`, CF `0.0` covers only A2.
        let mut s = Session::new();
        s.new_workbook();
        {
            let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
            let pct = wb.styles.intern(Style { num_fmt: NumFmt::new("0.00%"), ..Style::default() });
            let sh = wb.sheet_mut(0).unwrap();
            sh.set_value(CellRef::new(0, 0), Value::Text("Rate".into()));
            sh.set_value(CellRef::new(1, 0), Value::Number(0.25));
            sh.set_style(CellRef::new(1, 0), pct);
            sh.set_value(CellRef::new(2, 0), Value::Number(0.25));
            sh.set_style(CellRef::new(2, 0), pct);
            sh.cond_formats.push(CondFormat {
                ranges: vec![RangeRef::new(CellRef::new(1, 0), CellRef::new(1, 0))],
                priority: 1,
                stop_if_true: false,
                rule: CfRule::CellIs {
                    op: CfOperator::Less,
                    a: "0.3".into(),
                    b: None,
                    style: Box::new(Style { num_fmt: NumFmt::new("0.0"), ..Style::default() }),
                },
            });
        }
        s.execute("data.filter", json!({"range": "A1:A3"})).unwrap();

        let choices = filter_choices(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(choices.len(), 2, "{choices:?}");
        assert!(choices.iter().any(|c| c.label == "0.3" && c.checked), "{choices:?}");
        assert!(choices.iter().any(|c| c.label == "25.00%" && c.checked), "{choices:?}");

        // Uncheck `"0.3"` while keeping `"25.00%"` checked.
        let active: Vec<(&FilterChoice, bool)> = choices.iter().map(|c| (c, c.label != "0.3")).collect();
        let params = filter_choices_params("A", &active);
        s.execute("data.filterBy", params).unwrap();

        assert!(is_hidden(&s, 1), "A2 (CF display \"0.3\") must be hidden after unchecking \"0.3\"");
        assert!(!is_hidden(&s, 2), "A3 (display \"25.00%\") must remain visible");
        let after = filter_choices(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(after.iter().find(|c| c.label == "0.3").map(|c| c.checked), Some(false), "{after:?}");
        assert_eq!(after.iter().find(|c| c.label == "25.00%").map(|c| c.checked), Some(true), "{after:?}");

        // Reapply preserves the exact same hidden/unchecked state.
        s.execute("data.reapply", json!({})).unwrap();
        assert!(is_hidden(&s, 1), "A2 must remain hidden on Reapply");
        assert!(!is_hidden(&s, 2), "A3 must remain visible on Reapply");
        let after_reapply = filter_choices(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(after_reapply.iter().find(|c| c.label == "0.3").map(|c| c.checked), Some(false), "{after_reapply:?}");
        assert_eq!(after_reapply.iter().find(|c| c.label == "25.00%").map(|c| c.checked), Some(true), "{after_reapply:?}");

        // (b) Slicer: multi-clicking `"0.3"` off deselects `"0.3"` and hides A2 while keeping `"25.00%"` / A3 active.
        let mut s_sl = Session::new();
        s_sl.new_workbook();
        s_sl.execute("range.setValues", json!({"range": "A1", "values": [["Rate"], [0.25], [0.25]]})).unwrap();
        s_sl.execute("insert.table", json!({"range": "A1:A3", "name": "Rates"})).unwrap();
        let slicer_id = s_sl.execute("insert.slicer", json!({"table": "Rates", "column": "Rate"})).unwrap()["slicer"].as_u64().unwrap() as u32;
        {
            let wb = std::sync::Arc::make_mut(&mut s_sl.doc_mut().unwrap().wb);
            let pct = wb.styles.intern(Style { num_fmt: NumFmt::new("0.00%"), ..Style::default() });
            let sh = wb.sheet_mut(0).unwrap();
            sh.set_style(CellRef::new(1, 0), pct);
            sh.set_style(CellRef::new(2, 0), pct);
            sh.cond_formats.push(CondFormat {
                ranges: vec![RangeRef::new(CellRef::new(1, 0), CellRef::new(1, 0))],
                priority: 1,
                stop_if_true: false,
                rule: CfRule::CellIs {
                    op: CfOperator::Less,
                    a: "0.3".into(),
                    b: None,
                    style: Box::new(Style { num_fmt: NumFmt::new("0.0"), ..Style::default() }),
                },
            });
        }
        {
            let wb = &s_sl.doc().unwrap().wb;
            let sl = wb.sheet(0).unwrap().slicers.iter().find(|x| x.id == slicer_id).unwrap();
            let tiles: Vec<(String, bool)> = crate::cmd::slicer::slicer_items(wb, 0, sl).into_iter().map(|t| (t.label, t.selected)).collect();
            assert_eq!(tiles, vec![("0.3".into(), true), ("25.00%".into(), true)]);
        }

        s_sl.execute("slicer.toggle", json!({"slicer": slicer_id, "value": "0.3", "multi": true})).unwrap();
        assert!(is_hidden(&s_sl, 1), "A2 (CF display \"0.3\") must be hidden after multi-clicking \"0.3\" off");
        assert!(!is_hidden(&s_sl, 2), "A3 (display \"25.00%\") must remain visible");
        let wb = &s_sl.doc().unwrap().wb;
        let sl = wb.sheet(0).unwrap().slicers.iter().find(|x| x.id == slicer_id).unwrap();
        let selected = match &sl.source {
            gridcraft_model::SlicerSource::Table { selected, .. } => selected.clone(),
            gridcraft_model::SlicerSource::Pivot { .. } => None,
        };
        assert_eq!(selected, Some(vec!["25.00%".into()]));
        let tiles: Vec<(String, bool)> = crate::cmd::slicer::slicer_items(wb, 0, sl).into_iter().map(|t| (t.label, t.selected)).collect();
        assert_eq!(tiles, vec![("0.3".into(), false), ("25.00%".into(), true)]);
    }
}
