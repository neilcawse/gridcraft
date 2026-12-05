use super::filtering::{FilterSnap, SlicerSnap, diff_filters, diff_hidden_lines, diff_slicers, slicer_snaps};
use super::package::validate_package;
use super::rels::{lost_relationships, relationship_tree};
use super::{
    BTreeMap, BTreeSet, Category, Cell, CellError, CellRef, Diffs, HashMap, Options, RoundTrip, Sheet, Value, Workbook, number_text, quote_sheet,
};
use super::{drawing_model::DrawingSnap, drawing_xml};
use gridcraft_engine::model::Formula;
use std::sync::Arc;

// ---------------------------------------------------------------- round trip

/// Writes `wb` as an `.xlsx` with GridCraft's XLSX writer, validates the package against itself and
/// against `source` (the file `wb` was read from), reads it back and compares. [`round_trip_owned`]
/// takes the name to save under.
#[cfg(test)]
pub fn round_trip(wb: &Workbook, source: &[u8], opts: &Options) -> RoundTrip {
    round_trip_owned(wb.clone(), source, "roundtrip.xlsx", opts)
}

/// The name the round trip saves under: the checked file's own extension when it names an XLSX
/// package kind (`.xlsm` stays `.xlsm`, so the VBA project is expected to come back), else `.xlsx`.
pub(super) fn output_name(path: &str) -> &'static str {
    let ext = std::path::Path::new(path).extension().and_then(std::ffi::OsStr::to_str).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "xlsm" => "roundtrip.xlsm",
        "xltx" => "roundtrip.xltx",
        "xltm" => "roundtrip.xltm",
        _ => "roundtrip.xlsx",
    }
}

/// Like [`round_trip`], consuming `wb` into a compact per-sheet snapshot and freeing all cell
/// B-trees, formula ASTs and preserved parts before reading back the written file.
pub(super) fn round_trip_owned(wb: Workbook, source: &[u8], name: &str, opts: &Options) -> RoundTrip {
    let bytes = match gridcraft_engine::io::save_bytes(&wb, name) {
        Ok(b) => b,
        Err(e) => return RoundTrip { error: Some(format!("write failed: {e}")), ..RoundTrip::default() },
    };
    compare_written(wb, source, bytes, name, opts)
}

pub(super) fn compare_written(wb: Workbook, source: &[u8], bytes: Vec<u8>, name: &str, opts: &Options) -> RoundTrip {
    let spreadsheetml = spreadsheetml_package(source);
    let package = validate_round_trip_package(spreadsheetml.then_some(source), &bytes, opts);
    let snap = WorkbookSnap::from_workbook(wb);
    let back = match gridcraft_engine::io::open_bytes(name, &bytes) {
        Ok((mut b, _)) => {
            b.region = opts.region;
            b
        }
        Err(e) => {
            return RoundTrip {
                error: Some(format!("reading the written file failed: {e}")),
                categories: vec![package.done()],
                ..RoundTrip::default()
            };
        }
    };
    let (mut drawing_audit, drawing_xml) = if spreadsheetml {
        match (
            drawing_xml::collect(source, &snap.theme, opts.relationship_limits),
            drawing_xml::collect(&bytes, &back.theme, opts.relationship_limits),
        ) {
            (Ok(a), Ok(b)) => drawing_xml::compare(a, b, opts.max_report),
            (Err(why), _) | (_, Err(why)) => (drawing_xml::Audit { skipped: Some(why), ..Default::default() }, vec![]),
        }
    } else {
        (drawing_xml::Audit::default(), vec![])
    };
    drop(bytes);
    let (mut categories, mut non_gating, model_present) = diff_snap_with_workbook(snap, back, opts);
    drawing_audit.model_present = model_present;
    non_gating.extend(drawing_xml);
    categories.push(package.done());
    RoundTrip { error: None, categories, non_gating, drawing_audit }
}

fn validate_round_trip_package(source: Option<&[u8]>, bytes: &[u8], opts: &Options) -> Diffs {
    let mut package = Diffs::new("package", opts.max_report);
    match validate_package(bytes) {
        Ok(issues) => issues.into_iter().for_each(|i| package.push(|| i)),
        Err(e) => package.push(|| e),
    }
    // Relationships compare only between two SpreadsheetML packages: an XLSB's binary parts and
    // an XLS or ODS file have no counterpart in the XLSX written from them part by part.
    if let Some(source) = source {
        match (relationship_tree(source, opts.relationship_limits), relationship_tree(bytes, opts.relationship_limits)) {
            (Ok(before), Ok(after)) => {
                for lost in lost_relationships(&before, &after) {
                    package.push(|| lost);
                }
            }
            // A check that stopped at a limit listed only the relationships it reached, so it
            // can neither find a loss nor rule one out: that is a difference, not a pass.
            (before, after) => {
                for (whose, tree) in [("the checked file", before), ("the written file", after)] {
                    if let Err(why) = tree {
                        package.push(|| format!("relationships of {whose} not compared: {why}"));
                    }
                }
            }
        }
    }
    package
}

/// Whether `bytes` is a package whose workbook part is SpreadsheetML XML (XLSX and its macro and
/// template kinds), not XLSB's binary `workbook.bin`.
fn spreadsheetml_package(bytes: &[u8]) -> bool {
    let Some(mut zip) = super::package::zip_package(bytes) else { return false };
    let names = super::package::zip_names(&mut zip);
    super::package::workbook_entry(&mut zip, &names).is_some_and(|(_, name)| !name.to_ascii_lowercase().ends_with(".bin"))
}

pub(super) fn value_show(v: &Value) -> String {
    match v {
        Value::Empty => "(blank)".to_string(),
        Value::Text(t) => serde_json::to_string(t.as_ref()).unwrap_or_default(),
        Value::Number(n) => number_text(*n),
        Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        Value::Error(e) => e.as_str().to_string(),
        Value::Array(_) => v.scalar().display(),
    }
}

/// `=body`, or `{=body}` for a legacy array formula.
fn shown_formula(f: &Formula, body: &str) -> String {
    if f.array.is_some() { format!("{{={body}}}") } else { format!("={body}") }
}

fn opt_formula(c: Option<&Cell>) -> String {
    c.and_then(|cell| cell.formula.as_deref()).map_or_else(String::new, |f| shown_formula(f, &f.text()))
}

/// Whether the formula-bar spelling a formula was imported with (`A2 * 2` for the canonical
/// `A2*2`) is lost or changed in `b`, the same canonical formula read back. Only formulas that
/// carry a presentation spelling on either side are compared; for every other formula this is
/// two field reads, with no printing or allocation.
fn spelling_changed(a: &Formula, b: &Formula) -> bool {
    (a.display_text().is_some() || b.display_text().is_some()) && a.bar_body() != b.bar_body()
}

/// Per-sheet comparison of two lists, reporting what one side has and the other lacks.
fn diff_sets(d: &mut Diffs, sheet: &str, a: &BTreeSet<String>, b: &BTreeSet<String>) {
    for x in a.difference(b) {
        d.push(|| format!("{sheet}: lost {x}"));
    }
    for x in b.difference(a) {
        d.push(|| format!("{sheet}: gained {x}"));
    }
}

/// A sheet's conditional-format rules in precedence order, as comparable text. The priority number
/// itself is left out, so renumbering without changing the order isn't a difference.
fn cond_format_list(s: &Sheet) -> Vec<String> {
    let mut cfs: Vec<_> = s.cond_formats.iter().collect();
    cfs.sort_by_key(|c| c.priority);
    cfs.iter().map(|c| format!("{:?} {:?} stopIfTrue={}", c.ranges, c.rule, c.stop_if_true)).collect()
}

/// The sheet's PivotTables: those modelled, and those kept unchanged for saving (their source is
/// in another workbook, a data connection or the Data Model).
fn pivot_count(s: &Sheet) -> usize {
    let kept = s.preserved.as_deref().map_or(0, |p| p.rels.iter().filter(|r| !r.external && r.rel_type.ends_with("/pivotTable")).count());
    s.pivots.len() + kept
}

fn diff_count(d: &mut Diffs, sheet: &str, a: usize, b: usize) {
    if a != b {
        d.push(|| format!("{sheet}: {a} → {b}"));
    }
}

/// The header cells of a sheet's tables with the column name each holds. Excel requires the header
/// cell of a table column to hold that column's name as text, so a column whose header cell is
/// blank in the file comes back with its name in the cell. The writer makes that repair on
/// purpose; it isn't a difference (see [`is_header_repair`]).
fn table_headers(sheet: &Sheet) -> BTreeMap<CellRef, &str> {
    let mut out = BTreeMap::new();
    for t in sheet.tables.iter().filter(|t| t.header_row) {
        for (i, col) in t.columns.iter().enumerate() {
            if let Some(c) = u32::try_from(i).ok().and_then(|i| t.range.start.col.checked_add(i)) {
                out.insert(CellRef::new(t.range.start.row, c), col.name.as_str());
            }
        }
    }
    out
}

/// Whether the cell at `c`, blank before (`before`) and holding `after` now, is a table header the
/// writer filled with its column name.
fn is_header_repair(headers: &BTreeMap<CellRef, &str>, c: CellRef, before: &Value, after: &Value) -> bool {
    matches!((before, after), (Value::Empty, Value::Text(t)) if headers.get(&c).is_some_and(|name| *name == t.as_ref()))
}

/// Which sheet of the written workbook each sheet of the source came back as: the one with the
/// same name (sheet names compare without regard to case, as in Excel), then, among the sheets
/// left on both sides, the next in order, so that a renamed sheet still meets itself. A sheet that
/// is gone has no partner and doesn't shift the partners of the sheets after it.
fn pair_sheets(a: &[&str], b: &[&str]) -> Vec<Option<usize>> {
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for (j, name) in b.iter().enumerate() {
        by_name.entry(name.to_lowercase()).or_insert(j);
    }
    let mut pairs: Vec<Option<usize>> = a.iter().map(|name| by_name.remove(&name.to_lowercase())).collect();
    let paired: BTreeSet<usize> = pairs.iter().flatten().copied().collect();
    let mut left = (0..b.len()).filter(|j| !paired.contains(j));
    for slot in pairs.iter_mut().filter(|p| p.is_none()) {
        *slot = left.next();
    }
    pairs
}

/// A value as the file format can hold it: `#SPILL!`/`#CALC!` are cached as `#VALUE!` and an
/// unresolved circular reference as 0 (what Excel writes), so those aren't round-trip losses.
fn as_cached(v: Value) -> Value {
    match v {
        Value::Error(CellError::Spill | CellError::Calc) => Value::Error(CellError::Value),
        Value::Error(CellError::Circ) => Value::Number(0.0),
        v => v,
    }
}

/// Feature-by-feature comparison of a workbook (`a`) with what reading it back gave (`b`). Sheets
/// are paired by position. The categories that don't gate follow the ones that do.
#[cfg(test)]
pub fn diff_workbooks(a: &Workbook, b: &Workbook, opts: &Options) -> Vec<Category> {
    let (mut categories, non_gating, _) = diff_snap_with_workbook(WorkbookSnap::from_workbook(a.clone()), b.clone(), opts);
    categories.extend(non_gating);
    categories
}

struct SheetSnap {
    raw_name: String,
    cells: Vec<(CellRef, Value, gridcraft_engine::model::StyleId, Option<std::sync::Arc<gridcraft_engine::model::Formula>>)>,
    // Retain only the line metadata, not the original grid, for B-only records and `hiddenLines`.
    inherited: Sheet,
    merges: BTreeSet<String>,
    tables: BTreeSet<String>,
    cond_formats: Vec<String>,
    validations: usize,
    charts: Vec<String>,
    comments: usize,
    hyperlinks: usize,
    pivots: usize,
    filters: FilterSnap,
    slicers: Vec<SlicerSnap>,
    drawings: DrawingSnap,
}

struct WorkbookSnap {
    styles: gridcraft_engine::model::StyleTable,
    names: BTreeSet<String>,
    sheets: Vec<SheetSnap>,
    theme: gridcraft_engine::model::Theme,
}

fn workbook_name_set(wb: &Workbook, project_to_xlsx: bool) -> BTreeSet<String> {
    wb.names
        .iter()
        .map(|n| {
            let scope = n.scope.map(|i| format!("{}!", quote_sheet(wb.sheet(i).map(|s| s.name.as_str()).unwrap_or("?")))).unwrap_or_default();
            // An `.xls` name on the legacy grid is saved with its residues as XLSX offsets (X60):
            // that saved form is what the round trip must read back.
            let saved =
                (project_to_xlsx && n.legacy_grid).then(|| gridcraft_engine::formula::adjust::legacy_name_text_for_xlsx(&n.formula)).flatten();
            // ECMA-376 Part 1 §18.17.2.5: names are not case-sensitive. Keep the formula in
            // the key so conflicting definitions of the same name still show as a loss.
            format!("{scope}{}={}", n.name.to_ascii_lowercase(), saved.as_deref().unwrap_or(&n.formula))
        })
        .collect()
}

fn sheet_merge_set(s: &Sheet) -> BTreeSet<String> {
    s.merges.iter().map(|r| r.a1()).collect()
}

fn sheet_table_set(s: &Sheet) -> BTreeSet<String> {
    s.tables
        .iter()
        .map(|t| format!("{} {} [{}]", t.name, t.range.a1(), t.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")))
        .collect()
}

fn sheet_chart_list(s: &Sheet) -> Vec<String> {
    s.charts.iter().map(|c| format!("{:?} ({} series)", c.kind, c.series.len())).collect()
}

impl WorkbookSnap {
    fn from_workbook(mut wb: Workbook) -> Self {
        let names = workbook_name_set(&wb, true);
        let mut slicers = slicer_snaps(&wb).into_iter();
        let styles = std::mem::take(&mut wb.styles);
        let theme = std::mem::take(&mut wb.theme);
        let raw_sheets = std::mem::take(&mut wb.sheets);
        drop(wb);
        let mut sheets = Vec::with_capacity(raw_sheets.len());
        for sh_arc in raw_sheets {
            let mut sh = std::sync::Arc::unwrap_or_clone(sh_arc);
            let merges = sheet_merge_set(&sh);
            let tables = sheet_table_set(&sh);
            let cond_formats = cond_format_list(&sh);
            let validations = sh.validations.len();
            let charts = sheet_chart_list(&sh);
            let comments = sh.comments.len();
            let hyperlinks = sh.hyperlinks.len();
            let pivots = pivot_count(&sh);
            let raw_name = sh.name.clone();
            let filters = FilterSnap::take(&mut sh);
            let drawings = DrawingSnap::take(&mut sh);
            let mut cells = Vec::with_capacity(sh.cells.len());
            for (c, cell) in sh.cells.iter() {
                cells.push((c, as_cached(cell.value.scalar()), cell.style, cell.formula.clone()));
            }
            let mut inherited = Sheet::new("");
            inherited.rows = sh.rows;
            inherited.cols = sh.cols;
            sheets.push(SheetSnap {
                raw_name,
                cells,
                inherited,
                merges,
                tables,
                cond_formats,
                validations,
                charts,
                comments,
                hyperlinks,
                pivots,
                filters,
                slicers: slicers.next().unwrap_or_default(),
                drawings,
            });
        }
        Self { styles, names, sheets, theme }
    }
}

fn format_description(fmt: Option<&gridcraft_engine::model::NumFmt>) -> std::borrow::Cow<'_, str> {
    match fmt {
        Some(f) => match f.builtin_id() {
            Some(id) => format!("built-in {id} ({})", f.as_str()).into(),
            None => f.as_str().into(),
        },
        None => "inherited".into(),
    }
}

/// Formats inherited by an unformatted row are uniform only if all columns agree, including
/// implicit Normal columns. A mixed fallback cannot equal any single explicit row format.
fn uniform_column_format<'a>(sheet: &Sheet, styles: &'a gridcraft_engine::model::StyleTable) -> Option<&'a gridcraft_engine::model::NumFmt> {
    let normal = &styles.get(Default::default()).num_fmt;
    let mut formats = sheet.cols.values().map(|info| &styles.get(info.style.unwrap_or_default()).num_fmt);
    let first = if sheet.cols.len() == gridcraft_engine::core::MAX_COLS as usize { formats.next().unwrap_or(normal) } else { normal };
    formats.all(|fmt| fmt == first).then_some(first)
}

/// Compare recorded lines without expanding the grid. Rows without a format on either side
/// need no separate report: they inherit any differences already reported for columns.
fn diff_line_number_formats(
    diffs: &mut Diffs,
    name: &str,
    (sa, styles_a): (&Sheet, &gridcraft_engine::model::StyleTable),
    (sb, styles_b): (&Sheet, &gridcraft_engine::model::StyleTable),
) {
    let inherited_a = std::cell::OnceCell::new();
    let inherited_b = std::cell::OnceCell::new();
    for (la, lb, rows) in [(&sa.rows, &sb.rows, true), (&sa.cols, &sb.cols, false)] {
        let style = |m: &BTreeMap<u32, gridcraft_engine::model::LineInfo>, i: u32| m.get(&i).and_then(|x| x.style);
        for &i in la.keys().chain(lb.keys().filter(|i| !la.contains_key(i))) {
            let (a, b) = (style(la, i), style(lb, i));
            if a.is_none() && b.is_none() {
                continue;
            }
            let na = if rows && a.is_none() {
                *inherited_a.get_or_init(|| uniform_column_format(sa, styles_a))
            } else {
                Some(&styles_a.get(a.unwrap_or_default()).num_fmt)
            };
            let nb = if rows && b.is_none() {
                *inherited_b.get_or_init(|| uniform_column_format(sb, styles_b))
            } else {
                Some(&styles_b.get(b.unwrap_or_default()).num_fmt)
            };
            if na != nb {
                diffs.push(|| {
                    let line = if rows { gridcraft_engine::core::RangeRef::rows(i, i) } else { gridcraft_engine::core::RangeRef::cols(i, i) };
                    format!("{name}!{}: {} → {}", line.a1(), format_description(na), format_description(nb))
                });
            }
        }
    }
}

/// The gating categories, then the non-gating ones (`formulaSpelling`, `filters`, `slicers`,
/// `hiddenLines`).
fn diff_snap_with_workbook(a: WorkbookSnap, mut b: Workbook, opts: &Options) -> (Vec<Category>, Vec<Category>, bool) {
    let m = opts.max_report;
    let mut sheets = Diffs::new("sheets", m);
    let (an, bn): (Vec<&str>, Vec<&str>) =
        (a.sheets.iter().map(|s| s.raw_name.as_str()).collect(), b.sheets.iter().map(|s| s.name.as_str()).collect());
    if an != bn {
        sheets.push(|| format!("{an:?} → {bn:?}"));
    }
    let pairs = pair_sheets(&an, &bn);
    let mut names = Diffs::new("names", m);
    diff_sets(&mut names, "workbook", &a.names, &workbook_name_set(&b, false));
    b.preserved = None;
    b.vba_project = None;
    let styles_a = a.styles;
    let slicers_b = slicer_snaps(&b);
    let styles_b = std::mem::take(&mut b.styles);
    let mut sheets_b: Vec<Option<std::sync::Arc<Sheet>>> = std::mem::take(&mut b.sheets).into_iter().map(Some).collect();
    drop(b);
    let mut values = Diffs::new("values", m);
    let mut formulas = Diffs::new("formulas", m);
    let mut num_fmts = Diffs::new("numFmts", m);
    let mut merges = Diffs::new("merges", m);
    let mut tables = Diffs::new("tables", m);
    let mut cond_formats = Diffs::new("condFormats", m);
    let mut validations = Diffs::new("validations", m);
    let mut charts = Diffs::new("charts", m);
    let mut comments = Diffs::new("comments", m);
    let mut hyperlinks = Diffs::new("hyperlinks", m);
    let mut pivots = Diffs::new("pivots", m);
    // Not gating: the formula is the same, only its imported formula-bar spelling is not.
    let mut spelling = Diffs::new("formulaSpelling", m);
    // Not gating (yet): what decides which rows show.
    let mut filters = Diffs::new("filters", m);
    let mut slicers = Diffs::new("slicers", m);
    let mut hidden_lines = Diffs::new("hiddenLines", m);
    let mut drawings = Diffs::new("drawings", m);
    let mut drawing_present = false;

    for (sa, partner) in a.sheets.into_iter().zip(pairs) {
        let Some(j) = partner else {
            drawing_present |= sa.drawings.present();
            sa.drawings.diff(&DrawingSnap::default(), &quote_sheet(&sa.raw_name), &mut drawings);
            continue;
        };
        let Some(sb_arc) = sheets_b.get_mut(j).and_then(Option::take) else { continue };
        let mut pair_cache = HashMap::new();
        let mut sb = std::sync::Arc::unwrap_or_clone(sb_arc);
        let headers = table_headers(&sb);
        let name = quote_sheet(&sa.raw_name);
        for &(c, ref va, style_a, ref fa) in &sa.cells {
            let cb = sb.cell(c);
            let vb = as_cached(cb.map(|x| x.value.scalar()).unwrap_or_default());
            if *va != vb && !is_header_repair(&headers, c, va, &vb) {
                values.push(|| format!("{name}!{}: {} → {}", c.a1(), value_show(va), value_show(&vb)));
            }
            let fb = cb.and_then(|x| x.formula.as_ref());
            if fa.is_some() || fb.is_some() {
                let same = match (fa, fb) {
                    (Some(a_f), Some(b_f)) if a_f.array == b_f.array => {
                        // An out-of-grid shift may change the printed expression. Only
                        // identical templates with identical shifts can skip formatting.
                        let same_template = if a_f.is_shared()
                            && b_f.is_shared()
                            && let (Some((ba, dra, dca)), Some((bb, drb, dcb))) = (a_f.expr_shifted(), b_f.expr_shifted())
                        {
                            (dra, dca) == (drb, dcb) && *pair_cache.entry((Arc::as_ptr(ba), Arc::as_ptr(bb))).or_insert_with(|| ba == bb)
                        } else {
                            false
                        };
                        same_template || a_f.text() == b_f.text()
                    }
                    _ => false,
                };
                let same = same || {
                    let fa_str = fa.as_ref().map(|f| shown_formula(f, &f.text())).unwrap_or_default();
                    let fb_str = opt_formula(cb);
                    if fa_str != fb_str {
                        formulas.push(|| format!("{name}!{}: {fa_str} → {fb_str}", c.a1()));
                    }
                    fa_str == fb_str
                };
                // A canonical difference is the formulas category's; only the same formula is
                // compared for its spelling.
                if same
                    && let (Some(a_f), Some(b_f)) = (fa, fb)
                    && spelling_changed(a_f, b_f)
                {
                    spelling.push(|| format!("{name}!{}: {} → {}", c.a1(), shown_formula(a_f, &a_f.bar_body()), shown_formula(b_f, &b_f.bar_body())));
                }
            }
            let na = &styles_a.get(style_a).num_fmt;
            let style_b = cb.map_or_else(|| sb.inherited_style_id(c), |x| x.style);
            let nb = &styles_b.get(style_b).num_fmt;
            if na != nb {
                num_fmts.push(|| format!("{name}!{}: {} → {}", c.a1(), format_description(Some(na)), format_description(Some(nb))));
            }
        }
        for (c, cb) in sb.cells.iter() {
            if sa.cells.binary_search_by_key(&c, |(pos, _, _, _)| *pos).is_err() {
                let va = Value::Empty;
                let vb = as_cached(cb.value.scalar());
                if va != vb && !is_header_repair(&headers, c, &va, &vb) {
                    values.push(|| format!("{name}!{}: {} → {}", c.a1(), value_show(&va), value_show(&vb)));
                }
                if cb.formula.is_some() {
                    let fb = opt_formula(Some(cb));
                    if !fb.is_empty() {
                        formulas.push(|| format!("{name}!{}:  → {fb}", c.a1()));
                    }
                }
                let na = &styles_a.get(sa.inherited.inherited_style_id(c)).num_fmt;
                let nb = &styles_b.get(cb.style).num_fmt;
                if na != nb {
                    num_fmts.push(|| format!("{name}!{}: {} → {}", c.a1(), format_description(Some(na)), format_description(Some(nb))));
                }
            }
        }
        diff_line_number_formats(&mut num_fmts, &name, (&sa.inherited, &styles_a), (&sb, &styles_b));
        diff_sets(&mut merges, &name, &sa.merges, &sheet_merge_set(&sb));
        diff_sets(&mut tables, &name, &sa.tables, &sheet_table_set(&sb));
        let cfb = cond_format_list(&sb);
        if sa.cond_formats.len() != cfb.len() {
            cond_formats.push(|| format!("{name}: {} → {}", sa.cond_formats.len(), cfb.len()));
        } else if let Some((x, y)) = sa.cond_formats.iter().zip(&cfb).find(|(x, y)| x != y) {
            cond_formats.push(|| format!("{name}: {x} → {y}"));
        }
        diff_count(&mut validations, &name, sa.validations, sb.validations.len());
        let cb_charts = sheet_chart_list(&sb);
        if sa.charts != cb_charts {
            charts.push(|| format!("{name}: {:?} → {:?}", sa.charts, cb_charts));
        }
        diff_count(&mut comments, &name, sa.comments, sb.comments.len());
        diff_count(&mut hyperlinks, &name, sa.hyperlinks, sb.hyperlinks.len());
        diff_count(&mut pivots, &name, sa.pivots, pivot_count(&sb));
        diff_filters(&mut filters, &name, &sa.filters, &sb);
        diff_slicers(&mut slicers, &name, &sa.slicers, slicers_b.get(j).map_or(&[], Vec::as_slice));
        diff_hidden_lines(&mut hidden_lines, &name, &sa.inherited, &sb);
        let drawings_b = DrawingSnap::take(&mut sb);
        drawing_present |= sa.drawings.present() || drawings_b.present();
        sa.drawings.diff(&drawings_b, &name, &mut drawings);
    }
    for sheet in sheets_b.into_iter().flatten() {
        let mut sheet = std::sync::Arc::unwrap_or_clone(sheet);
        let added = DrawingSnap::take(&mut sheet);
        drawing_present |= added.present();
        DrawingSnap::default().diff(&added, &quote_sheet(&sheet.name), &mut drawings);
    }
    let gating = vec![
        sheets.done(),
        values.done(),
        formulas.done(),
        num_fmts.done(),
        merges.done(),
        names.done(),
        tables.done(),
        cond_formats.done(),
        validations.done(),
        charts.done(),
        comments.done(),
        hyperlinks.done(),
        pivots.done(),
    ];
    let mut non_gating = vec![spelling.done(), filters.done(), slicers.done(), hidden_lines.done()];
    if drawing_present {
        non_gating.push(drawings.done());
    }
    (gating, non_gating, drawing_present)
}
