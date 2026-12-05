//! How cells look as text: number formats applied, for the grid, clipboard, CSV and agents.

use std::collections::HashMap;
use std::sync::Mutex;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{Sheet, Workbook};
use gridcraft_numfmt::{Formatted, NumberFormat, format_value, format_value_full};

/// Process-wide cache of parsed number formats, keyed by format code.
static PARSED_CACHE: std::sync::LazyLock<Mutex<HashMap<String, NumberFormat>>> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// Parsed number formats are cached by code.
pub(crate) fn parsed(code: &str) -> NumberFormat {
    parsed_in(&PARSED_CACHE, code)
}

fn parsed_in(cache: &Mutex<HashMap<String, NumberFormat>>, code: &str) -> NumberFormat {
    // A code of more bytes than 4 × the character limit can't be within it: it shows as General
    // without being hashed or scanned again for every cell that shares it.
    if code.len() > 4 * gridcraft_numfmt::MAX_FORMAT_CODE_CHARS {
        return NumberFormat::parse("General");
    }
    let lock = || cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(f) = lock().get(code) {
        return f.clone();
    }
    // Parse outside the lock, so a slow code never blocks the other threads' lookups.
    let f = NumberFormat::parse(code);
    let mut m = lock();
    if m.len() > 4096 {
        m.clear();
    }
    m.insert(code.to_string(), f.clone());
    f
}

/// The parsed format of `code`; one longer than the character limit is a General format that keeps
/// the code it was made from. The engine itself formats through `parsed`, which doesn't copy it.
pub fn number_format(code: &str) -> NumberFormat {
    if code.len() > 4 * gridcraft_numfmt::MAX_FORMAT_CODE_CHARS {
        return NumberFormat::parse(code);
    }
    parsed(code)
}

/// Formats a value with a format code.
pub fn format(v: &Value, code: &str, wb: &Workbook) -> Formatted {
    format_value(v, &parsed(code), wb.date_system)
}

/// Style and RGB colours used to paint a grid cell, plus any conditional adornments.
pub struct CellLook {
    pub style: gridcraft_model::Style,
    pub fill: Option<[u8; 3]>,
    pub text_color: [u8; 3],
    pub conditional: Option<crate::cf::CfLook>,
}

/// A conditional format's fill as painted: a solid differential fill without a colour paints
/// the window colour, white (Excel for Mac 16.115.2, object-model measurement).
pub(crate) fn conditional_fill(mut fill: gridcraft_model::Fill) -> gridcraft_model::Fill {
    if fill.pattern == gridcraft_model::PatternType::Solid && fill.fg == gridcraft_model::Color::Auto {
        fill.fg = gridcraft_model::Color::Rgb(0xFFFFFF);
    }
    fill
}

/// Lays a conditional format's differential font over a cell's font. What the format states
/// wins, a stated automatic colour, `u val="none"` and a bold, italic or strike stated off
/// included; what it leaves unset keeps the cell's own.
pub(crate) fn conditional_font(font: &mut gridcraft_model::Font, st: &gridcraft_model::Style) {
    use gridcraft_model::{Color, Underline};

    let f = &st.font;
    let stated = &st.dxf_stated;
    if f.color != Color::Auto || stated.color {
        font.color = f.color;
    }
    for (dst, on, off) in
        [(&mut font.bold, f.bold, stated.bold), (&mut font.italic, f.italic, stated.italic), (&mut font.strike, f.strike, stated.strike)]
    {
        if on || off {
            *dst = on;
        }
    }
    if f.underline != Underline::None || stated.underline {
        font.underline = f.underline;
    }
}

/// Resolves the base, table or PivotTable, and conditional styles in the order used by the grid.
/// Use a separate conditional-format cache for each sheet.
pub fn cell_look(wb: &Workbook, si: usize, sh: &Sheet, c: CellRef, cf: &mut crate::cf::CfCache) -> CellLook {
    use gridcraft_model::PatternType;

    let mut style = if let Some(t) = sh.table_at(c) {
        crate::tables::table_cell_shown_style(wb, si, t, cf.table_edges(sh, t), c)
    } else if let Some(pt) = sh.pivot_at(c) {
        crate::pivot::pivot_cell_style(wb, sh, pt, c)
    } else {
        wb.styles.get(sh.style_id(c)).clone()
    };
    let conditional = cf.look(wb, si, c);
    if let Some(st) = conditional.as_ref().and_then(|l| l.style.as_ref()) {
        if st.fill.pattern != PatternType::None {
            style.fill = conditional_fill(st.fill);
        }
        conditional_font(&mut style.font, st);
        // In a differential style General means "not set" (#1163), unless explicitly stated.
        if crate::cf::style_sets_num_fmt(st) {
            style.num_fmt = st.num_fmt.clone();
        }
        if st.align.reading_order.is_some() {
            style.align.reading_order = st.align.reading_order;
        }
        for (dst, src) in [
            (&mut style.borders.left, st.borders.left),
            (&mut style.borders.right, st.borders.right),
            (&mut style.borders.top, st.borders.top),
            (&mut style.borders.bottom, st.borders.bottom),
        ] {
            if !src.is_none() {
                *dst = src;
            }
        }
    }
    let fill = conditional.as_ref().and_then(|l| l.scale_fill).or_else(|| match style.fill.pattern {
        PatternType::None => None,
        PatternType::Solid => style.fill.fg.resolve(&wb.theme),
        _ => {
            // Patterns are painted with a blend of foreground and background.
            let fg = style.fill.fg.resolve(&wb.theme).unwrap_or([0, 0, 0]);
            let bg = style.fill.bg.resolve(&wb.theme).unwrap_or([255, 255, 255]);
            Some(std::array::from_fn(|i| ((u16::from(fg[i]) + 3 * u16::from(bg[i])) / 4) as u8))
        }
    });
    let text_color = style.font.color.resolve(&wb.theme).unwrap_or([0, 0, 0]);
    CellLook { style, fill, text_color, conditional }
}

/// Initial grid text, before clipping and expansion of repeat fills. The grid selects the
/// General candidate using its own layout and localises displayed formulas.
pub fn grid_text(wb: &Workbook, sh: &Sheet, c: CellRef, v: &Value, fmt: &gridcraft_model::NumFmt, general: impl FnOnce(f64) -> String) -> Formatted {
    let code = fmt.display_code(wb.region);
    let plain = |text, numeric| Formatted { text, numeric, ..Formatted::default() };
    if sh.show_formulas
        && let Some(f) = sh.cell(c).and_then(|x| x.formula.as_ref())
    {
        return plain(formula_text(wb, sh, c, f), false);
    }
    if (!sh.show_zeros && v.as_f64() == Some(0.0)) || (code == "checkbox" && matches!(v, Value::Bool(_) | Value::Empty)) {
        return plain(String::new(), false);
    }
    if code == "General"
        && let Value::Number(n) = v
    {
        return plain(general(*n), true);
    }
    format(v, code, wb)
}

/// Whether typing `t` back into a General cell would not give the text `t` again (it would parse
/// as a number, boolean, error, date or formula, or lose a leading apostrophe). Such text is shown
/// for editing with a leading `'`, as Excel does for text carrying a quote prefix, so that
/// committing the editor unchanged keeps the cell as text.
fn text_needs_quote_prefix(t: &str, wb: &Workbook, sheet: usize) -> bool {
    if t.is_empty() {
        return false;
    }
    let first = t.chars().next();
    if matches!(first, Some('=' | '\'')) {
        return true;
    }
    // A `+` or `-` entry that reads as a formula becomes one (`+5+4`, `-abc`); one that doesn't
    // stays text (`--`, `+49 170 1234567`), as `input_to_cell` decides it.
    if matches!(first, Some('+' | '-'))
        && gridcraft_core::parse::starts_formula(t)
        && crate::cmd::edit::parse_typed_formula(t, wb, sheet).is_ok_and(|e| crate::cmd::edit::check_arg_counts(&e).is_ok())
    {
        return true;
    }
    !matches!(&gridcraft_core::parse::parse_input(t, wb.date_system).value, Value::Text(x) if x.as_ref() == t)
}

/// The table holding `c`, when that table's name finds it: a structured reference without a
/// table name means this table there, and one naming it can be shown without the name.
pub(crate) fn containing_table<'a>(wb: &Workbook, sheet: &'a Sheet, c: CellRef) -> Option<&'a gridcraft_model::Table> {
    let table = sheet.table_at(c)?;
    wb.table(&table.name).and_then(|(si, ti)| wb.sheet(si)?.tables.get(ti)).is_some_and(|found| std::ptr::eq(found, table)).then_some(table)
}

/// The A1 formula `f` as shown for cell `c` (its own cell, or the cell it is about to be entered
/// in), without changing the stored text or expression: an imported formula-bar spelling is kept
/// as written, and otherwise references to the table holding `c` omit the table name.
pub fn formula_text(wb: &Workbook, sheet: &Sheet, c: CellRef, f: &gridcraft_model::Formula) -> String {
    if let Some(display) = f.display_text() {
        return format!("={display}");
    }
    // A shared follower prints straight from its template, never materializing a shifted tree.
    if f.is_shared()
        && let Some((expr, dr, dc)) = f.expr_shifted()
    {
        let mut text = String::from("=");
        match containing_table(wb, sheet, c) {
            Some(t) => gridcraft_formula::printer::write_shifted_in_table(&mut text, expr, i64::from(dr), i64::from(dc), &t.name),
            None => gridcraft_formula::printer::write_shifted_into(&mut text, expr, i64::from(dr), i64::from(dc)),
        }
        return text;
    }
    let body = f.text();
    let mut text = String::with_capacity(body.len() + 1);
    text.push('=');
    if body.contains('[')
        && let Some(table) = containing_table(wb, sheet, c)
        && f.with_expr(|expr| gridcraft_formula::printer::write_in_table(&mut text, expr, &table.name)).is_some()
    {
        return text;
    }
    text.push_str(&body);
    text
}

/// What the cell editor and formula bar start from: contextual formula text, or the cell's input.
/// A constant number in a date or time format is shown as a date (as the grid shows it), not as its
/// serial. When the formatted text would not read back as the same date (for example
/// `dddd, mmmm d`), an ISO `yyyy-mm-dd` (with `hh:mm:ss` for a time of day; just `hh:mm:ss`
/// for a time alone) is used instead, and if even that would not read back, the serial.
pub fn edit_text(wb: &Workbook, sheet: &Sheet, c: CellRef) -> String {
    if !sheet.cell_pictures.contains_key(&c)
        && let Some(f) = sheet.cell(c).and_then(|cell| cell.formula.as_ref())
    {
        return formula_text(wb, sheet, c, f);
    }
    let raw = sheet.input_text(c);
    let Some(cell) = sheet.cell(c) else { return raw };
    if let Value::Text(t) = &cell.value
        && cell.formula.is_none()
        && wb.styles.get(cell.style).num_fmt.as_str() != "@"
        && text_needs_quote_prefix(t, wb, wb.sheet_index(&sheet.name).unwrap_or_else(|| wb.active_sheet()))
    {
        return format!("'{raw}");
    }
    let Value::Number(n) = &cell.value else { return raw };
    let code = wb.styles.get(cell.style).num_fmt.display_code(wb.region);
    if cell.formula.is_some() || !parsed(code).is_date() {
        return raw;
    }
    let reads_back = |s: &str| matches!(gridcraft_core::parse::parse_input(s, wb.date_system).value, Value::Number(m) if (m - n).abs() < 1e-9);
    let shown = format(&cell.value, code, wb).text;
    if reads_back(&shown) {
        return shown;
    }
    let Some(dt) = gridcraft_core::date::datetime_from_serial(wb.date_system, *n) else { return raw };
    let time = format!("{:02}:{:02}:{:02}", dt.hour, dt.minute, dt.second);
    let date = format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day);
    let iso = if *n < 1.0 {
        time
    } else if n.fract() == 0.0 {
        date
    } else {
        format!("{date} {time}")
    };
    if reads_back(&iso) { iso } else { raw }
}

/// Whether `c` has a formula or Python code that must not be shown: its cell is formatted
/// Hidden on a protected sheet. A spilled cell follows its anchor.
pub fn formula_hidden(wb: &Workbook, sheet: &Sheet, c: CellRef) -> bool {
    if !sheet.is_protected() {
        return false;
    }
    let at = match sheet.cell(c) {
        Some(x) if x.formula.is_some() || x.py.is_some() => c,
        _ => match sheet.spill_ranges.iter().find(|(_, r)| r.contains(c)) {
            Some((anchor, _)) => *anchor,
            None => return false,
        },
    };
    wb.styles.get(sheet.style_id(at)).protection.hidden
}

/// The text a cell shows (General up to the 11-character cell width; the grid narrows General
/// further to fit the column).
pub fn cell_text(wb: &Workbook, sheet: &Sheet, c: CellRef) -> String {
    if sheet.show_formulas
        && let Some(f) = sheet.cell(c).and_then(|x| x.formula.as_ref())
        && !formula_hidden(wb, sheet, c)
    {
        return formula_text(wb, sheet, c, f);
    }
    shown_text(wb, sheet, c)
}

/// Like [`cell_text`], reusing a caller-owned [`crate::cf::CfCache`] across a range so conditional
/// formatting `<dxf><numFmt>` overrides are evaluated efficiently.
pub fn cell_text_with_cf(wb: &Workbook, sheet: usize, sh: &Sheet, c: CellRef, cf: &mut crate::cf::CfCache) -> String {
    if sh.show_formulas
        && let Some(f) = sh.cell(c).and_then(|x| x.formula.as_ref())
        && !formula_hidden(wb, sh, c)
    {
        return formula_text(wb, sh, c, f);
    }
    let code = cf.effective_num_fmt(wb, sheet, sh, c);
    value_text_as(wb, &sh.value(c), &code)
}

/// Effective number format code of `c` on `sheet`, resolving any matching conditional formatting
/// `<dxf><numFmt>` override when `sheet` belongs to `wb`.
fn effective_code<'a>(wb: &'a Workbook, sheet: &'a Sheet, c: CellRef) -> std::borrow::Cow<'a, str> {
    let base = wb.styles.get(sheet.style_id(c)).num_fmt.display_code(wb.region);
    if crate::cf::has_num_fmt_rule(sheet, c)
        && let Some(si) = wb.sheets.iter().position(|s| std::ptr::eq(s.as_ref(), sheet))
    {
        let mut cf = crate::cf::CfCache::new();
        return cf.effective_num_fmt(wb, si, sheet, c);
    }
    std::borrow::Cow::Borrowed(base)
}

/// A cell's value with its number format applied, independent of column width: no `#####`
/// and no General narrowing (Save As CSV/Text writes this). Formulas give their result. A number
/// shown as General (also through a coloured or sectioned General, or a Text format) is written
/// as [`format_value_full`] writes it, never with an exponent: `&`'s 15 significant digits below
/// 1E+15 (`124412140710`, not `1.24412E+11`), the shortest round-trip digits from 1E+15 (every
/// integer below 1e16 exactly). Excel writes the cell display.
pub fn value_text(wb: &Workbook, sheet: &Sheet, c: CellRef) -> String {
    let code = effective_code(wb, sheet, c);
    with_fill_space(format_value_full(&sheet.value(c), &parsed(&code), wb.date_system))
}

/// Formats a value given apart from the cell (such as a formula's result not yet stored) at full
/// width, through the cell's base number format in the workbook's display region.
pub(crate) fn value_text_of(wb: &Workbook, sheet: &Sheet, c: CellRef, v: &Value) -> String {
    let style = wb.styles.get(sheet.style_id(c));
    with_fill_space(format_value_full(v, &parsed(style.num_fmt.display_code(wb.region)), wb.date_system))
}

/// Like [`value_text`], reusing a caller-owned [`crate::cf::CfCache`] across a range so conditional
/// formatting `<dxf><numFmt>` overrides are evaluated efficiently.
pub(crate) fn value_text_with_cf(
    wb: &Workbook,
    sheet: usize,
    sh: &Sheet,
    c: CellRef,
    cf: &mut crate::cf::CfCache,
    region: &gridcraft_core::Region,
) -> String {
    let code = cf.effective_num_fmt_in(wb, sheet, sh, c, region);
    with_fill_space(format_value_full(&sh.value(c), &parsed(&code), wb.date_system))
}

/// A cell's value through its number format, General at the 11-character cell width.
fn shown_text(wb: &Workbook, sheet: &Sheet, c: CellRef) -> String {
    shown_value_text(wb, sheet, c, &sheet.value(c))
}

pub(crate) fn shown_value_text(wb: &Workbook, sheet: &Sheet, c: CellRef, v: &Value) -> String {
    let code = effective_code(wb, sheet, c);
    value_text_as(wb, v, &code)
}

/// A value through a format code given apart from a cell, as a cell shows it (General at the
/// 11-character cell width). Print takes the code from the cell's effective look, which a
/// conditional format can override.
pub fn value_text_as(wb: &Workbook, v: &Value, code: &str) -> String {
    with_fill_space(format(v, code, wb))
}

/// The formatted text with a single space where a `*x` repeat fill would expand.
fn with_fill_space(f: Formatted) -> String {
    match f.fill {
        Some((_, pos)) => {
            let mut t = f.text;
            if pos <= t.len() && t.is_char_boundary(pos) {
                t.insert(pos, ' ');
            }
            t
        }
        None => f.text,
    }
}

/// Tab-separated text of a range, as the system clipboard gets it.
pub fn range_text(wb: &Workbook, sheet: usize, r: RangeRef) -> String {
    let Some(sh) = wb.sheet(sheet) else { return String::new() };
    let mut out = String::new();
    let mut cf = crate::cf::CfCache::new();
    let r = clipboard_range(r);
    for row in r.start.row..=r.end.row {
        if sh.is_row_hidden(row) {
            continue;
        }
        let mut first = true;
        for col in r.start.col..=r.end.col {
            if !first {
                out.push('\t');
            }
            first = false;
            let t = cell_text_with_cf(wb, sheet, sh, CellRef::new(row, col), &mut cf);
            // Like Excel, only text with a tab or line break is quoted (its quotes doubled);
            // `say "hi"` is copied as it is (#2225).
            if t.contains(['\t', '\n', '\r']) {
                out.push('"');
                out.push_str(&t.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(&t);
            }
        }
        out.push('\n');
    }
    out
}

/// The existing plain-text clipboard limit, shared with its HTML representation.
pub(crate) fn clipboard_range(r: RangeRef) -> RangeRef {
    if r.count() > 2_000_000 { RangeRef::new(r.start, r.start.offset_clamped(1999, 999)) } else { r }
}

/// Status-bar statistics for a selection: average, count (non-empty), numerical count, min,
/// max, sum.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Stats {
    pub count: u64,
    pub numeric: u64,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
    pub average: Option<f64>,
}

pub fn stats(sheet: &Sheet, ranges: &[RangeRef]) -> Stats {
    let mut s = Stats { min: f64::INFINITY, max: f64::NEG_INFINITY, ..Default::default() };
    let mut seen = std::collections::HashSet::new();
    for r in ranges {
        let r = match sheet.used_range().and_then(|u| r.intersection(&u)) {
            Some(x) => x,
            None => continue,
        };
        let mut visit = |c: CellRef, v: &Value| {
            if !seen.insert(c) || sheet.is_row_hidden(c.row) {
                return;
            }
            if v.is_empty() {
                return;
            }
            s.count += 1;
            if let Value::Number(n) = v {
                s.numeric += 1;
                s.sum += n;
                s.min = s.min.min(*n);
                s.max = s.max.max(*n);
            }
        };
        for (c, cell) in sheet.cells.iter_range(r) {
            visit(c, &cell.value);
        }
        for (c, v) in sheet.spill.range(r.start..=r.end) {
            if r.contains(*c) {
                visit(*c, v);
            }
        }
    }
    if s.numeric > 0 {
        s.average = Some(s.sum / s.numeric as f64);
    } else {
        s.min = 0.0;
        s.max = 0.0;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interactive_workbook_does_not_export_its_display_region_to_csv() {
        let mut session = crate::Session::with_display_region(gridcraft_core::region::lookup("en-CA"));
        session.new_workbook();
        session.execute("cell.set", serde_json::json!({"cell": "A1", "input": "=DATE(2001,2,10)"})).unwrap();
        let wb = &session.doc().unwrap().wb;
        assert_eq!(cell_text(wb, wb.active().unwrap(), CellRef::new(0, 0)), "2001-02-10");
        let export = |s: &mut crate::Session, params| {
            let res = s.execute("file.saveBytes", params).unwrap();
            String::from_utf8(crate::io::base64_decode(res["base64"].as_str().unwrap()).unwrap()).unwrap()
        };
        assert_eq!(export(&mut session, serde_json::json!({"format": "csv"})).trim_end(), "2/10/2001");
        assert_eq!(export(&mut session, serde_json::json!({"format": "csv", "region": "en-CA"})).trim_end(), "2001-02-10");
    }

    /// Showing a workbook in the session's region is not an edit and doesn't undo one.
    #[test]
    fn the_display_region_keeps_a_documents_saved_state() {
        let ca = gridcraft_core::region::lookup("en-CA");
        for modified in [false, true] {
            let mut session = crate::Session::with_display_region(ca);
            let mut doc = crate::DocState::new(Workbook::new(), None, "Book".into(), crate::Trust::Local);
            if modified {
                doc.wb = std::sync::Arc::new((*doc.wb).clone());
            }
            assert_eq!(doc.is_dirty(), modified);
            let i = session.add_document(doc);
            let doc = &session.documents()[i];
            assert_eq!(doc.is_dirty(), modified);
            assert!(std::ptr::eq(doc.wb.region, ca) && std::ptr::eq(doc.saved.region, ca));
        }
    }

    /// A format code far past Excel's 255 characters shows its values as General, for every cell
    /// that shares it, without being hashed into the cache each time.
    #[test]
    fn an_overlong_code_formats_as_general() {
        let wb = Workbook::new();
        let code = format!("0.00{}", "\"x\"".repeat(400_000));
        for _ in 0..1_000 {
            assert_eq!(format(&Value::Number(1.5), &code, &wb).text, "1.5");
        }
        assert_eq!(format(&Value::Number(1.5), "0.00", &wb).text, "1.50");
    }

    /// The public `number_format` keeps the code of an overlong format; it is General, but not the
    /// same format as a real `General`.
    #[test]
    fn number_format_keeps_an_overlong_code() {
        let code = format!("0.00{}", "\"x\"".repeat(2_000));
        let f = number_format(&code);
        assert!(f.is_general());
        assert_eq!(f.code(), code);
        assert_ne!(f, number_format("General"));
    }

    #[test]
    fn conditional_format_dxf_num_fmt_overrides_display_and_range_text() {
        use gridcraft_model::{CfOperator, CfRule, CondFormat, NumFmt, Style};

        let mut wb = Workbook::new();
        let base_style = wb.styles.intern(Style { num_fmt: NumFmt::new("0.0000"), ..Style::default() });
        let sh = wb.sheet_mut(0).unwrap();
        // Duration serials: 30s, 15m, 2h 10m, and a value overriding back to General.
        for (row, val) in [(0, 30.0 / 86_400.0), (1, 15.0 / 1440.0), (2, (2.0 * 60.0 + 10.0) / 1440.0), (3, 5.0)] {
            let c = CellRef::new(row, 0);
            sh.set_value(c, Value::Number(val));
            sh.set_style(c, base_style);
        }
        let r_dur = vec![RangeRef::new(CellRef::new(0, 0), CellRef::new(2, 0))];
        sh.cond_formats.push(CondFormat {
            ranges: r_dur.clone(),
            priority: 1,
            stop_if_true: true,
            rule: CfRule::CellIs {
                op: CfOperator::Less,
                a: "0.0006944".into(),
                b: None,
                style: Box::new(Style { num_fmt: NumFmt::new("s\"s\""), ..Style::default() }),
            },
        });
        sh.cond_formats.push(CondFormat {
            ranges: r_dur.clone(),
            priority: 2,
            stop_if_true: true,
            rule: CfRule::CellIs {
                op: CfOperator::Less,
                a: "0.04166".into(),
                b: None,
                style: Box::new(Style { num_fmt: NumFmt::new("[m]\"m\""), ..Style::default() }),
            },
        });
        sh.cond_formats.push(CondFormat {
            ranges: r_dur,
            priority: 3,
            stop_if_true: true,
            rule: CfRule::CellIs {
                op: CfOperator::GreaterOrEqual,
                a: "0.04166".into(),
                b: None,
                style: Box::new(Style { num_fmt: NumFmt::new("[h]\"h, \"m\"m\""), ..Style::default() }),
            },
        });
        let mut gen_style = Style::default();
        gen_style.dxf_stated.num_fmt = true;
        sh.cond_formats.push(CondFormat {
            ranges: vec![RangeRef::cell(CellRef::new(3, 0))],
            priority: 4,
            stop_if_true: true,
            rule: CfRule::CellIs { op: CfOperator::Equal, a: "5".into(), b: None, style: Box::new(gen_style) },
        });

        let sh = wb.sheet(0).unwrap();
        assert_eq!(cell_text(&wb, sh, CellRef::new(0, 0)), "30s");
        assert_eq!(cell_text(&wb, sh, CellRef::new(1, 0)), "15m");
        assert_eq!(cell_text(&wb, sh, CellRef::new(2, 0)), "2h, 10m");
        assert_eq!(cell_text(&wb, sh, CellRef::new(3, 0)), "5");
        assert_eq!(value_text(&wb, sh, CellRef::new(2, 0)), "2h, 10m");
        assert_eq!(range_text(&wb, 0, RangeRef::new(CellRef::new(0, 0), CellRef::new(3, 0))), "30s\n15m\n2h, 10m\n5\n");
    }

    #[test]
    fn shared_cf_cache_scans_rule_stats_once_across_loops() {
        use gridcraft_model::{CfRule, CondFormat, NumFmt, Style};
        let mut wb = Workbook::new();
        let sh = wb.sheet_mut(0).unwrap();
        for row in 0..40 {
            sh.set_value(CellRef::new(row, 0), Value::Number((row + 1) as f64));
        }
        sh.cond_formats.push(CondFormat {
            ranges: vec![RangeRef::new(CellRef::new(0, 0), CellRef::new(39, 0))],
            priority: 1,
            stop_if_true: false,
            rule: CfRule::Top10 {
                bottom: false,
                percent: false,
                rank: 5,
                style: Box::new(Style { num_fmt: NumFmt::new("0.00"), ..Style::default() }),
            },
        });
        sh.autofilter = Some(gridcraft_model::AutoFilter { range: RangeRef::new(CellRef::new(0, 0), CellRef::new(39, 0)), criteria: vec![] });

        let sh_ref = wb.sheet(0).unwrap();
        crate::cf::reset_scanned();
        let mut cf = crate::cf::CfCache::new();
        for row in 0..40 {
            let c = CellRef::new(row, 0);
            let t = cell_text_with_cf(&wb, 0, sh_ref, c, &mut cf);
            let v = value_text_with_cf(&wb, 0, sh_ref, c, &mut cf, wb.region);
            if row >= 35 {
                assert_eq!(t, format!("{}.00", row + 1));
                assert_eq!(v, format!("{}.00", row + 1));
            } else {
                assert_eq!(t, format!("{}", row + 1));
            }
        }
        assert_eq!(crate::cf::scanned_count(), 40, "shared CfCache must build Top10 stats once");

        crate::cf::reset_scanned();
        let vals = crate::cmd::data::filter_values(&wb, 0, 0);
        assert_eq!(vals.len(), 39);
        assert_eq!(crate::cf::scanned_count(), 40, "filter_values must reuse one CfCache across all rows");
    }

    #[test]
    fn explicit_general_dxf_num_fmt_roundtrips_and_overrides_percent_base_format() {
        use gridcraft_model::{CfOperator, CfRule, CondFormat, NumFmt, Style};

        let mut wb = Workbook::new();
        let pct = wb.styles.intern(Style { num_fmt: NumFmt::new("0.00%"), ..Style::default() });
        let mut explicit_general = Style::default();
        explicit_general.dxf_stated.num_fmt = true;
        let mut bold_only = Style::default();
        bold_only.font.bold = true;

        {
            let sh = wb.sheet_mut(0).unwrap();
            for row in 0..2 {
                let c = CellRef::new(row, 0);
                sh.set_value(c, Value::Number(0.25));
                sh.set_style(c, pct);
            }
            sh.cond_formats.push(CondFormat {
                ranges: vec![RangeRef::cell(CellRef::new(0, 0))],
                priority: 1,
                stop_if_true: false,
                rule: CfRule::CellIs { op: CfOperator::Greater, a: "0".into(), b: None, style: Box::new(explicit_general) },
            });
            sh.cond_formats.push(CondFormat {
                ranges: vec![RangeRef::cell(CellRef::new(1, 0))],
                priority: 2,
                stop_if_true: false,
                rule: CfRule::CellIs { op: CfOperator::Greater, a: "0".into(), b: None, style: Box::new(bold_only) },
            });
        }

        let bytes = gridcraft_xlsx::write_xlsx(&wb).unwrap();
        let (reopened, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
        let sh = reopened.sheet(0).unwrap();
        let st_gen = sh.cond_formats[0].rule.style().unwrap();
        let st_bold = sh.cond_formats[1].rule.style().unwrap();
        assert!(crate::cf::style_sets_num_fmt(st_gen), "explicit General dxf numFmt must satisfy style_sets_num_fmt");
        assert!(!crate::cf::style_sets_num_fmt(st_bold), "bold-only dxf must not claim to set numFmt");
        assert_eq!(cell_text(&reopened, sh, CellRef::new(0, 0)), "0.25");
        assert_eq!(value_text(&reopened, sh, CellRef::new(0, 0)), "0.25");
        assert_eq!(cell_text(&reopened, sh, CellRef::new(1, 0)), "25.00%");
    }

    /// `parsed` returns a plain `General` early for codes over `4 * MAX_FORMAT_CODE_CHARS`
    /// without copying the overlong code (unlike `number_format`) or inserting into the cache.
    #[test]
    fn parsed_overlong_code_returns_general_without_caching() {
        let overlong = format!("#,##0;{}", "\"x\"".repeat(4 * gridcraft_numfmt::MAX_FORMAT_CODE_CHARS));
        assert!(overlong.len() > 4 * gridcraft_numfmt::MAX_FORMAT_CODE_CHARS);

        let local_cache: Mutex<HashMap<String, NumberFormat>> = Mutex::new(HashMap::new());
        let f = parsed_in(&local_cache, &overlong);
        assert!(f.is_general());
        assert_eq!(f.code(), "General");
        assert_eq!(f, NumberFormat::parse("General"));
        assert_eq!(local_cache.lock().unwrap().len(), 0, "overlong code must not be cached");

        // Positive control: a normal code is cached and increases cache length.
        let normal = parsed_in(&local_cache, "0.00");
        assert_eq!(normal.code(), "0.00");
        assert_eq!(local_cache.lock().unwrap().len(), 1);

        // Overlong call against the process-wide `parsed()` cache also returns `General` without inserting.
        let global = parsed(&overlong);
        assert!(global.is_general());
        assert_eq!(global.code(), "General");
        assert!(!PARSED_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&overlong));
    }

    /// Excel for Mac 16.115.2, object-model measurement: a conditional format whose differential
    /// fill is `patternType="solid"` with no colour paints white, and a stated Text 1 font colour
    /// paints black over a white cell font.
    #[test]
    fn conditional_solid_fill_without_colour_paints_white_and_text_1_overrides() {
        use gridcraft_model::{CfRule, Color, CondFormat, Fill, Style};
        let mut wb = Workbook::new();
        let mut white = wb.styles.get(gridcraft_model::StyleId::DEFAULT).clone();
        white.font.color = Color::Theme(0, 0);
        let white = wb.styles.intern(white);
        let sh = wb.sheet_mut(0).unwrap();
        let c = CellRef::new(0, 0);
        sh.set_value(c, Value::Number(1.0));
        sh.set_style(c, white);
        let mut dxf = Style { fill: Fill::solid(Color::Auto), ..Style::default() };
        dxf.font.color = Color::Theme(1, 0);
        sh.cond_formats.push(CondFormat {
            ranges: vec![RangeRef::cell(c)],
            priority: 1,
            stop_if_true: false,
            rule: CfRule::Expression { formula: "TRUE".into(), style: Box::new(dxf) },
        });
        let sh = wb.sheet(0).unwrap();
        let look = cell_look(&wb, 0, sh, c, &mut crate::cf::CfCache::new());
        assert_eq!(look.fill, Some([255, 255, 255]));
        assert_eq!(look.text_color, [0, 0, 0]);
    }

    /// A cell coloured, underlined, bold, italic and struck through, value 5, under a rule
    /// `cellIs > 1` with `dxf`: the cell's own font and the font it shows.
    fn font_under_rule(dxf: gridcraft_model::Style) -> (gridcraft_model::Font, CellLook) {
        use gridcraft_model::{CfOperator, CfRule, Color, CondFormat, Underline};
        let mut wb = Workbook::new();
        let own = wb.styles.derive(gridcraft_model::StyleId::DEFAULT, |s| {
            s.font.color = Color::rgb(200, 30, 40);
            s.font.underline = Underline::Single;
            (s.font.bold, s.font.italic, s.font.strike) = (true, true, true);
        });
        let sh = wb.sheet_mut(0).unwrap();
        let c = CellRef::new(0, 0);
        sh.set_value(c, Value::Number(5.0));
        sh.set_style(c, own);
        let rule = CfRule::CellIs { op: CfOperator::Greater, a: "1".into(), b: None, style: Box::new(dxf) };
        sh.cond_formats.push(CondFormat { ranges: vec![RangeRef::cell(c)], priority: 1, stop_if_true: false, rule });
        let look = cell_look(&wb, 0, wb.sheet(0).unwrap(), c, &mut crate::cf::CfCache::new());
        (wb.styles.get(own).font.clone(), look)
    }

    /// A differential font's stated automatic colour (`<color auto="1"/>`) paints the automatic
    /// colour over the cell's own; an unstated colour keeps the cell's.
    #[test]
    fn conditional_automatic_colour_overrides_the_cell_colour() {
        let mut dxf = gridcraft_model::Style::default();
        let (own, unstated) = font_under_rule(dxf.clone());
        assert_eq!(unstated.style.font.color, own.color);
        dxf.dxf_stated.color = true;
        let (_, look) = font_under_rule(dxf);
        assert_ne!(look.style.font.color, own.color);
        assert_eq!(look.style.font.color, gridcraft_model::Font::default().color);
        assert_ne!(look.text_color, unstated.text_color);
    }

    /// A differential `<u val="none"/>` clears the cell's underline; no `<u>` keeps it.
    #[test]
    fn conditional_underline_none_clears_the_cell_underline() {
        let mut dxf = gridcraft_model::Style::default();
        let (own, unstated) = font_under_rule(dxf.clone());
        assert_eq!(unstated.style.font.underline, own.underline);
        dxf.dxf_stated.underline = true;
        let (_, look) = font_under_rule(dxf);
        assert_ne!(look.style.font.underline, own.underline);
        assert_eq!(look.style.font.underline, gridcraft_model::Font::default().underline);
    }

    /// A differential bold, italic or strike stated off (`val="0"`) clears the cell's own, each
    /// on its own; the ones the format leaves unset stay on.
    #[test]
    fn conditional_bold_italic_and_strike_stated_off_clear_the_cell_font() {
        let flags = |f: &gridcraft_model::Font| [f.bold, f.italic, f.strike];
        for i in 0..3 {
            let mut dxf = gridcraft_model::Style::default();
            *[&mut dxf.dxf_stated.bold, &mut dxf.dxf_stated.italic, &mut dxf.dxf_stated.strike][i] = true;
            let (own, look) = font_under_rule(dxf);
            let mut expected = flags(&own);
            expected[i] = false;
            assert_eq!(flags(&look.style.font), expected, "stated off: {i}");
        }
    }
}
