//! Workbooks.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use gridcraft_core::{CellRef, DateSystem, RangeRef, Value};
use gridcraft_formula::Expr;
use serde::{Deserialize, Serialize};

use crate::cell::Formula;
use crate::sheet::Sheet;
use crate::style::{StyleTable, Theme};

struct TableRename<'a> {
    /// Present on rename, absent on sheet copy (which only retargets structured references).
    wb: Option<&'a Workbook>,
    old: &'a str,
    new: &'a str,
}

impl TableRename<'_> {
    fn replacement(&self, n: &str, sheet: usize, env: &[String]) -> Option<Expr> {
        let wb = self.wb?;
        if n.starts_with('[') {
            return None;
        }
        let (scope, bare, qualifier) = match n.rsplit_once('!') {
            Some((s, b)) => (wb.sheet_index(s)?, b, Some(s)),
            None => (sheet, n, None),
        };
        if !bare.eq_ignore_ascii_case(self.old) || wb.name(bare, scope).is_some() {
            return None;
        }
        let renamed = qualifier.map_or_else(|| self.new.into(), |s| format!("{s}!{}", self.new));
        Some(if env.iter().any(|local| gridcraft_formula::same_name(local, &renamed)) || wb.name(self.new, scope).is_some() {
            Expr::Struct(gridcraft_formula::StructRef { table: self.new.into(), specifiers: vec![], col_start: None, col_end: None })
        } else {
            Expr::Name(renamed)
        })
    }

    /// The replacement for a table token (`structured`) or a free name read on `sheet`.
    fn token(&self, n: &str, structured: bool, sheet: usize, env: &[String]) -> Option<Expr> {
        if structured {
            return n.eq_ignore_ascii_case(self.old).then(|| Expr::Name(self.new.into()));
        }
        self.replacement(n, sheet, env)
    }

    /// Formula text read on `sheet` with the table renamed, when that changes it.
    fn text(&self, text: &str, sheet: usize) -> Option<String> {
        self.expression_text(gridcraft_formula::parse_name(text).ok()?, text, sheet)
    }

    fn expression_text(&self, mut e: Expr, text: &str, sheet: usize) -> Option<String> {
        if !self.might_use_table(&e) || !rewrite_table_tokens(&mut e, &|n, structured, env| self.token(n, structured, sheet, env)) {
            return None;
        }
        let prefix = if text.trim_start().starts_with('=') { "=" } else { "" };
        Some(format!("{prefix}{}", gridcraft_formula::print(&e)))
    }

    /// Sheet `i`'s cell formulas that change with the table renamed.
    fn cells(&self, sheet: &Sheet, i: usize) -> Vec<(CellRef, Formula)> {
        sheet
            .cells
            .iter()
            .filter_map(|(c, cell)| {
                let f = cell.formula.as_ref()?;
                f.with_expr(|e| {
                    if !self.might_use_table(e) {
                        return None;
                    }
                    let mut ne = e.clone();
                    rewrite_table_tokens(&mut ne, &|n, structured, env| self.token(n, structured, i, env))
                        .then(|| (c, f.rewritten(ne).with_array(f.array)))
                })?
            })
            .collect()
    }

    fn features(&self, sheet: &mut Sheet, si: usize) {
        let text = |f: &mut String| {
            if let Some(new) = self.text(f, si) {
                *f = new;
            }
        };
        let threshold = |v: &mut crate::CfValueKind| {
            if let crate::CfValueKind::Formula(f) = v {
                text(f);
            }
        };
        for cf in &mut sheet.cond_formats {
            match &mut cf.rule {
                crate::CfRule::CellIs { a, b, .. } => {
                    text(a);
                    b.iter_mut().for_each(text);
                }
                crate::CfRule::Expression { formula, .. } => text(formula),
                crate::CfRule::ColorScale { stops } => stops.iter_mut().for_each(|(v, _)| threshold(v)),
                crate::CfRule::DataBar { min, max, .. } => {
                    threshold(min);
                    threshold(max);
                }
                crate::CfRule::IconSet { thresholds, .. } => thresholds.iter_mut().for_each(threshold),
                _ => {}
            }
        }
        for dv in &mut sheet.validations {
            text(&mut dv.f1);
            dv.f2.iter_mut().for_each(text);
        }
        for chart in &mut sheet.charts {
            for series in &mut chart.series {
                text(&mut series.values);
                series.categories.iter_mut().for_each(text);
                series.bubble_sizes.iter_mut().for_each(text);
                // A bare series title can be literal text, even if it is the table name.
                if let Some(name) = &mut series.name
                    && let Ok(e) = gridcraft_formula::parse(name)
                    && (name.trim_start().starts_with('=') || matches!(&e, Expr::Struct(r) if r.table.eq_ignore_ascii_case(self.old)))
                    && let Some(new) = self.expression_text(e, name, si)
                {
                    *name = new;
                }
            }
        }
    }

    fn might_use_table(&self, e: &Expr) -> bool {
        let mut found = false;
        e.walk(&mut |e| {
            found |= match e {
                Expr::Name(n) => n.rsplit('!').next().is_some_and(|n| n.eq_ignore_ascii_case(self.old)),
                Expr::Struct(r) => r.table.eq_ignore_ascii_case(self.old),
                _ => false,
            };
        });
        found
    }
}

/// Rewrites table tokens and free names, leaving LET/LAMBDA binders, bound names and text alone.
/// The callback receives a name, whether it is the table token of a structured reference, and
/// the lexical binders currently in scope. For a table token it returns the new name, or any
/// other expression to take the whole structured reference's place.
pub fn rewrite_table_tokens(e: &mut Expr, replacement: &impl Fn(&str, bool, &[String]) -> Option<Expr>) -> bool {
    fn args(xs: &mut [Expr], env: &mut Vec<String>, replacement: &impl Fn(&str, bool, &[String]) -> Option<Expr>) -> bool {
        xs.iter_mut().fold(false, |changed, e| visit(e, env, replacement) | changed)
    }
    fn visit(mut e: &mut Expr, env: &mut Vec<String>, replacement: &impl Fn(&str, bool, &[String]) -> Option<Expr>) -> bool {
        let mut changed = false;
        while let Expr::Binary(_, a, b) = e {
            changed |= visit(b, env, replacement);
            e = a;
        }
        changed
            | match e {
                Expr::Struct(st) if !st.table.is_empty() => match replacement(&st.table, true, env) {
                    Some(Expr::Name(n)) => {
                        st.table = n;
                        true
                    }
                    Some(other) => {
                        *e = other;
                        true
                    }
                    None => false,
                },
                Expr::Name(n) if !env.iter().any(|local| gridcraft_formula::same_name(local, n)) => match replacement(n, false, env) {
                    Some(new) => {
                        *e = new;
                        true
                    }
                    None => false,
                },
                Expr::Call(name, args) if gridcraft_formula::builtin_identity(name) == "LET" && args.len() >= 3 && args.len() % 2 != 0 => {
                    let Some((body, pairs)) = args.split_last_mut() else { return changed };
                    let before = env.len();
                    let mut rewritten = false;
                    for [binder, value] in pairs.as_chunks_mut::<2>().0 {
                        let Expr::Name(n) = binder else {
                            env.truncate(before);
                            return changed | rewritten;
                        };
                        rewritten |= visit(value, env, replacement);
                        env.push(n.clone());
                    }
                    rewritten |= visit(body, env, replacement);
                    env.truncate(before);
                    rewritten
                }
                Expr::Call(name, args) if gridcraft_formula::builtin_identity(name) == "LAMBDA" => {
                    let Some((body, params)) = args.split_last_mut() else { return changed };
                    let before = env.len();
                    for param in params {
                        let Expr::Name(n) = param else {
                            env.truncate(before);
                            return changed;
                        };
                        env.push(n.trim_start_matches('[').trim_end_matches(']').into());
                    }
                    let rewritten = visit(body, env, replacement);
                    env.truncate(before);
                    rewritten
                }
                Expr::Call(name, _) if gridcraft_formula::builtin_identity(name) == "LET" => false,
                Expr::Call(_, xs) => args(xs, env, replacement),
                Expr::Invoke(c, xs) => visit(c, env, replacement) | args(xs, env, replacement),
                Expr::Array(rows) => rows.iter_mut().fold(false, |changed, row| args(row, env, replacement) | changed),
                Expr::Unary(_, inner) | Expr::Paren(inner) => visit(inner, env, replacement),
                _ => false,
            }
    }
    visit(e, &mut Vec::new(), replacement)
}

/// Most equation source, in bytes, one [`Workbook::refresh_equations`] lays out: about 2,500
/// typical equations, or a few seconds of the slowest 4 KB sources.
pub const MAX_EQUATION_LAYOUT_BYTES: usize = 128 * 1024;

/// Why an equation past [`MAX_EQUATION_LAYOUT_BYTES`] has no layout.
pub const EQUATION_BUDGET_MESSAGE: &str = "This workbook has more equations than are laid out at once; edit this equation to lay it out.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CalcMode {
    #[default]
    Automatic,
    AutomaticExceptTables,
    Manual,
}

/// Options › Advanced › "For objects, show" (`<workbookPr showObjects>`, ECMA-376 `ST_Objects`):
/// whether charts, pictures, shapes and slicers are drawn. Ctrl+6 switches between `All` and
/// `None`; `Placeholders` only comes from files and is kept as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShowObjects {
    #[default]
    All,
    Placeholders,
    None,
}

/// The workbook window's display settings from `<workbookView>` (Excel: File › Options ›
/// Advanced, "Display options for this workbook"): whether the window shows the sheet tabs
/// and the two scroll bars, and how much of the horizontal bar the tabs take (`tabRatio`,
/// thousandths of the bar; the format's default is 600). XLSX I/O normalizes this
/// share to 0–1000, including values supplied directly through the model.
///
/// The values are modelled so an open + save keeps them — a workbook Excel saved with the
/// tabs hidden must not come back with them shown and the settings gone. The app does not
/// act on them yet and there is no Options control for them; that is the other half of
/// storytold/gridcraft#3057.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkbookView {
    #[serde(default = "yes")]
    pub show_sheet_tabs: bool,
    #[serde(default = "yes")]
    pub show_horizontal_scroll: bool,
    #[serde(default = "yes")]
    pub show_vertical_scroll: bool,
    #[serde(default = "default_tab_ratio")]
    pub tab_ratio: u32,
}

fn yes() -> bool {
    true
}

fn default_tab_ratio() -> u32 {
    600
}

impl Default for WorkbookView {
    fn default() -> Self {
        WorkbookView { show_sheet_tabs: true, show_horizontal_scroll: true, show_vertical_scroll: true, tab_ratio: default_tab_ratio() }
    }
}

impl WorkbookView {
    /// The entire bar, in thousandths: the upper bound used by XLSX I/O.
    pub const MAX_TAB_RATIO: u32 = 1000;

    fn is_default(&self) -> bool {
        *self == WorkbookView::default()
    }
}

/// File › Options › Formulas › Calculation options, stored per workbook (`<calcPr>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalcSettings {
    pub mode: CalcMode,
    /// Enable iterative calculation: circular references are calculated repeatedly instead of
    /// reporting an error.
    pub iterative: bool,
    /// Maximum Iterations, 1 to [`CalcSettings::MAX_ITERATIONS`].
    pub max_iterations: u32,
    /// Maximum Change: iteration stops once no value in a circular reference changes by more.
    pub max_change: f64,
    /// Use precision as displayed.
    pub precision_as_displayed: bool,
    /// R1C1 reference style (`<calcPr refMode="R1C1"/>`): kept with the file and written back;
    /// GridCraft itself shows and takes A1 references.
    #[serde(default)]
    pub r1c1: bool,
}

impl Default for CalcSettings {
    fn default() -> Self {
        CalcSettings {
            mode: CalcMode::Automatic,
            iterative: false,
            max_iterations: Self::DEFAULT_ITERATIONS,
            max_change: Self::DEFAULT_CHANGE,
            precision_as_displayed: false,
            r1c1: false,
        }
    }
}

impl CalcSettings {
    pub const DEFAULT_ITERATIONS: u32 = 100;
    pub const DEFAULT_CHANGE: f64 = 0.001;
    /// The largest Maximum Iterations Excel accepts.
    pub const MAX_ITERATIONS: u32 = 32_767;

    /// Sets Maximum Iterations, kept within 1 to [`CalcSettings::MAX_ITERATIONS`].
    pub fn set_max_iterations(&mut self, n: u32) {
        self.max_iterations = n.clamp(1, Self::MAX_ITERATIONS);
    }

    /// Sets Maximum Change (its magnitude); a value that isn't finite is ignored.
    pub fn set_max_change(&mut self, d: f64) {
        if d.is_finite() {
            self.max_change = d.abs();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DefinedName {
    pub name: String,
    /// `None` = workbook scope; otherwise the sheet index.
    pub scope: Option<usize>,
    /// Formula text without `=` (`Sheet1!$A$1:$A$10`, `0.07`, `LAMBDA(x,x*2)`).
    pub formula: String,
    pub comment: String,
    pub hidden: bool,
    /// The name's identity while the app runs ([`DefinitionUid`]). Not in JSON or the file.
    #[serde(skip)]
    pub uid: DefinitionUid,
    /// Read from an Excel 97-2003 (`.xls`) file with relative parts: Compatibility Mode keeps
    /// such a workbook on the 65,536 × 256 grid, and [MS-XLS] RgceLocRel wraps a relative row
    /// modulo 65,536 and column modulo 256. The text keeps the residues as seen from A1
    /// (`A65531` is six rows up), so calculation wraps its relative parts on that grid
    /// ([`gridcraft_formula::adjust::BIFF8_ROWS`]), structural edits leave them in place, and an
    /// XLSX save writes them for the big grid. A definition replaced in GridCraft is an ordinary
    /// one. Kept in JSON; never written to an XLSX file.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_grid: bool,
}

/// Whether canonical formula text starts with a direct `LAMBDA(` call. This is a prefix
/// check, not a parse or a test of what the formula evaluates to.
pub fn starts_with_lambda(formula: &str) -> bool {
    formula.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("LAMBDA("))
}

/// The identity of a defined name or table while the app runs, so that what was bound to it (a
/// PivotTable's source) can tell it from another one with the same text. Editing the definition
/// keeps it; a definition deleted and made again gets a new one (they are never reused), and
/// undo brings the old one back with the definition. Never saved. It is not content: any two
/// compare equal, so comparing names compares what they hold; compare identities with
/// [`DefinitionUid::get`].
#[derive(Clone, Copy, Debug)]
pub struct DefinitionUid(u64);

/// The next [`DefinitionUid`]; 0 is never given out.
static NEXT_DEFINITION_UID: AtomicU64 = AtomicU64::new(1);

impl DefinitionUid {
    pub fn fresh() -> DefinitionUid {
        DefinitionUid(NEXT_DEFINITION_UID.fetch_add(1, Ordering::Relaxed))
    }
    pub fn get(self) -> u64 {
        self.0
    }
}

impl Default for DefinitionUid {
    fn default() -> DefinitionUid {
        DefinitionUid::fresh()
    }
}

impl PartialEq for DefinitionUid {
    fn eq(&self, _: &DefinitionUid) -> bool {
        true
    }
}

/// The language, script, country and font a document gives one script's text by default, each
/// `None` when unstated. Codes are as files spell them (`de`/`DE`; ODF states "no language" as
/// language `zxx` with country `none`). ODF 1.2 and later can also state a script code (`Latn` in `sr-Latn-RS`) and a full
/// BCP 47 tag for locales the separate codes cannot express (`ca-ES-valencia`); both are kept so
/// such a locale survives open and save.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScriptDefault {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// ISO 15924 script code (ODF `fo:script`, `style:script-asian`, `style:script-complex`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// BCP 47 language tag (ODF `style:rfc-language-tag`, `-asian`, `-complex`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rfc_language_tag: Option<String>,
    /// The font family name (not an ODF `style:font-face` declaration name: a reader resolves
    /// `style:font-name-asian`/`-complex` to its family, a writer declares a face for it). Read
    /// for Asian and complex text only; Western text takes the default style's font, so
    /// `western.font` is unused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

impl ScriptDefault {
    pub fn is_empty(&self) -> bool {
        self.language.is_none() && self.script.is_none() && self.country.is_none() && self.rfc_language_tag.is_none() && self.font.is_none()
    }
}

/// Default language and fonts of Western, Asian (CJK) and complex (right-to-left, Indic) text.
/// Empty unless a reader for a format that states them fills them (OpenDocument puts them on
/// its default cell style); Excel has no equivalent, so XLSX neither reads nor writes them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextDefaults {
    #[serde(default, skip_serializing_if = "ScriptDefault::is_empty")]
    pub western: ScriptDefault,
    #[serde(default, skip_serializing_if = "ScriptDefault::is_empty")]
    pub asian: ScriptDefault,
    #[serde(default, skip_serializing_if = "ScriptDefault::is_empty")]
    pub complex: ScriptDefault,
}

impl TextDefaults {
    pub fn is_empty(&self) -> bool {
        self.western.is_empty() && self.asian.is_empty() && self.complex.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocProps {
    pub title: String,
    pub subject: String,
    pub author: String,
    pub company: String,
    pub keywords: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_modified_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub created: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub modified: String,
}

/// The values a linked workbook had when the file was last saved with the link updated
/// (`<externalLink>` `sheetDataSet`). `[n]` in a formula is the workbook's `external_books[n - 1]`.
/// GridCraft doesn't open linked files: references into them read these values, as Excel does
/// while the source is closed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalBook {
    pub sheets: Vec<ExternalSheet>,
    /// The linked workbook's defined names (`[1]!Rates`, `[1]Sheet1!Rates`).
    pub names: Vec<ExternalName>,
    /// The link isn't to a workbook (a DDE or OLE link), or its part is missing or unreadable.
    /// What formulas read through it can't be calculated, apart from `items`: the cells keep the
    /// values saved for them.
    pub opaque: bool,
    /// A DDE link's items with the values saved for them (`[1]!Price` reads item `Price`). An
    /// item saved without values isn't here.
    pub items: Vec<(String, Value)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalSheet {
    pub name: String,
    /// Cached cells, sorted by position (row, then column).
    pub cells: Vec<(CellRef, Value)>,
    /// The last update of the link couldn't read this sheet (`refreshError`): Excel keeps the
    /// cells it had saved. What it shows for anything else in it differs between files (`#REF!`
    /// or 0); see `gridcraft_calc::linked_value`.
    pub refresh_error: bool,
    /// The link saved no cells for this sheet at all (no `sheetData` for it, as when the file
    /// has no `sheetDataSet`): what Excel showed for references into it isn't known.
    pub missing: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExternalName {
    pub name: String,
    /// Index into the book's `sheets` of the sheet the name is scoped to; `None` = workbook scope.
    pub sheet: Option<usize>,
    /// What the name refers to (without `=`); its sheets are the linked workbook's. Empty when
    /// the file saved the name without a definition.
    pub refers_to: String,
}

impl ExternalBook {
    pub fn sheet(&self, name: &str) -> Option<&ExternalSheet> {
        self.sheets.get(self.sheet_index(name)?)
    }
    /// The position in `sheets` of the sheet named `name`.
    pub fn sheet_index(&self, name: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(name))
    }
    /// The name `name` as seen from sheet `sheet` (`None` = from the workbook): the sheet's own
    /// name first, then the workbook-scoped one.
    pub fn name(&self, name: &str, sheet: Option<&str>) -> Option<&ExternalName> {
        let si = sheet.and_then(|s| self.sheet_index(s));
        let find = |scope: Option<usize>| self.names.iter().find(|n| n.sheet == scope && n.name.eq_ignore_ascii_case(name));
        si.and_then(|i| find(Some(i))).or_else(|| find(None))
    }
    /// The value saved for DDE item `name` as a formula writes it: `[1]!Price`, or quoted when it
    /// isn't a plain word (`[1]!'0#NG: 2 16'`, `''` for a quote).
    pub fn item(&self, name: &str) -> Option<&Value> {
        let name = name.strip_prefix('\'').and_then(|n| n.strip_suffix('\'')).unwrap_or(name);
        let decoded = name.contains("''").then(|| name.replace("''", "'"));
        let name = decoded.as_deref().unwrap_or(name);
        self.items.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v)
    }
}

impl ExternalSheet {
    /// The cached value at `c` (blank when the link didn't store the cell).
    pub fn value(&self, c: CellRef) -> Value {
        self.cached_value(c).cloned().unwrap_or_default()
    }

    /// Looks up a cached cell record, distinguishing a saved blank from an absent record.
    pub fn cached_value(&self, c: CellRef) -> Option<&Value> {
        self.cells.binary_search_by_key(&c, |(p, _)| *p).ok().and_then(|i| self.cells.get(i)).map(|(_, v)| v)
    }
    /// The last refresh failed and this sheet contains no cached cells.
    pub fn unreadable(&self) -> bool {
        self.refresh_error && self.cells.is_empty()
    }
    /// The cached cells inside `range`, in order.
    pub fn cells_in(&self, range: RangeRef) -> impl Iterator<Item = &(CellRef, Value)> {
        let from = self.cells.partition_point(|(p, _)| p.row < range.start.row);
        self.cells.get(from..).unwrap_or_default().iter().take_while(move |(p, _)| p.row <= range.end.row).filter(move |(p, _)| range.contains(*p))
    }
    /// The smallest range holding every cached cell.
    pub fn extent(&self) -> Option<RangeRef> {
        let (first, last) = (self.cells.first()?.0, self.cells.last()?.0);
        let (c0, c1) = self.cells.iter().fold((u32::MAX, 0), |(a, b), (p, _)| (a.min(p.col), b.max(p.col)));
        Some(RangeRef::new(CellRef::new(first.row, c0), CellRef::new(last.row, c1)))
    }
}
/// One phonetic (furigana) run of a string item (`<rPh>`): the reading `text` and the range of the
/// base text it annotates.
///
/// `start` and `end` are zero-based offsets into the base text (`sb` and `eb` in the file) with
/// `start < end`; reading keeps them within the text's length in UTF-16 code units. Behaviour
/// reference: ISO/IEC 29500-1 §18.4.6 `rPh` and the Microsoft Learn `PhoneticRun` class.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneticRun {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

/// The `<phoneticPr>` of a string item: how its phonetic runs are displayed. `kind` (`type`) and
/// `alignment` only ever hold values ISO/IEC 29500-1 §18.18.57 `ST_PhoneticType` / §18.18.56
/// `ST_PhoneticAlignment` define, so damaged files cannot be written back invalid.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneticProps {
    /// `fontId`: a required attribute, an index into the style sheet's fonts. A file without one
    /// gets 0 — the Normal style's font, which an out-of-range index falls back to anyway.
    #[serde(default)]
    pub font_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<String>,
}

/// The phonetic (furigana) data of one shared string: its `<rPh>` runs, in document order, and its
/// `<phoneticPr>` when the file had one.
///
/// `text` is the string's base text — the only handle a cell keeps on its shared string — and is
/// the key the writer uses to re-emit the runs next to the right `<si>`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneticString {
    pub text: String,
    pub runs: Vec<PhoneticRun>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<PhoneticProps>,
}

fn is_all(s: &ShowObjects) -> bool {
    *s == ShowObjects::All
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workbook {
    pub sheets: Vec<Arc<Sheet>>,
    pub names: Vec<DefinedName>,
    pub styles: StyleTable,
    pub theme: Theme,
    pub date_system: DateSystem,
    pub calc: CalcSettings,
    #[serde(default, skip_serializing_if = "is_all")]
    pub show_objects: ShowObjects,
    /// Trust Center › Privacy Options › "Remove personal information from file properties on save"
    /// (`<workbookPr filterPrivacy="1"/>`): kept with the file, and while it is on the author and
    /// company are left out of the XLSX files GridCraft writes, as Excel leaves them empty. Other
    /// formats aren't filtered: the workbook's own serialization still holds them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remove_personal_info: bool,
    /// Read and set with [`Workbook::active_sheet`] and [`Workbook::set_active_sheet`].
    pub active_sheet: ActiveSheet,
    /// The workbook window's display settings (`<workbookView>`), kept across an open + save.
    #[serde(default, skip_serializing_if = "WorkbookView::is_default")]
    pub view: WorkbookView,
    pub props: DocProps,
    /// Workbook structure protection.
    pub protected_structure: bool,
    /// Hash of the structure protection's password, never the password. XLSX
    /// `workbookProtection` writes its Excel form ([`crate::PasswordHash::excel`]); a digest
    /// alone has none and is not written there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure_password: Option<crate::PasswordHash>,
    /// "Password to modify" (XLSX `fileSharing`): the file opens read-only unless it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_reservation: Option<WriteReservation>,
    /// Custom fill lists (Options › Custom Lists) beyond the built-in ones.
    pub custom_lists: Vec<Vec<String>>,
    /// Named cell styles (Cell Styles gallery): name → style.
    pub cell_styles: Vec<(String, crate::style::Style)>,
    /// XLSX font-table entry zero when it differs from the default cell format's font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_width_font: Option<crate::Font>,
    /// The XLSX number-format table explicitly declares built-in ID 0 with an empty code.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub xlsx_empty_general_declaration: bool,
    /// Phonetic (furigana) data of shared strings (`xl/sharedStrings.xml`), one entry per distinct
    /// reading of a text, so that an open + save keeps a Japanese workbook's readings. A text cell
    /// takes the first entry with its text, unless its sheet names another one (or none) for it
    /// in [`crate::Sheet::phonetic_cells`]: the same kanji can be read differently in two cells,
    /// and Excel then holds two `<si>` items with the same base text.
    ///
    /// Empty for workbooks without phonetic data; not present in older JSON. Modelled data
    /// (unlike [`Workbook::preserved`], which holds unmodelled parts), so it is saved to JSON as
    /// well as to XLSX.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phonetics: Vec<PhoneticString>,
    /// The formatted runs of rich text values, each stored once; cells name theirs with
    /// [`crate::Cell::rich`]. Empty for workbooks without rich text; not present in older JSON.
    #[serde(default, skip_serializing_if = "crate::rich::RichTexts::is_empty")]
    pub rich_texts: crate::rich::RichTexts,
    /// Custom indexed colours used by rich-text runs. Older workbooks use the default palette.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rich_text_palette: Option<Arc<[u32]>>,
    /// VBA project (`xl/vbaProject.bin`) carried through unchanged. GridCraft does not run
    /// macros; the blob is preserved so that saving a macro-enabled workbook never destroys the
    /// macros it arrived with. base64 in JSON. `None` = the workbook has no macros. Shared, so a
    /// copy of the workbook (every edit's undo step) doesn't copy it.
    #[serde(default, with = "crate::b64::opt")]
    pub vba_project: Option<Arc<Vec<u8>>>,
    /// Field separator of the CSV this workbook was read from, so saving it as CSV writes the same
    /// separator back (a `;` file stays a `;` file). `None` = not read from CSV: CSV saves use `,`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csv_delimiter: Option<u8>,
    /// GridCraft macros (typed command lists, not VBA), in the order the macro list shows them.
    /// The JSON format keeps them as this field; xlsx keeps them in hidden defined names.
    #[serde(default, skip_serializing_if = "crate::macros::Macros::is_empty", skip_deserializing)]
    pub macros: crate::macros::Macros,
    /// The `macros` entries of a JSON file as read, before the engine checks each one on its own
    /// and moves it into `macros`, so one damaged or newer macro doesn't stop the file opening.
    /// Never written.
    #[serde(rename = "macros", default, skip_serializing, deserialize_with = "crate::macros::entries")]
    pub macros_read: Vec<serde_json::Value>,
    /// Macros in a newer format than this build reads, as the file held them. They are never read,
    /// listed or run; a save writes them back unchanged, so the newer build gets them back whole.
    /// Shared between snapshots, as nothing changes them.
    #[serde(skip)]
    pub macros_unread: Arc<Vec<serde_json::Value>>,
    /// The language and fonts the document gives text of each script by default (an
    /// OpenDocument file's default cell style). Empty until a reader for a format that states
    /// them fills them.
    #[serde(default, skip_serializing_if = "TextDefaults::is_empty")]
    pub text_defaults: TextDefaults,
    /// Unmodelled file content kept for saving (package root and workbook level). Not in JSON.
    #[serde(skip)]
    pub preserved: Option<Arc<crate::preserved::Preserved>>,
    /// The folder the workbook was read from, which relative paths to linked workbooks in
    /// `preserved` are relative to. Saving into another folder rewrites them from there. Not in JSON.
    #[serde(skip)]
    pub source_dir: Option<std::path::PathBuf>,
    /// Linked workbooks' cached values, in `<externalReferences>` order (`[1]` is the first).
    /// Read from the file; the link parts themselves are kept for saving in `preserved`. Shared,
    /// as sheets are: edits and undo history clone the workbook, never this cache. Not in JSON,
    /// like the link parts: a workbook without them has no links, so a typed `[1]` is refused
    /// rather than saved into a file that has no link for it.
    #[serde(skip)]
    pub external_books: Arc<Vec<ExternalBook>>,
    /// The region whose formats this workbook is typed and shown in (Options › Region). A runtime
    /// setting of the application, not of the file: it is not saved, and the engine session sets
    /// it on every document it holds. en-US until then.
    #[serde(skip, default = "gridcraft_core::region::default_region")]
    pub region: &'static gridcraft_core::Region,
    /// The file this workbook reports as its own, which is what `CELL("filename")` returns.
    /// `None` = no file yet, which Excel reports as an empty string until the workbook has been
    /// saved once. Deliberately separate from `source_dir`: that one names the folder relative
    /// links are relative to and must keep naming it after a Save As into another folder, since
    /// the links in memory are still written for the old one. Not in JSON.
    #[serde(skip)]
    pub source_path: Option<std::path::PathBuf>,
}

impl Default for Workbook {
    fn default() -> Self {
        Workbook::new()
    }
}

/// The write-reservation of a file (XLSX `fileSharing`): who reserved it, whether it asks to open
/// read-only, and the hash of its password to modify, never the password.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteReservation {
    pub user_name: String,
    pub read_only_recommended: bool,
    pub password: Option<crate::PasswordHash>,
}

/// The active sheet index of a [`Workbook`].
///
/// Every other part of a workbook value is immutable once shared (the engine keeps versions as
/// `Arc<Workbook>` and tells unsaved changes by pointer). The active sheet is the exception: it
/// is the view state of the window showing the workbook, and several windows on one workbook
/// swap their own sheet into it whenever one of them becomes the one commands act on. Keeping it
/// in an atomic lets that swap happen through the shared `Arc` without cloning the workbook.
/// Copies (undo versions, a cloned workbook) take the value at the time of the copy.
#[derive(Default, Serialize, Deserialize)]
#[serde(from = "usize", into = "usize")]
pub struct ActiveSheet(AtomicUsize);

impl ActiveSheet {
    pub fn get(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
    pub fn set(&self, i: usize) {
        self.0.store(i, Ordering::Relaxed);
    }
}

impl From<usize> for ActiveSheet {
    fn from(i: usize) -> ActiveSheet {
        ActiveSheet(AtomicUsize::new(i))
    }
}

impl From<ActiveSheet> for usize {
    fn from(a: ActiveSheet) -> usize {
        a.get()
    }
}

impl Clone for ActiveSheet {
    fn clone(&self) -> ActiveSheet {
        ActiveSheet::from(self.get())
    }
}

impl PartialEq for ActiveSheet {
    fn eq(&self, other: &ActiveSheet) -> bool {
        self.get() == other.get()
    }
}

impl std::fmt::Debug for ActiveSheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.get().fmt(f)
    }
}

/// Where a reference is held, for [`Workbook::rewrite_references`].
#[derive(Clone, Copy, Debug)]
pub struct RefHost<'a> {
    /// The sheet holding it, or a defined name's scope (`None`: the workbook).
    pub sheet: Option<usize>,
    /// The name unqualified references in it are on: its sheet's (a sheet-level defined name's
    /// scope sheet, where they are read), or [`NAME_HOST`] for a workbook-level defined name
    /// (read on whichever sheet uses it).
    pub name: &'a str,
    /// A legacy-grid `.xls` defined name ([`DefinedName::legacy_grid`]): its relative parts are
    /// offsets from the cell that uses it, which a structural edit must leave in place.
    pub legacy_grid: bool,
}

/// [`RefHost::name`] for a workbook-level defined name: `[` and `]` can't be in a sheet's name, so
/// no sheet's references are taken for a name's.
pub const NAME_HOST: &str = "[]";

/// Formula text with `f` applied to its references; text that isn't a formula, or that `f`
/// doesn't change, stays as it is (a leading `=` is kept). Whether it changed.
fn rewrite_with<E>(t: &mut String, f: &dyn Fn(Expr) -> Expr, parse: fn(&str) -> Result<Expr, E>) -> bool {
    let body = t.trim_start_matches('=');
    let Ok(e) = parse(body) else { return false };
    let before = gridcraft_formula::print(&e);
    let after = gridcraft_formula::print(&f(e));
    if after == before {
        return false;
    }
    *t = if t.starts_with('=') { format!("={after}") } else { after };
    true
}

fn rewrite_text(t: &mut String, f: &dyn Fn(Expr) -> Expr) -> bool {
    rewrite_with(t, f, gridcraft_formula::parse)
}

/// Sheet-name budget in UTF-16 code units: [MS-XLS] §2.4.28 BoundSheet8 `stName` and its
/// `ShortXLUnicodeString.cch`; [MS-XLSB] §§2.4.316 and 2.5.169 (`XLWideString.cchCharacters`).
/// Use the same budget for XLSX ([MS-OI29500] §18.2.19 a).
pub const MAX_SHEET_NAME_UNITS: usize = 31;

/// Longest prefix of `name` that fits `units` UTF-16 code units without splitting a scalar.
pub fn sheet_name_prefix(name: &str, mut units: usize) -> &str {
    for (i, c) in name.char_indices() {
        let Some(remaining) = units.checked_sub(c.len_utf16()) else { return &name[..i] };
        units = remaining;
    }
    name
}

/// Whether a sheet name contains a character that cannot safely be written. BoundSheet8 and
/// BrtBundleSh forbid U+0000, U+0003 and `: \ / * ? [ ]`; the latter are also excluded by
/// ISO/IEC 29500-1 §18.17 (as applied by [MS-OI29500] §18.2.19 a). GridCraft additionally
/// rejects characters outside XML 1.0 §2.2 `Char` (Rust strings cannot hold surrogates), plus
/// TAB, LF and CR: XML normalizes line endings (§2.11) and attribute whitespace (§3.3.3).
pub fn forbidden_in_sheet_name(c: char) -> bool {
    unsafe_xml_sheet_char(c) || matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']')
}

fn unsafe_xml_sheet_char(c: char) -> bool {
    matches!(c, '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')
}

/// Why `name` can't be a sheet's name in any of the file formats, as one sentence, or `None`
/// when it can: it is blank or longer than [`MAX_SHEET_NAME_UNITS`] UTF-16 code units, holds a
/// character [`forbidden_in_sheet_name`] refuses, or begins or ends with an apostrophe (the
/// sheet-name grammar of ISO/IEC 29500-1 §18.17, which [MS-OI29500] §18.2.19 a applies to XLSX;
/// Microsoft's "Rename a worksheet"). Uniqueness and the reserved `History` depend on the
/// workbook and on who gives the name: [`Workbook::check_sheet_name`],
/// [`Workbook::check_read_sheet_name`]. The fold for uniqueness is ASCII only.
pub fn sheet_name_fault(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("A sheet name can't be blank.")
    } else if name.encode_utf16().count() > MAX_SHEET_NAME_UNITS {
        Some("A sheet name can't be longer than 31 characters. Some emoji and symbols count as 2.")
    } else if name.chars().any(unsafe_xml_sheet_char) {
        Some("A sheet name can't contain line breaks, tabs or other control characters.")
    } else if name.chars().any(forbidden_in_sheet_name) {
        Some("A sheet name can't contain any of these characters: : \\ / ? * [ ]")
    } else if name.starts_with('\'') || name.ends_with('\'') {
        Some("A sheet name can't begin or end with an apostrophe.")
    } else {
        None
    }
}

impl Workbook {
    /// Rewrites every reference the workbook holds with `f`, given where each is held, in one
    /// place: cell formulas (keeping their array and spill kind), defined names, conditional
    /// formats and data validation (written for their range's top-left cell, so they move as
    /// a cell formula there does), chart series (a chart's source block
    /// the edit breaks is dropped; one already broken is kept), sparklines, PivotTable sources
    /// and consolidation ranges (not one that is a table's name alone, which reads the table
    /// first) and form controls'
    /// linked cells. The engine's reference-moving edits (renaming sheets and names, deleting sheets,
    /// renaming tables, inserting and deleting lines and cells, cut-moves) go through it. Not
    /// visited: table calculated-column and totals formulas, a PivotChart's link to its
    /// PivotTable, a slicer's table, and Python cells' `xl()` references (the engine rewrites
    /// the last itself, and a PivotChart's link on a sheet rename). A legacy array's own range is the
    /// caller's to move. Internal
    /// hyperlinks keep the place they name as typed, as Excel's do. A sheet nothing changes on
    /// stays shared.
    pub fn rewrite_references(&mut self, f: &dyn Fn(RefHost<'_>, Expr) -> Expr) {
        let sheet_names: Vec<String> = self.sheets.iter().map(|s| s.name.clone()).collect();
        for n in &mut self.names {
            let name = n.scope.and_then(|i| sheet_names.get(i)).map_or(NAME_HOST, String::as_str);
            let host = RefHost { sheet: n.scope, name, legacy_grid: n.legacy_grid };
            rewrite_with(&mut n.formula, &|e| f(host, e), gridcraft_formula::parse_name);
        }
        // A series name is read by the chart as a reference when it starts with `=`, names a
        // sheet (`!`) or is a defined name its sheet sees; anything else (a word, a table's
        // name, `Q1`) is a label and is left as written.
        let names: Vec<(String, Option<usize>)> = self.names.iter().map(|n| (n.name.to_lowercase(), n.scope)).collect();
        // A PivotTable source that is a table's name alone reads the table before any defined
        // name of that name (`pivot::resolve_source`), so a name's edit doesn't reach it.
        let tables: Vec<String> = self.sheets.iter().flat_map(|s| s.tables.iter().map(|t| t.name.to_lowercase())).collect();
        let table_source = |t: &str| tables.contains(&t.trim().trim_start_matches('=').trim().to_lowercase());
        let label = |t: &str, si: usize| {
            let t = t.trim();
            let defined = || names.iter().any(|(n, scope)| scope.is_none_or(|s| s == si) && *n == t.to_lowercase());
            !t.starts_with('=') && !t.contains('!') && !defined()
        };
        for (si, shared) in self.sheets.iter_mut().enumerate() {
            // Worked out on the shared sheet; a list is copied only when something in it
            // changes, and a sheet nothing changes on stays shared with undo snapshots.
            let sh: &Sheet = shared;
            let host = RefHost { sheet: Some(si), name: &sh.name, legacy_grid: false };
            let f = |e: Expr| f(host, e);
            let changes = |t: &str| rewrite_with(&mut t.to_string(), &f, gridcraft_formula::parse);
            let cells: Vec<(gridcraft_core::CellRef, Formula)> = sh
                .cells
                .iter()
                .filter_map(|(c, cell)| {
                    // Trees are compared, not printed text: a formula the edit leaves alone keeps
                    // its stored text, even text that isn't canonical, and isn't printed.
                    let old = cell.formula.as_ref()?;
                    let new = old.with_expr(|e| Some(f(e.clone())).filter(|n| n != e))??;
                    let mut rewritten = old.rewritten(new);
                    rewritten.array = old.array;
                    Some((c, rewritten))
                })
                .collect();
            let cond_formats = sh.cond_formats.iter().any(|cf| cf.rule.formulas().into_iter().any(|t| changes(t))).then(|| {
                let mut v = sh.cond_formats.clone();
                v.iter_mut().flat_map(|cf| cf.rule.formulas_mut()).for_each(|t| {
                    rewrite_text(t, &f);
                });
                v
            });
            let validations = sh.validations.iter().any(|dv| dv.formulas().into_iter().any(|t| changes(t))).then(|| {
                let mut v = sh.validations.clone();
                v.iter_mut().flat_map(|dv| dv.formulas_mut()).for_each(|t| {
                    rewrite_text(t, &f);
                });
                v
            });
            // A chart's source block that no longer exists is dropped.
            // (Read from the tree: a sheet may be named `#REF!`.)
            let dead = |src: Option<&str>| {
                src.and_then(|s| gridcraft_formula::parse(s.trim_start_matches('=')).ok()).is_some_and(|e| {
                    let mut hit = false;
                    e.walk(&mut |x| hit |= matches!(x, Expr::Error(gridcraft_core::CellError::Ref)));
                    hit
                })
            };
            let charts = sh
                .charts
                .iter()
                .any(|ch| {
                    ch.source.as_deref().is_some_and(changes)
                        || ch.series.iter().any(|se| {
                            changes(&se.values)
                                || [&se.categories, &se.bubble_sizes].into_iter().flatten().any(|t| changes(t))
                                || se.name.as_deref().is_some_and(|t| !label(t, si) && changes(t))
                        })
                })
                .then(|| {
                    let mut v = sh.charts.clone();
                    for ch in &mut v {
                        for se in &mut ch.series {
                            rewrite_text(&mut se.values, &f);
                            for t in [&mut se.categories, &mut se.bubble_sizes].into_iter().flatten() {
                                rewrite_text(t, &f);
                            }
                            if let Some(t) = se.name.as_mut().filter(|t| !label(t, si)) {
                                rewrite_text(t, &f);
                            }
                        }
                        // A source this edit breaks is dropped; one already broken before it
                        // (from a file, or an earlier edit) is kept as it was.
                        let was_dead = dead(ch.source.as_deref());
                        if let Some(src) = &mut ch.source {
                            rewrite_text(src, &f);
                        }
                        if !was_dead && dead(ch.source.as_deref()) {
                            ch.source = None;
                        }
                    }
                    v
                });
            let sparklines = sh.sparklines.iter().any(|sp| changes(&sp.source)).then(|| {
                let mut v = sh.sparklines.clone();
                v.iter_mut().for_each(|sp| {
                    rewrite_text(&mut sp.source, &f);
                });
                v
            });
            let pivots = sh
                .pivots
                .iter()
                .any(|pt| {
                    // A consolidation range is held like a worksheet source.
                    std::iter::once(pt.source.as_str())
                        .chain(pt.consolidation_ranges().iter().map(|r| r.source.as_str()))
                        .any(|t| !table_source(t) && changes(t))
                })
                .then(|| {
                    let mut v = sh.pivots.clone();
                    for pt in &mut v {
                        if !table_source(&pt.source) {
                            rewrite_text(&mut pt.source, &f);
                        }
                        if let Some(crate::PivotCacheKind::Consolidation(c)) = pt.cached.as_mut().map(|c| &mut c.kind) {
                            for r in c.ranges.iter_mut().filter(|r| !table_source(&r.source)) {
                                rewrite_text(&mut r.source, &f);
                            }
                        }
                    }
                    v
                });
            // A form control's linked cell.
            let controls = sh.controls.iter().any(|c| c.link.as_deref().is_some_and(changes)).then(|| {
                let mut v = sh.controls.clone();
                v.iter_mut().flat_map(|c| c.link.as_mut()).for_each(|t| {
                    rewrite_text(t, &f);
                });
                v
            });
            if cells.is_empty()
                && cond_formats.is_none()
                && validations.is_none()
                && charts.is_none()
                && sparklines.is_none()
                && pivots.is_none()
                && controls.is_none()
            {
                continue;
            }
            let sh = Arc::make_mut(shared);
            for (c, formula) in cells {
                if let Some(cell) = sh.cells.get_mut(c) {
                    cell.formula = Some(Arc::new(formula));
                }
            }
            if let Some(v) = cond_formats {
                sh.cond_formats = v;
            }
            if let Some(v) = validations {
                sh.validations = v;
            }
            if let Some(v) = charts {
                sh.charts = v;
            }
            if let Some(v) = sparklines {
                sh.sparklines = v;
            }
            if let Some(v) = pivots {
                sh.pivots = v;
            }
            if let Some(v) = controls {
                sh.controls = v;
            }
        }
    }

    /// A new workbook with one sheet, "Sheet1".
    pub fn new() -> Workbook {
        Workbook {
            sheets: vec![Arc::new(Sheet::new("Sheet1"))],
            names: vec![],
            styles: StyleTable::default(),
            theme: Theme::default(),
            date_system: DateSystem::D1900,
            calc: CalcSettings::default(),
            show_objects: ShowObjects::All,
            remove_personal_info: false,
            active_sheet: ActiveSheet::default(),
            view: WorkbookView::default(),
            props: DocProps::default(),
            protected_structure: false,
            structure_password: None,
            write_reservation: None,
            custom_lists: vec![],
            cell_styles: vec![],
            xlsx_width_font: None,
            xlsx_empty_general_declaration: false,
            phonetics: vec![],
            rich_texts: crate::rich::RichTexts::default(),
            rich_text_palette: None,
            vba_project: None,
            csv_delimiter: None,
            macros: crate::macros::Macros::default(),
            macros_read: vec![],
            macros_unread: Arc::default(),
            text_defaults: TextDefaults::default(),
            preserved: None,
            source_dir: None,
            external_books: Arc::default(),
            region: gridcraft_core::region::default_region(),
            source_path: None,
        }
    }

    /// The palette against which a run's stored indexed ink is resolved.
    pub fn run_palette(&self) -> &[u32] {
        self.rich_text_palette.as_deref().unwrap_or(&gridcraft_core::color::INDEXED)
    }
    pub fn sheet(&self, i: usize) -> Option<&Sheet> {
        self.sheets.get(i).map(|s| s.as_ref())
    }
    pub fn sheet_mut(&mut self, i: usize) -> Option<&mut Sheet> {
        self.sheets.get_mut(i).map(Arc::make_mut)
    }
    pub fn sheet_index(&self, name: &str) -> Option<usize> {
        self.sheets.iter().position(|s| s.name.eq_ignore_ascii_case(name))
    }
    /// The index of the sheet the workbook's window shows (the file's active tab).
    pub fn active_sheet(&self) -> usize {
        self.active_sheet.get()
    }
    /// Changes the active sheet in place, also through a shared `Arc<Workbook>`: it is view state,
    /// so switching sheets or windows neither copies the workbook nor makes it a new version.
    pub fn set_active_sheet(&self, i: usize) {
        self.active_sheet.set(i);
    }
    pub fn active(&self) -> Option<&Sheet> {
        self.sheet(self.active_sheet())
    }
    /// The runs `cell` shows: its rich text while it holds a text value with the runs' text and
    /// no formula or Python code; `None` for plain text and every other cell.
    pub fn cell_runs(&self, cell: &crate::Cell) -> Option<&crate::rich::RichText> {
        if cell.rich.is_none() || cell.formula.is_some() || cell.py.is_some() {
            return None;
        }
        let Value::Text(text) = &cell.value else { return None };
        self.rich_texts.get(cell.rich).filter(|rich| rich.text_matches(text))
    }
    /// A fresh sheet name `SheetN` no tab holds ([`Workbook::tab_name_taken`]).
    pub fn next_sheet_name(&self) -> String {
        (1..).map(|n| format!("Sheet{n}")).find(|n| !self.tab_name_taken(n, None)).unwrap_or_else(|| "Sheet".into())
    }
    /// Whether a tab holds `name` (ASCII case-insensitive), other than worksheet `except`: a
    /// worksheet, or a chart, dialog, macro or module sheet kept from the file
    /// ([`crate::Preserved::sheets`]). Kept tabs are absent from `sheets` but share their names
    /// (ISO/IEC 29500-1 §18.2.19, [MS-OI29500] §18.2.19 d), so every name GridCraft gives a new or
    /// renamed sheet is checked against both; the writer leaves out a kept tab whose name a
    /// worksheet took.
    pub fn tab_name_taken(&self, name: &str, except: Option<usize>) -> bool {
        self.sheet_index(name).is_some_and(|i| Some(i) != except)
            || self.preserved.as_deref().is_some_and(|p| p.sheets.iter().any(|s| s.name.eq_ignore_ascii_case(name)))
    }
    /// Validates a name a person gives a sheet (create, rename, a new sheet a command makes):
    /// [`sheet_name_fault`]'s rules, not `History` ("a reserved word Excel uses internally",
    /// Microsoft's "Rename a worksheet"), and no other tab's name, kept tabs included
    /// ([`Workbook::tab_name_taken`]).
    pub fn check_sheet_name(&self, name: &str, except: Option<usize>) -> Result<(), String> {
        self.sheet_name_rules(name, except, true)
    }
    /// [`Workbook::check_sheet_name`] for a name a file holds: the rules of the file formats
    /// ([`sheet_name_fault`]), which don't reserve `History`. Excel refuses that name when a
    /// person types it; a sheet a file stores under it opens with its name as stored.
    pub fn check_read_sheet_name(&self, name: &str, except: Option<usize>) -> Result<(), String> {
        self.sheet_name_rules(name, except, false)
    }
    fn sheet_name_rules(&self, name: &str, except: Option<usize>, reserve_history: bool) -> Result<(), String> {
        if let Some(fault) = sheet_name_fault(name) {
            return Err(fault.into());
        }
        if reserve_history && name.eq_ignore_ascii_case("History") {
            return Err("\"History\" is a reserved name.".into());
        }
        if self.tab_name_taken(name, except) {
            return Err("That name is already taken. Try a different one.".into());
        }
        Ok(())
    }
    /// Finds a defined name visible from `sheet`: sheet scope first, then workbook scope.
    pub fn name(&self, name: &str, sheet: usize) -> Option<&DefinedName> {
        self.names
            .iter()
            .find(|n| n.scope == Some(sheet) && n.name.eq_ignore_ascii_case(name))
            .or_else(|| self.names.iter().find(|n| n.scope.is_none() && n.name.eq_ignore_ascii_case(name)))
    }
    /// Finds the defined name of exactly scope `scope` (`None`: workbook scope), as `Data!rData`
    /// names the one of sheet `Data` only.
    pub fn name_in_scope(&self, name: &str, scope: Option<usize>) -> Option<&DefinedName> {
        self.names.iter().find(|n| n.scope == scope && n.name.eq_ignore_ascii_case(name))
    }
    /// Spells calls of LAMBDA names the way the names are defined (`Double(4)`, where the
    /// parser gives `DOUBLE(4)`: it upper-cases function names, as built-in ones are shown).
    pub fn name_call_case(&self, e: Expr, sheet: usize) -> Expr {
        spell_calls(e, &self.lambda_names(), &self.names, Some(sheet))
    }
    /// [`Workbook::name_call_case`] for every cell formula and defined name (after reading a
    /// file).
    pub fn apply_name_call_case(&mut self) {
        let lambdas = self.lambda_names();
        if lambdas.is_empty() {
            return;
        }
        for (si, sheet) in self.sheets.iter_mut().enumerate() {
            // Call spelling depends on the sheet scope, not on a follower's reference shift.
            let mut shared = HashMap::new();
            let fixed: Vec<_> = sheet
                .cells
                .iter()
                .filter_map(|(c, cell)| {
                    let f = cell.formula.as_ref()?;
                    if f.is_shared()
                        && let Some((base, _, _)) = f.expr_shifted()
                    {
                        let new_base = shared.entry(Arc::as_ptr(base)).or_insert_with(|| {
                            let rewritten = spell_calls(base.as_ref().clone(), &lambdas, &self.names, Some(si));
                            (rewritten != **base).then(|| Arc::new(rewritten))
                        });
                        return Some((c, f.with_shared_base(Arc::clone(new_base.as_ref()?))?));
                    }
                    f.with_expr(|e| {
                        let rewritten = spell_calls(e.clone(), &lambdas, &self.names, Some(si));
                        (rewritten != *e).then(|| (c, f.rewritten(rewritten).with_array(f.array)))
                    })?
                })
                .collect();
            if fixed.is_empty() {
                continue;
            }
            let sheet = Arc::make_mut(sheet);
            for (c, f) in fixed {
                if let Some(cell) = sheet.cells.get_mut(c) {
                    cell.formula = Some(Arc::new(f));
                }
            }
        }
        let fixed: Vec<_> = self
            .names
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                let e = gridcraft_formula::parse_name(&n.formula).ok()?;
                let ne = spell_calls(e.clone(), &lambdas, &self.names, n.scope);
                (ne != e).then(|| (i, gridcraft_formula::print(&ne)))
            })
            .collect();
        for (i, text) in fixed {
            self.names[i].formula = text;
        }
    }
    /// Names of the defined names holding a LAMBDA (callable like functions), as they are spelled.
    pub(crate) fn lambda_names(&self) -> Vec<String> {
        self.names.iter().filter(|n| starts_with_lambda(n.formula.trim_start_matches('=').trim_start())).map(|n| n.name.clone()).collect()
    }
    /// Table by name across sheets: (sheet index, table index).
    pub fn table(&self, name: &str) -> Option<(usize, usize)> {
        for (si, s) in self.sheets.iter().enumerate() {
            if let Some(ti) = s.tables.iter().position(|t| t.name.eq_ignore_ascii_case(name)) {
                return Some((si, ti));
            }
        }
        None
    }
    /// Whether a table can't take `name` because the one namespace tables share with defined names
    /// (ECMA-376 Part 1 §18.5.1.2) already holds it: another table than `except` (the table being
    /// renamed), a defined name of any scope, including the names of kept chart, dialog and macro
    /// sheets, an imported slicer cache's name (written as a workbook name, `#N/A`, when the file
    /// had no marker for it), or a name the file format reserves ([`reserved_name`]). Names are
    /// the same regardless of case in any script ([`gridcraft_formula::same_name`]), as the XLSX
    /// save's repair of colliding table names compares them. Allocates nothing: it runs on what
    /// the user types.
    pub fn table_name_taken(&self, name: &str, except: Option<(usize, usize)>) -> bool {
        let same = |other: &str| gridcraft_formula::same_name(other, name);
        let tables = self.sheets.iter().enumerate().flat_map(|(si, s)| s.tables.iter().enumerate().map(move |(ti, t)| ((si, ti), t)));
        let mut kept_names = self.preserved.iter().flat_map(|p| &p.sheets).flat_map(|s| &s.names);
        reserved_name(name)
            || tables.filter(|(at, _)| Some(*at) != except).any(|(_, t)| same(&t.name))
            || self.names.iter().any(|n| same(&n.name))
            || kept_names.any(|n| same(&n.name))
            || self.sheets.iter().flat_map(|s| &s.slicers).any(|sl| !sl.imported_cache.name.is_empty() && same(&sl.imported_cache.name))
    }
    /// The name Insert Table gives a new table: the first of `Table1`, `Table2`… that
    /// [`Self::table_name_taken`] leaves free.
    pub fn next_table_name(&self) -> String {
        next_table_name_with(&mut 1, |name| self.table_name_taken(name, None))
    }
    /// Renames a table using the original workbook to resolve references. Callers with an
    /// existing original snapshot can apply [`crate::table_refs::TableRename`] directly.
    pub fn rename_table(&mut self, si: usize, ti: usize, name: &str) {
        let original = self.clone();
        if let Some(rename) = crate::table_refs::TableRename::new(&original, (si, ti), name) {
            rename.apply(self);
        }
    }

    /// Points sheet `si`'s own references to table `old` at table `new`, as a sheet copy does for
    /// each table it copies (`si` the copy, `old` the original table and `new` its copy). That
    /// retargets cells, formatting and validation rules, chart series, and the supplied copy-local
    /// names. Table slicers also follow the copy. Bare table names are left alone.
    pub fn retarget_table_on_sheet(&mut self, si: usize, old: &str, new: &str, copied_names: &mut [DefinedName]) {
        if si >= self.sheets.len() {
            return;
        }
        let rename = TableRename { wb: None, old, new };
        for name in copied_names {
            if let Some(formula) = rename.text(&name.formula, si) {
                name.formula = formula;
            }
        }
        let columns: Vec<(usize, usize, Option<String>, Option<String>)> = self.sheets[si]
            .tables
            .iter()
            .enumerate()
            .flat_map(|(ti, t)| t.columns.iter().enumerate().map(move |(ci, c)| (ti, ci, c)))
            .filter_map(|(ti, ci, c)| {
                let formula = c.formula.as_deref().and_then(|f| rename.text(f, si));
                let label = c.totals_label.as_deref().filter(|_| c.totals == crate::TotalsFn::Custom).and_then(|f| rename.text(f, si));
                (formula.is_some() || label.is_some()).then_some((ti, ci, formula, label))
            })
            .collect();
        let cells = rename.cells(&self.sheets[si], si);
        rename.features(Arc::make_mut(&mut self.sheets[si]), si);
        self.set_formulas(si, cells);
        let names_old = |s: &crate::Slicer| matches!(&s.source, crate::SlicerSource::Table { table, .. } if table.eq_ignore_ascii_case(old));
        if columns.is_empty() && !self.sheets[si].slicers.iter().any(names_old) {
            return;
        }
        let sheet = Arc::make_mut(&mut self.sheets[si]);
        for (ti, ci, formula, label) in columns {
            let c = &mut sheet.tables[ti].columns[ci];
            if formula.is_some() {
                c.formula = formula;
            }
            if label.is_some() {
                c.totals_label = label;
            }
        }
        for sl in sheet.slicers.iter_mut() {
            if let crate::SlicerSource::Table { table, .. } = &mut sl.source
                && table.eq_ignore_ascii_case(old)
            {
                *table = new.to_string();
            }
        }
    }

    /// Puts rewritten formulas in sheet `i`'s cells.
    fn set_formulas(&mut self, i: usize, rewritten: Vec<(CellRef, Formula)>) {
        if rewritten.is_empty() {
            return;
        }
        let sheet = Arc::make_mut(&mut self.sheets[i]);
        for (c, f) in rewritten {
            if let Some(cell) = sheet.cells.get_mut(c) {
                cell.formula = Some(Arc::new(f));
            }
        }
    }

    /// Rebuilds the cached layout of every equation whose source changed (or was never laid
    /// out, as after loading a file). One call lays out at most [`MAX_EQUATION_LAYOUT_BYTES`] of
    /// source: one equation can take a tenth of a second to lay out, so a file with thousands of
    /// them would otherwise hold the app for minutes. Equations past the budget get an error
    /// instead (they show their source; editing one lays it out).
    pub fn refresh_equations(&mut self) {
        let stale = |s: &crate::Shape| s.kind == crate::ShapeKind::Equation && s.math.get(&s.text).is_none();
        let mut budget = MAX_EQUATION_LAYOUT_BYTES;
        // Only sheets with a stale equation are copied (sheets are shared with undo snapshots).
        for sh in self.sheets.iter_mut().filter(|sh| sh.shapes.iter().any(stale)) {
            for s in Arc::make_mut(sh).shapes.iter_mut().filter(|s| stale(s)) {
                // A source over the length cap never gets here: the cache answers for it without
                // a lookup. An empty source still costs a call.
                let cost = s.text.len().max(1);
                if cost > budget {
                    s.math.refuse(&s.text, EQUATION_BUDGET_MESSAGE);
                    continue;
                }
                budget -= cost;
                s.math.refresh(&s.text);
            }
        }
    }

    /// A free id for a new chart, picture, shape, table, slicer or form control: one more than the largest in
    /// use, or, when that is `u32::MAX` (a file can carry any id), the lowest free one.
    pub fn next_object_id(&self) -> u32 {
        self.free_object_ids(1).first().copied().unwrap_or(u32::MAX)
    }

    /// `count` distinct ids no object in the workbook uses, sorted: the ones above the largest id
    /// in use while they last, then the lowest free ones. Fewer come back only when the id space
    /// is exhausted.
    pub fn free_object_ids(&self, count: usize) -> Vec<u32> {
        let mut used: Vec<u32> = self
            .sheets
            .iter()
            .flat_map(|s| {
                s.charts
                    .iter()
                    .map(|o| o.id)
                    .chain(s.images.iter().map(|o| o.id))
                    .chain(s.shapes.iter().map(|o| o.id))
                    .chain(s.tables.iter().map(|o| o.id))
                    .chain(s.slicers.iter().map(|o| o.id))
                    .chain(s.opaque_drawings.iter().map(|o| o.id))
                    // Members too: an id a group still lists (its object deleted) isn't handed out again.
                    .chain(s.groups.iter().flat_map(|g| {
                        std::iter::once(g.id).chain(g.members.iter().map(|r| {
                            let (crate::DrawingRef::Chart(id)
                            | crate::DrawingRef::Image(id)
                            | crate::DrawingRef::Shape(id)
                            | crate::DrawingRef::Slicer(id)
                            | crate::DrawingRef::Opaque(id)
                            | crate::DrawingRef::Group(id)) = *r;
                            id
                        }))
                    }))
                    .chain(s.controls.iter().map(|o| o.id))
                    // And the objects kept hyperlinks belong to: a link read from the file stays
                    // with its object (deleted, undo brings both back), never a new one.
                    .chain(s.preserved.iter().flat_map(|p| p.object_links.iter().flat_map(|l| l.links.iter())).map(|l| {
                        let (crate::DrawingRef::Chart(id)
                        | crate::DrawingRef::Image(id)
                        | crate::DrawingRef::Shape(id)
                        | crate::DrawingRef::Slicer(id)
                        | crate::DrawingRef::Opaque(id)
                        | crate::DrawingRef::Group(id)) = l.object;
                        id
                    }))
                    // Kept chart parts and drawing companions must not follow a replacement,
                    // even when its content is identical to the object that was deleted.
                    .chain(s.preserved.iter().flat_map(|p| p.charts.iter().map(|c| c.id).chain(p.drawing_companion_object_ids.iter().copied())))
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        let max = used.last().copied().unwrap_or(0);
        let mut out = Vec::with_capacity(count.min(1 << 16));
        let mut next = max.checked_add(1);
        while out.len() < count
            && let Some(id) = next
        {
            out.push(id);
            next = id.checked_add(1);
        }
        // Past the top: the gaps below the largest id, from 1 (0 is never an object's id).
        let mut taken = used.iter().copied().peekable();
        let mut id = 1u32;
        while out.len() < count && id < max {
            while taken.next_if(|&t| t < id).is_some() {}
            if taken.peek() == Some(&id) {
                taken.next();
            } else {
                out.push(id);
            }
            id += 1;
        }
        out.sort_unstable();
        out
    }
}

/// Allocates the first free `Table<n>` at or after `next`, advancing the cursor so batch
/// repair need not search occupied numbers again. `taken` receives the lowercase spelling.
pub fn next_table_name_with(next: &mut u64, mut taken: impl FnMut(&str) -> bool) -> String {
    use std::fmt::Write;

    let mut name = String::from("table");
    loop {
        name.truncate("table".len());
        let _ = write!(name, "{next}");
        *next += 1;
        if !taken(&name) {
            name[..1].make_ascii_uppercase();
            return name;
        }
    }
}

/// Whether the file format keeps `name` for itself, in any case: `_xlnm.` starts SpreadsheetML's
/// built-in names (ECMA-376 Part 1 §18.2.5: "End users shall not use this string for custom
/// names"), and `_xlchart.` the hidden names an Excel 2016 chart (histogram, waterfall…) reads its
/// data through, which the XLSX writer makes on save and the reader takes back as the charts'.
pub fn reserved_name(name: &str) -> bool {
    ["_xlnm.", "_xlchart."].iter().any(|p| name.get(..p.len()).is_some_and(|head| head.eq_ignore_ascii_case(p)))
}

/// Calls of the names in `lambdas` spelled as the names are.
fn spell_calls(e: Expr, lambdas: &[String], names: &[DefinedName], sheet: Option<usize>) -> Expr {
    if lambdas.is_empty() {
        return e;
    }
    e.map(&mut |x| match x {
        Expr::Call(n, args) => match lambda_call_spelling(&n, lambdas, names, sheet) {
            Some(l) => Expr::Call(l, args),
            None => Expr::Call(n, args),
        },
        other => other,
    })
}

/// The new spelling of a call of one of the workbook's LAMBDA names (`lambdas`, as they are
/// spelled), when it changes: `DOUBLE` → `Double`, and `_xludf.VSTACK` → `_xludf.VStack`, which
/// calls the name `VStack`, not the built-in. An unprefixed call of a built-in keeps the parser's
/// spelling: the built-in, not a same-named LAMBDA, is what it calls.
pub(crate) fn lambda_call_spelling(call: &str, lambdas: &[String], names: &[DefinedName], sheet: Option<usize>) -> Option<String> {
    match gridcraft_formula::user_defined_name(call) {
        Some(bare) => {
            let matching = |n: &&DefinedName| n.name.eq_ignore_ascii_case(bare);
            let found = sheet
                .and_then(|s| names.iter().filter(matching).find(|n| n.scope == Some(s)))
                .or_else(|| names.iter().filter(matching).find(|n| n.scope.is_none()))?;
            (found.name != bare).then(|| format!("_xludf.{}", found.name))
        }
        None => lambdas
            .iter()
            .find(|l| l.eq_ignore_ascii_case(call))
            .filter(|l| l.as_str() != call && !gridcraft_functions::is_known_function(l) && gridcraft_formula::file_prefix(l).is_none())
            .cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A LET or LAMBDA kept qualified (`_xlfn.LET` under a variable `let`) still binds its
    /// names: renaming the free name `Sales` leaves its locals alone.
    #[test]
    fn table_token_rewrite_respects_qualified_binders() -> Result<(), Box<dyn std::error::Error>> {
        let text = "LET(let,0,lambda,0,_xlfn.LET(Sales,1,Sales+_xlfn.LAMBDA(Sales,Sales)(2))+Sales)";
        let mut e = gridcraft_formula::parse(text)?;
        assert_eq!(gridcraft_formula::print(&e), text);
        let rename = |n: &str, _: bool, _: &[String]| n.eq_ignore_ascii_case("Sales").then(|| Expr::Name("Orders".into()));
        assert!(rewrite_table_tokens(&mut e, &rename));
        assert_eq!(gridcraft_formula::print(&e), "LET(let,0,lambda,0,_xlfn.LET(Sales,1,Sales+_xlfn.LAMBDA(Sales,Sales)(2))+Orders)");
        Ok(())
    }

    #[test]
    fn name_call_case_keeps_rewritten_followers_shared() -> Result<(), Box<dyn std::error::Error>> {
        let mut wb = Workbook::new();
        wb.names.push(DefinedName {
            name: "VStack".into(),
            scope: Some(0),
            formula: "LAMBDA(x,x)".into(),
            comment: String::new(),
            hidden: false,
            uid: DefinitionUid::fresh(),
            legacy_grid: false,
        });
        let base = Arc::new(gridcraft_formula::parse("_xludf.VSTACK(A1)")?);
        let sheet = wb.sheet_mut(0).ok_or("missing sheet")?;
        let first = CellRef::new(0, 1);
        let follower = CellRef::new(1, 1);
        sheet.set_cell(first, crate::Cell::formula(Formula::from_shared(Arc::clone(&base), 0, 0)));
        sheet.set_cell(follower, crate::Cell::formula(Formula::from_shared(base, 1, 0)));
        wb.apply_name_call_case();
        let sheet = wb.sheet(0).ok_or("missing sheet")?;
        let formula_at = |c| sheet.cell(c).and_then(|cell| cell.formula.as_deref()).ok_or("missing formula");
        let f1 = formula_at(first)?;
        let f2 = formula_at(follower)?;
        assert!(f1.is_shared() && f2.is_shared());
        let (master, _, _) = f1.expr_shifted().ok_or("missing first template")?;
        let (second, dr, dc) = f2.expr_shifted().ok_or("missing follower template")?;
        assert!(Arc::ptr_eq(master, second));
        assert_eq!((dr, dc), (1, 0));
        assert_eq!(f1.text(), "_xludf.VStack(A1)");
        assert_eq!(f2.text(), "_xludf.VStack(A2)");
        Ok(())
    }

    /// Renaming a table rewrites a legacy array formula's text and keeps its array range.
    #[test]
    fn rename_table_keeps_the_array_range_of_a_formula_it_rewrites() {
        let mut wb = Workbook::new();
        let range = |a: &str| RangeRef::parse(a).unwrap_or_else(|| RangeRef::new(CellRef::new(0, 0), CellRef::new(0, 0)));
        let at = CellRef::new(0, 2);
        if let Some(sh) = wb.sheet_mut(0) {
            let col = |n: &str| crate::TableColumn {
                name: n.into(),
                totals: crate::TotalsFn::None,
                totals_label: None,
                formula: None,
                unique_name: None,
                xml: None,
            };
            sh.tables.push(crate::Table {
                id: 1,
                name: "Items".into(),
                xlsx_name: None,
                range: range("A1:A3"),
                header_row: true,
                totals_row: false,
                columns: vec![col("V")],
                style: String::new(),
                banded_rows: false,
                banded_cols: false,
                first_col: false,
                last_col: false,
                filter_button: true,
                filter: vec![],
                table_type: None,
                connection_id: None,
                uid: Default::default(),
            });
            sh.set_cell(at, crate::Cell::formula(Formula::new("TRANSPOSE(Items[V])").with_array(Some(range("C1:D1")))));
        }
        // Table slicers on any sheet follow the rename; one naming another table doesn't.
        let slicer = |table: &str| crate::Slicer {
            id: 0,
            source: crate::SlicerSource::Table { table: table.into(), column: "V".into(), selected: Some(vec!["1".into()]) },
            caption: String::new(),
            anchor: crate::Anchor::default(),
            columns: 1,
            name: String::new(),
            style: String::new(),
            row_height: None,
            imported_cache: Default::default(),
        };
        let mut other = crate::Sheet::new("Other");
        other.slicers = vec![slicer("ITEMS"), slicer("Elsewhere")];
        wb.sheets.push(Arc::new(other));
        wb.rename_table(0, 0, "Renamed");
        let f = wb.sheet(0).and_then(|sh| sh.cell(at)).and_then(|c| c.formula.clone());
        assert_eq!(f.as_deref().map(Formula::text).as_deref(), Some("TRANSPOSE(Renamed[V])"));
        assert_eq!(f.and_then(|f| f.array), Some(range("C1:D1")));
        let tables: Vec<&str> = wb.sheets[1]
            .slicers
            .iter()
            .filter_map(|s| match &s.source {
                crate::SlicerSource::Table { table, .. } => Some(table.as_str()),
                crate::SlicerSource::Pivot { .. } => None,
            })
            .collect();
        assert_eq!(tables, ["Renamed", "Elsewhere"]);
    }

    #[test]
    fn phonetics_are_additive_in_json() -> Result<(), Box<dyn std::error::Error>> {
        let mut wb = Workbook::new();
        assert!(wb.phonetics.is_empty(), "new workbooks have no phonetic data");
        wb.phonetics.push(PhoneticString {
            text: "東".into(),
            runs: vec![PhoneticRun { start: 0, end: 1, text: "ヒガシ".into() }],
            props: Some(PhoneticProps { font_id: 3, kind: Some("Hiragana".into()), alignment: None }),
        });
        let json = serde_json::to_string(&wb)?;
        assert_eq!(serde_json::from_str::<Workbook>(&json)?.phonetics, wb.phonetics);
        // JSON written before the field existed still loads.
        let mut value: serde_json::Value = serde_json::from_str(&json)?;
        value.as_object_mut().ok_or("none")?.remove("phonetics");
        assert!(serde_json::from_value::<Workbook>(value)?.phonetics.is_empty());
        Ok(())
    }

    /// A rewrite copies only the sheets it changes: the others stay shared (with undo snapshots).
    #[test]
    fn rewrite_references_leaves_untouched_sheets_shared() -> Result<(), Box<dyn std::error::Error>> {
        let mut wb = Workbook::new();
        let mut other = Sheet::new("Other");
        other.set_cell(gridcraft_core::CellRef::new(0, 0), crate::Cell::formula(Formula::new("Sheet1!A1+1")));
        wb.sheets.push(Arc::new(other));
        let mut third = Sheet::new("Third");
        third.set_cell(gridcraft_core::CellRef::new(0, 0), crate::Cell::formula(Formula::new("A1+1")));
        // A rule that doesn't name the sheet leaves its sheet shared; one that does is rewritten.
        third.validations.push(crate::Validation { f1: "=A1>0".into(), ..Default::default() });
        wb.sheets.push(Arc::new(third));
        let mut fourth = Sheet::new("Fourth");
        fourth.validations.push(crate::Validation { f1: "=Sheet1!A1>0".into(), ..Default::default() });
        wb.sheets.push(Arc::new(fourth));
        let snapshot = wb.clone();
        wb.rewrite_references(&|_, e| gridcraft_formula::adjust::rename_sheet(e, "Sheet1", "Data"));
        let shared = |i: usize| -> Result<bool, Box<dyn std::error::Error>> {
            Ok(Arc::ptr_eq(wb.sheets.get(i).ok_or("sheet")?, snapshot.sheets.get(i).ok_or("sheet")?))
        };
        assert!(shared(0)?, "nothing on Sheet1 names it");
        assert!(!shared(1)?, "Other's formula names Sheet1");
        assert!(shared(2)?, "Third's formula and rule are unqualified");
        assert!(!shared(3)?, "Fourth's rule names Sheet1");
        assert_eq!(wb.sheets.get(3).and_then(|s| s.validations.first()).map(|v| v.f1.as_str()), Some("=Data!A1>0"));
        let f = wb.sheets.get(1).and_then(|s| s.cell(gridcraft_core::CellRef::new(0, 0))).and_then(|c| c.formula.clone()).ok_or("formula")?;
        assert_eq!(f.text(), "Data!A1+1");
        Ok(())
    }

    #[test]
    fn text_defaults_round_trip_in_json_and_are_skipped_when_empty() -> Result<(), Box<dyn std::error::Error>> {
        let mut wb = Workbook::new();
        assert!(wb.text_defaults.is_empty(), "new workbooks state no text defaults");
        // A workbook without them serialises exactly as before the field existed.
        let json = serde_json::to_string(&wb)?;
        let value: serde_json::Value = serde_json::from_str(&json)?;
        assert!(value.get("text_defaults").is_none(), "empty text defaults are not written");
        // JSON written before the field existed still loads, with empty defaults.
        assert!(serde_json::from_str::<Workbook>(&json)?.text_defaults.is_empty());

        wb.text_defaults = TextDefaults {
            western: ScriptDefault {
                language: Some("sr".into()),
                script: Some("Latn".into()),
                country: Some("RS".into()),
                rfc_language_tag: Some("sr-Latn-RS".into()),
                font: None,
            },
            asian: ScriptDefault {
                language: Some("ja".into()),
                country: Some("JP".into()),
                font: Some("Noto Sans CJK JP".into()),
                ..Default::default()
            },
            complex: ScriptDefault { font: Some("Noto Naskh Arabic".into()), ..Default::default() },
        };
        assert!(!wb.text_defaults.is_empty());
        let json = serde_json::to_string(&wb)?;
        assert_eq!(serde_json::from_str::<Workbook>(&json)?.text_defaults, wb.text_defaults);
        // Unstated parts stay out of the JSON.
        let value: serde_json::Value = serde_json::from_str(&json)?;
        let td = value.get("text_defaults").ok_or("text_defaults written")?;
        assert!(td["western"].get("font").is_none());
        assert!(td["complex"].get("language").is_none());
        assert!(td["asian"].get("script").is_none() && td["asian"].get("rfc_language_tag").is_none());
        assert_eq!(td["western"]["script"], "Latn");
        assert_eq!(td["western"]["rfc_language_tag"], "sr-Latn-RS");
        // A script that states only a script code or only a language tag is not empty.
        assert!(!ScriptDefault { script: Some("Latn".into()), ..Default::default() }.is_empty());
        assert!(!ScriptDefault { rfc_language_tag: Some("ca-ES-valencia".into()), ..Default::default() }.is_empty());

        // Only one script stated: the others are skipped and load back empty.
        wb.text_defaults =
            TextDefaults { asian: ScriptDefault { font: Some("Noto Serif CJK SC".into()), ..Default::default() }, ..Default::default() };
        let json = serde_json::to_string(&wb)?;
        let value: serde_json::Value = serde_json::from_str(&json)?;
        let td = value.get("text_defaults").ok_or("text_defaults written")?;
        assert!(td.get("western").is_none() && td.get("complex").is_none());
        assert_eq!(serde_json::from_str::<Workbook>(&json)?.text_defaults, wb.text_defaults);
        Ok(())
    }

    #[test]
    fn sheet_names() {
        let wb = Workbook::new();
        assert_eq!(wb.next_sheet_name(), "Sheet2");
        assert!(wb.check_sheet_name("sheet1", None).is_err());
        assert!(wb.check_sheet_name("sheet1", Some(0)).is_ok());
        assert!(wb.check_sheet_name("a/b", None).is_err());
        assert!(wb.check_sheet_name(&"x".repeat(32), None).is_err());
        assert!(wb.check_sheet_name("Budget 2026", None).is_ok());
    }

    /// A kept tab's name (a chart, dialog or macro sheet GridCraft keeps as read) is taken: a
    /// person can't give it to a worksheet, and a made-up name skips it. The worksheet being
    /// renamed keeps its own name.
    #[test]
    fn kept_tab_names_are_taken() {
        let mut wb = Workbook::new();
        wb.preserved = Some(Arc::new(crate::Preserved {
            sheets: vec![crate::PreservedSheet { name: "Sheet2".into(), kind: crate::PreservedSheetKind::Chart, ..Default::default() }],
            ..Default::default()
        }));
        assert_eq!(wb.next_sheet_name(), "Sheet3");
        assert!(wb.tab_name_taken("SHEET2", None) && wb.tab_name_taken("sheet1", None));
        assert!(!wb.tab_name_taken("Sheet1", Some(0)) && !wb.tab_name_taken("Sheet3", None));
        assert_eq!(wb.check_sheet_name("sheet2", Some(0)), Err("That name is already taken. Try a different one.".into()));
        assert!(wb.check_sheet_name("Sheet1", Some(0)).is_ok());
    }

    /// One rule for every path: what the formats forbid is refused both for a typed name and
    /// for a stored one; only `History` differs, reserved when a person names a sheet.
    #[test]
    fn the_sheet_name_rule_covers_what_the_formats_forbid() {
        let wb = Workbook::new();
        let long = "x".repeat(32);
        for bad in ["", long.as_str(), "a\0b", "a\u{3}b", "a:b", "a\\b", "a/b", "a?b", "a*b", "a[b", "a]b", "'a", "a'"] {
            let fault = sheet_name_fault(bad);
            assert!(fault.is_some(), "{bad:?}");
            assert_eq!(wb.check_sheet_name(bad, None).err().as_deref(), fault, "{bad:?}");
            assert_eq!(wb.check_read_sheet_name(bad, None).err().as_deref(), fault, "{bad:?}");
        }
        for good in ["x".repeat(31).as_str(), " ", "it's", "Ä"] {
            assert_eq!(sheet_name_fault(good), None, "{good:?}");
        }
        for c in ('\0'..='\u{1f}').chain(['\u{fffe}', '\u{ffff}']) {
            assert!(forbidden_in_sheet_name(c), "{c:?}");
            assert!(sheet_name_fault(&format!("a{c}b")).is_some(), "{c:?}");
        }
        assert!(!forbidden_in_sheet_name('\''));
        assert!(wb.check_sheet_name("history", None).is_err());
        assert!(wb.check_read_sheet_name("History", None).is_ok());
        assert!(wb.check_read_sheet_name("SHEET1", None).is_err());
    }

    #[test]
    fn object_ids_never_overflow_or_repeat() {
        let mut wb = Workbook::new();
        let image = |id| crate::Image { id, anchor: Default::default(), data: Default::default(), mime: String::new(), alt: String::new() };
        assert_eq!(wb.next_object_id(), 1);
        if let Some(sh) = wb.sheet_mut(0) {
            sh.images.push(image(7));
        }
        assert_eq!(wb.next_object_id(), 8);
        if let Some(sh) = wb.sheet_mut(0) {
            sh.controls.push(crate::FormControl { id: 12, ..Default::default() });
        }
        assert_eq!(wb.next_object_id(), 13, "form controls take ids from the same sequence");
        if let Some(sh) = wb.sheet_mut(0) {
            sh.images.push(image(u32::MAX));
        }
        // An id read from a file at the maximum: the lowest free id, not the maximum again.
        assert_eq!(wb.next_object_id(), 1);
        if let Some(sh) = wb.sheet_mut(0) {
            sh.images.push(image(1));
            sh.images.push(image(3));
        }
        assert_eq!(wb.next_object_id(), 2);
        assert_eq!(wb.free_object_ids(4), vec![2, 4, 5, 6], "the gaps, skipping 1, 3 and 7");
        let mut wb = Workbook::new();
        if let Some(sh) = wb.sheet_mut(0) {
            sh.images.push(image(u32::MAX - 1));
        }
        assert_eq!(wb.free_object_ids(3), vec![1, 2, u32::MAX], "the top first, then from 1");
    }

    /// A form control's id is in use like any object's: the free ids skip it, also when it is the
    /// largest id a file could carry.
    #[test]
    fn free_object_ids_skip_a_form_controls_id() {
        let mut wb = Workbook::new();
        if let Some(sh) = wb.sheet_mut(0) {
            sh.controls.push(crate::FormControl { id: 3, ..Default::default() });
            sh.controls.push(crate::FormControl { id: u32::MAX, ..Default::default() });
        }
        assert_eq!(wb.free_object_ids(4), vec![1, 2, 4, 5], "3 and the largest id are taken");
        assert_eq!(wb.next_object_id(), 1);
    }

    #[test]
    fn free_object_ids_skip_deleted_drawing_companion_objects() -> Result<(), &'static str> {
        let mut wb = Workbook::new();
        wb.sheet_mut(0).ok_or("missing sheet")?.preserved =
            Some(std::sync::Arc::new(crate::Preserved { drawing_companion_object_ids: vec![2, u32::MAX], ..Default::default() }));
        assert_eq!(wb.free_object_ids(3), vec![1, 3, 4]);
        Ok(())
    }

    /// A file can use the largest id and the one below it: nothing is free above them, so the free
    /// ids are the lowest unused ones from 1 (0 is never an object's id), and a large request is
    /// served in time linear in the count and the ids in use.
    #[test]
    fn free_object_ids_come_from_below_when_nothing_is_free_above() {
        let mut wb = Workbook::new();
        let image = |id| crate::Image { id, anchor: Default::default(), data: Default::default(), mime: String::new(), alt: String::new() };
        if let Some(sh) = wb.sheet_mut(0) {
            sh.images.push(image(u32::MAX));
            sh.images.push(image(u32::MAX - 1));
            sh.images.push(image(0));
        }
        assert_eq!(wb.free_object_ids(3), vec![1, 2, 3]);
        assert_eq!(wb.next_object_id(), 1);
        // The 100,000 lowest free ids: distinct, ascending, none of them in use.
        let many = wb.free_object_ids(100_000);
        assert_eq!(many.len(), 100_000);
        assert!(many.windows(2).all(|w| w[0] < w[1]), "ascending without repeats");
        assert!(!many.contains(&0) && !many.contains(&(u32::MAX - 1)) && !many.contains(&u32::MAX));
        assert_eq!(wb.free_object_ids(0), Vec::<u32>::new());
    }
}
