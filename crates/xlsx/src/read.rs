//! Reading the workbook part and everything hanging off it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gridcraft_core::{DateSystem, RangeRef};
use gridcraft_model::{
    CalcMode, CellPicture, DefinedName, PhoneticString, PreservedSheetKind, Sheet, ShowObjects, Style, StyleId, StyleTable, Visibility, Workbook,
    WorkbookView,
};

use crate::package::{Package, Rel};
use crate::styles::{StylesIn, read_styles};
use crate::xml::{self, El};
use crate::{IoError, ReadReport};

/// Formula text normally names a sheet by its decoded name. Some producers use the spelling
/// of `sheet@name` on disk; admit that only when no decoded name matches.
struct SheetQualifiers<'a> {
    logical: HashMap<String, &'a str>,
    raw: HashMap<String, &'a str>,
    /// The names repair gave (lower-cased): no sheet of the file has them. A reference naming one
    /// named no sheet when it was written, and stays unresolved.
    repaired: HashSet<String>,
    replaced: std::cell::Cell<bool>,
    /// A warning for each ambiguous sheet/span spelling.
    ambiguous: std::cell::RefCell<HashMap<String, String>>,
}

impl<'a> SheetQualifiers<'a> {
    fn new(raw: &[(usize, &str)], decoded: &[String], names: &[&'a str]) -> Self {
        let mut qualifiers = Self {
            logical: HashMap::with_capacity(names.len()),
            raw: HashMap::new(),
            repaired: HashSet::new(),
            replaced: Default::default(),
            ambiguous: Default::default(),
        };
        for ((&(_, raw), decoded), &name) in raw.iter().zip(decoded).zip(names) {
            qualifiers.logical.entry(decoded.to_ascii_lowercase()).or_insert(name);
            if raw != decoded {
                qualifiers.raw.entry(raw.to_ascii_lowercase()).or_insert(name);
            }
            if !name.eq_ignore_ascii_case(decoded) {
                qualifiers.repaired.insert(name.to_ascii_lowercase());
            }
        }
        qualifiers
    }

    fn resolve(&self, name: &str) -> Option<&'a str> {
        let key = name.to_ascii_lowercase();
        self.logical.get(&key).or_else(|| self.raw.get(&key)).copied()
    }

    /// Whether this spelling exists only because another sheet was repaired. Formula text can
    /// use raw ST_Xstring spellings; typed attributes such as worksheetSource@sheet cannot.
    fn repaired_only(&self, name: &str, formula: bool) -> bool {
        if self.repaired.is_empty() {
            return false;
        }
        let key = name.to_ascii_lowercase();
        self.repaired.contains(&key) && !self.logical.contains_key(&key) && !(formula && self.raw.contains_key(&key))
    }

    fn reject_repaired_formula(&self, name: &str) -> bool {
        let missing = self.repaired_only(name, true);
        if missing {
            self.replaced.set(true);
        }
        missing
    }

    fn rewrite(&self, e: gridcraft_formula::Expr) -> gridcraft_formula::Expr {
        use gridcraft_core::CellError;
        use gridcraft_formula::{Expr, SheetSel};
        e.map(&mut |node| match node {
            Expr::Ref(mut r) => {
                match &mut r.sheet {
                    SheetSel::Named(n) if !n.is_empty() && !n.starts_with('[') => {
                        if self.reject_repaired_formula(n) {
                            return Expr::Error(CellError::Ref);
                        }
                        self.rename(n)
                    }
                    SheetSel::Span(a, b) if !a.starts_with('[') => {
                        let full = format!("{a}:{b}");
                        let local = self.resolve(&full);
                        let ends = self.resolve(a).zip(self.resolve(b));
                        if let Some(local) = local {
                            if ends.is_some() {
                                // One warning per reference, as the first formula spells it.
                                self.ambiguous.borrow_mut().entry(full.to_ascii_lowercase()).or_insert_with(|| {
                                    let now = if local.eq_ignore_ascii_case(&full) { String::new() } else { format!(" (now \"{local}\")") };
                                    format!(
                                        "A formula refers to \"{full}\", which could mean the sheet named \"{full}\"{now} or the sheets from {a} to {b}. GridCraft replaced that reference with #REF!."
                                    )
                                });
                                return Expr::Error(gridcraft_core::CellError::Ref);
                            }
                            r.sheet = SheetSel::Named(local.to_owned());
                        } else if let Some((first, last)) = ends {
                            if !first.eq_ignore_ascii_case(a) {
                                first.clone_into(a);
                            }
                            if !last.eq_ignore_ascii_case(b) {
                                last.clone_into(b);
                            }
                        } else if self.reject_repaired_formula(a) || self.reject_repaired_formula(b) {
                            return Expr::Error(CellError::Ref);
                        }
                    }
                    _ => {}
                }
                Expr::Ref(r)
            }
            Expr::Name(n) => match n.rsplit_once('!') {
                Some((sheet, _)) if !sheet.is_empty() && !sheet.starts_with('[') && self.reject_repaired_formula(sheet) => {
                    Expr::Error(CellError::Name)
                }
                Some((sheet, rest)) if !sheet.is_empty() && !sheet.starts_with('[') => match self.resolve(sheet) {
                    Some(name) if !name.eq_ignore_ascii_case(sheet) => Expr::Name(format!("{name}!{rest}")),
                    _ => Expr::Name(n),
                },
                _ => Expr::Name(n),
            },
            other => other,
        })
    }

    fn rename(&self, name: &mut String) {
        if let Some(resolved) = self.resolve(name)
            && !resolved.eq_ignore_ascii_case(name)
        {
            resolved.clone_into(name);
        }
    }
}

impl SheetQualifiers<'_> {
    /// A chart qualifier's replacement, or an error when it cannot be made safe.
    fn chart_qualifier(&self, a: &str, b: Option<&str>) -> Result<Option<String>, ()> {
        use crate::passthrough::sheet_prefix;
        if a.is_empty() || a.starts_with('[') {
            return Ok(None);
        }
        if let Some(b) = b {
            let full = format!("{a}:{b}");
            let ends = self.resolve(a).zip(self.resolve(b));
            if let Some(local) = self.resolve(&full) {
                return if ends.is_some() { Err(()) } else { Ok(Some(sheet_prefix(local, None))) };
            }
            if self.reject_repaired_formula(a) || self.reject_repaired_formula(b) {
                return Ok(Some(String::new())); // Replace the whole chart formula with #REF!.
            }
            if let Some((first, last)) = ends
                && (!first.eq_ignore_ascii_case(a) || !last.eq_ignore_ascii_case(b))
            {
                return Ok(Some(sheet_prefix(first, Some(last))));
            }
            Ok(None)
        } else {
            if self.reject_repaired_formula(a) {
                return Ok(Some(String::new()));
            }
            Ok(self.resolve(a).filter(|n| !n.eq_ignore_ascii_case(a)).map(|n| sheet_prefix(n, None)))
        }
    }
}

/// A chart's `userShapes` drawing collected while reading a sheet, with the model object ids
/// and deterministic import fingerprints mirrored from it for display so saving can keep the
/// chart drawing without duplicating them — and drop passthrough if any mirrored object is
/// deleted or edited.
pub struct ChartUserShapesIn {
    pub chart_id: u32,
    pub rel: gridcraft_model::PreservedRel,
    pub mirrored_images: Vec<(u32, u128)>,
    pub mirrored_shapes: Vec<(u32, u128)>,
}

/// State shared while reading one package.
pub struct Ctx<'a> {
    pub pkg: Package<'a>,
    pub report: ReadReport,
    pub sst: Vec<Arc<str>>,
    /// Phonetic (furigana) data of the shared strings, one entry per distinct reading of a text.
    pub phonetics: Vec<PhoneticString>,
    /// Per shared string, the reading its cells take when it is not the first of its text
    /// (`Sheet::phonetic_cells`); empty when no string needs one.
    pub si_phonetics: Vec<Option<Option<u32>>>,
    /// Per shared string, its runs in `rich_texts`; empty when no string has runs.
    pub sst_rich: Vec<gridcraft_model::RichId>,
    /// The rich texts of the strings read so far, for the workbook.
    pub rich_texts: gridcraft_model::RichTexts,
    /// Cell format index → model style.
    pub xf_map: Vec<StyleId>,
    pub dxfs: Vec<Style>,
    pub palette: Vec<u32>,
    pub date_system: DateSystem,
    pub styles: StyleTable,
    pub geometry: gridcraft_model::Geometry,
    pub normal_row_height_px: f32,
    /// Threaded-comment person id → display name.
    pub persons: std::collections::HashMap<String, String>,
    pub next_id: u32,
    /// Custom number formats from the styles part, by id.
    pub num_fmts: std::collections::HashMap<u32, String>,
    /// The theme part's typefaces, which scheme-linked fonts (inline differential ones too) show.
    pub scheme_faces: crate::styles::SchemeFaces,
    /// Value metadata blocks, indexed by the worksheet's one-based `vm` attribute.
    pub cell_pictures: Vec<Option<Arc<CellPicture>>>,
    /// Cells of the worksheet being read whose value metadata (`vm`) is not a cell picture, with
    /// the one-based index, collected per sheet for pass-through.
    pub value_meta: Vec<(gridcraft_core::CellRef, u32)>,
    /// The same blocks' errors, for the cells that show `#SPILL!` or `#CALC!` (see [`crate::rich_errors`]).
    pub rich_errors: Vec<Option<gridcraft_core::CellError>>,
    /// x14 conditional-format ids of the current sheet's data bars, with the index of the rule in `cond_formats`.
    pub cf_ext_ids: Vec<(String, usize)>,
    /// PivotCharts (by chart id) and their series' cached points, checked against the cells once
    /// every sheet is read.
    pub pivot_charts: Vec<(u32, Vec<crate::chart::PivotSeriesCache>)>,
    /// Shared point-expansion budget across all charts in the workbook.
    pub chart_budget: crate::chart::ChartReadBudget,
    /// What the current sheet's drawings hold that the model doesn't, for pass-through.
    pub drawing_kept: crate::drawing::DrawingKeptIn,
    /// The current sheet's PivotTables whose parts are kept, for pass-through.
    pub pivot_parts: Vec<crate::pivot::PivotPartsIn>,
    /// Slicer pieces collected from sheets, joined once sheets are read.
    pub slicers: crate::slicer::SlicersIn,
    /// Kept extensions of the current sheet's `<extLst>` (URI, rebuilt XML), until attached.
    pub sheet_exts: Vec<(String, String)>,
    /// URIs of the current sheet's extensions that were dropped.
    pub sheet_exts_dropped: Vec<String>,
    /// Cells of the worksheet being read whose formulas lack dynamic-array metadata (legacy
    /// formulas, evaluated with implicit intersection), collected per sheet.
    pub legacy_formulas: Vec<gridcraft_core::CellRef>,
    /// Bytes charged so far for shared formulas expanded into dependent cells (see
    /// [`crate::sheet_read::MAX_SHARED_FORMULA_BYTES`]).
    pub shared_formula_bytes: u64,
    /// Whether GridCraft calculates a function, when the caller says: cell formulas wrapped by
    /// Google Sheets' export are then read as the formula inside (see [`crate::read_xlsx_with`]).
    pub known_function: Option<&'a dyn Fn(&str) -> bool>,
    /// The workbook's LAMBDA names visible from the sheet being read that are also names of
    /// newer (`_xlfn.`) functions: an unprefixed call of one calls the name (see
    /// [`crate::fmla::bind_name_calls`]).
    pub name_calls: HashSet<String>,
    /// The code of the workbook's Python cells, from its Python part.
    pub python: crate::python_part::ScriptsIn,
    /// Table file id → (model table id, column file id → header), for resolving slicers.
    pub file_tables: HashMap<u32, (u32, HashMap<u32, String>)>,
    /// The current sheet's charts read from chart parts: (model chart id, chart part name). Their
    /// original XML is kept for saving (see `passthrough`).
    pub chart_parts: Vec<(u32, String)>,
    /// Cell elements read so far, across every sheet (capped by `sheet_read::MAX_CELLS`).
    pub cells: u64,
    /// Current sheet's picture SVG companions (`asvg:svgBlip`): `(image_id, target_part, bytes)`.
    pub sheet_svg_blips: Vec<(u32, String, Vec<u8>)>,
    /// Current sheet's chart `userShapes` drawings, to be preserved alongside their charts.
    pub sheet_chart_user_shapes: Vec<ChartUserShapesIn>,
}

/// The most worksheets read from one workbook (as the XLS reader allows).
const MAX_SHEETS: usize = 4096;
/// The most shared strings read from one workbook (as the XLS reader allows): each is an
/// `Arc<str>` of its own, so a hundred million tiny `<si/>` would ask for gigabytes.
const MAX_STRINGS: usize = 4_000_000;

/// Sheet names taken while reading, compared as `Workbook::sheet_index` compares them (ASCII case
/// folded), with the next `(n)` suffix to try for each base, so renaming duplicates stays linear.
#[derive(Default)]
pub(crate) struct SheetNames {
    taken: HashSet<String>,
    next_suffix: HashMap<String, usize>,
}

impl SheetNames {
    /// Records `name` as taken, returning whether it was new.
    pub(crate) fn insert(&mut self, name: &str) -> bool {
        self.taken.insert(name.to_ascii_lowercase())
    }

    /// A name for the `i`-th sheet based on `name`, not yet taken; it is recorded as taken.
    /// `name` is already one the file formats allow apart from being blank
    /// ([`crate::import_rules::readable_sheet_name`] makes it so).
    pub(crate) fn unique(&mut self, name: &str, i: usize) -> String {
        let mut base = name.to_owned();
        // Excel accepts names made up of spaces: only an empty name is missing.
        if base.is_empty() {
            base = format!("Sheet{}", i + 1);
        }
        if self.taken.insert(base.to_ascii_lowercase()) {
            return base;
        }
        let key = gridcraft_model::sheet_name_prefix(&base, 25).to_ascii_lowercase();
        let mut n = self.next_suffix.get(&key).copied().unwrap_or(2);
        loop {
            // 25 units of the base, fewer for longer suffixes, so the name stays within budget.
            let suffix = format!(" ({n})");
            let short = gridcraft_model::sheet_name_prefix(&base, gridcraft_model::MAX_SHEET_NAME_UNITS.saturating_sub(suffix.len()).min(25));
            let candidate = format!("{short}{suffix}");
            n = n.saturating_add(1);
            if self.taken.insert(candidate.to_ascii_lowercase()) {
                self.next_suffix.insert(key, n);
                return candidate;
            }
            if n == usize::MAX {
                return base;
            }
        }
    }
}

impl Ctx<'_> {
    pub fn warn(&mut self, m: impl Into<String>) {
        self.report.warn(m);
    }
    /// Stores the phonetic data read from `xl/sharedStrings.xml`: the readings of the `<si>`
    /// items that have one, by item index.
    ///
    /// A text's cells take its first reading (`Workbook::phonetics`); the `<si>` items of the
    /// same text with another reading, or none, are recorded per item (`si_phonetics`) for their
    /// cells to name theirs (`Sheet::phonetic_cells`).
    pub fn keep_phonetics(&mut self, sst: &[Arc<str>], readings: Vec<(usize, PhoneticString)>) {
        self.si_phonetics = Vec::new();
        if readings.is_empty() {
            self.phonetics = Vec::new();
            return;
        }
        let mut kept: Vec<PhoneticString> = Vec::new();
        let mut by_text: std::collections::HashMap<String, Vec<u32>> = std::collections::HashMap::new();
        let mut chosen: Vec<Option<u32>> = vec![None; sst.len()];
        for (si, p) in readings {
            let same = by_text.entry(p.text.clone()).or_default();
            let i = match same.iter().copied().find(|&i| kept.get(i as usize) == Some(&p)) {
                Some(i) => i,
                None => {
                    let i = u32::try_from(kept.len()).unwrap_or(u32::MAX);
                    same.push(i);
                    kept.push(p);
                    i
                }
            };
            if let Some(c) = chosen.get_mut(si) {
                *c = Some(i);
            }
        }
        // The first reading of each text is the one its cells take without naming one.
        let first = |t: &str| by_text.get(t).and_then(|v| v.first().copied());
        let overrides: Vec<Option<Option<u32>>> = chosen
            .iter()
            .zip(sst)
            .map(|(&c, t)| match (c, first(t)) {
                (Some(c), Some(f)) if c == f => None,
                (None, None) => None,
                (c, _) => Some(c),
            })
            .collect();
        self.si_phonetics = if overrides.iter().any(Option::is_some) { overrides } else { Vec::new() };
        self.phonetics = kept;
    }
    /// A fresh id for a chart, picture, shape or table.
    pub fn next_object_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }
    pub fn style(&self, xf: Option<u32>) -> StyleId {
        xf.and_then(|i| self.xf_map.get(i as usize).copied()).unwrap_or_default()
    }

    /// Release the source indexes once neither worksheet import nor kept-sheet capture needs them.
    fn release_shared_strings_unless_needed(&mut self, needed: bool) {
        if !needed {
            self.sst = Vec::new();
            self.si_phonetics = Vec::new();
            self.sst_rich = Vec::new();
        }
    }

    /// Reads and parses an optional part: problems other than size limits become warnings.
    pub fn optional_xml(&mut self, part: &str) -> Result<Option<El>, IoError> {
        match self.pkg.read_xml(part) {
            Ok(Some(e)) => Ok(Some(e)),
            Ok(None) => {
                self.warn(format!("missing part {part}"));
                Ok(None)
            }
            Err(IoError::TooLarge(m)) => Err(IoError::TooLarge(m)),
            Err(e) => {
                self.warn(format!("skipped {part}: {e}"));
                Ok(None)
            }
        }
    }
}

pub fn find_rel<'r>(rels: &'r [Rel], kind: &str) -> Option<&'r Rel> {
    rels.iter().find(|r| r.kind == kind)
}

fn read_shared_strings(cx: &mut Ctx<'_>, wb_rels: &[Rel]) -> Result<(), IoError> {
    // Shared strings, streamed item by item. Phonetic (furigana) runs are kept next to the text
    // they annotate, so an open + save does not delete them.
    if let Some(r) = find_rel(wb_rels, "sharedStrings").cloned() {
        match cx.pkg.read(&r.target)? {
            Some(b) => {
                let mut sst = Vec::new();
                let mut sst_rich = Vec::new();
                let rich_texts = &mut cx.rich_texts;
                let mut phonetics = Vec::new();
                let mut dropped = 0usize;
                // The early SpreadsheetML namespace used sstItem, as shown in the shared
                // string part example in ECMA-376 Part 1 §12.3.15. The final schema uses si.
                let res = xml::parse_streaming(&b, &["si", "sstItem"], &mut |si| {
                    if sst.len() >= MAX_STRINGS {
                        return Err(IoError::TooLarge(format!("the workbook has more than {MAX_STRINGS} shared strings")));
                    }
                    let rich = crate::rich_text::read_runs(&si);
                    let text = rich.as_ref().map_or_else(|| xml::rich_text(&si), gridcraft_model::RichText::text);
                    let raw = si.kids("rPh").count();
                    let (runs, props) = xml::phonetic_data(&si, &text);
                    dropped += raw.saturating_sub(runs.len());
                    if !runs.is_empty() || props.is_some() {
                        phonetics.push((sst.len(), PhoneticString { text: text.clone(), runs, props }));
                    }
                    if let Some(rich) = rich {
                        sst_rich.resize(sst.len(), gridcraft_model::RichId::NONE);
                        sst_rich.push(rich_texts.intern(rich));
                    }
                    sst.push(Arc::from(text));
                    Ok(())
                });
                match res {
                    Ok(_) => {}
                    Err(IoError::TooLarge(m)) => return Err(IoError::TooLarge(m)),
                    Err(e) => cx.warn(format!("shared strings are damaged ({e}); kept {} strings", sst.len())),
                }
                if dropped > 0 {
                    cx.warn(format!("shared strings: {dropped} phonetic runs were dropped (bad sb/eb or no reading)"));
                }
                cx.keep_phonetics(&sst, phonetics);
                cx.sst = sst;
                cx.sst_rich = sst_rich;
            }
            None => cx.warn(format!("missing part {}", r.target)),
        }
    }

    Ok(())
}

fn select_geometry(cx: &mut Ctx<'_>, wb: &Workbook, profile: fn(&gridcraft_model::Font) -> gridcraft_model::Geometry) {
    let default_font = &cx.styles.get(StyleId::DEFAULT).font;
    cx.geometry = profile(wb.xlsx_width_font.as_ref().unwrap_or(default_font));
    if cx.geometry != gridcraft_model::Geometry::Legacy {
        cx.normal_row_height_px = gridcraft_model::geometry::mac_line_height_pt(default_font) * (4.0 / 3.0);
    }
}

fn read_workbook_styles(cx: &mut Ctx<'_>, wb: &mut Workbook, wb_rels: &[Rel]) -> Result<(), IoError> {
    // Theme, then styles: a font's link to the theme's body or heading font is read against it.
    if let Some(r) = find_rel(wb_rels, "theme").cloned()
        && let Some(x) = cx.optional_xml(&r.target)?
    {
        wb.theme = crate::theme::read_theme(&x);
        cx.scheme_faces = crate::theme::scheme_faces(&x);
    } else {
        wb.theme.major_latin_unset = true;
        wb.theme.minor_latin_unset = true;
    }
    // Cell checkboxes live in the feature property bags, which styles refer to.
    let mut checkboxes = Vec::new();
    if let Some(r) = find_rel(wb_rels, "FeaturePropertyBag").cloned()
        && let Some(x) = cx.optional_xml(&r.target)?
    {
        checkboxes = crate::feature_bags::checkbox_complements(&x);
    }
    if let Some(r) = find_rel(wb_rels, "styles").cloned() {
        if let Some(x) = cx.optional_xml(&r.target)? {
            let StylesIn { width_font, xfs, dxfs, palette, named, num_fmts } = read_styles(&x, &checkboxes, &cx.scheme_faces);
            wb.xlsx_empty_general_declaration = num_fmts.get(&0).is_some_and(String::is_empty);
            cx.num_fmts = num_fmts;
            // Cell format 0 is the Normal cell format: everything on it (font, number format,
            // fill, borders, alignment, protection) is what a cell without its own format shows
            // (#1013).
            if let Some(normal) = xfs.first() {
                cx.styles = StyleTable::with_default(normal.clone());
            }
            wb.xlsx_width_font = width_font.filter(|font| *font != cx.styles.get(StyleId::DEFAULT).font);
            cx.xf_map = xfs.into_iter().enumerate().map(|(i, s)| if i == 0 { StyleId::DEFAULT } else { cx.styles.intern(s) }).collect();
            cx.dxfs = dxfs;
            cx.palette = palette;
            wb.cell_styles = named;
        }
    } else {
        cx.warn("no styles part");
    }
    Ok(())
}

/// Read the workbook XML selected by the package's root relationships.
fn workbook_xml(pkg: &mut Package<'_>, part: &str) -> Result<El, IoError> {
    let xml = match pkg.read_xml(part)? {
        Some(xml) => xml,
        None => {
            if pkg.has("xl/workbook.xml") && part != "xl/workbook.xml" {
                pkg.read_xml("xl/workbook.xml")?.ok_or_else(|| IoError::Format("no workbook part".into()))?
            } else if pkg.has("content.xml") {
                return Err(IoError::Format("this is an OpenDocument file, not XLSX".into()));
            } else {
                return Err(IoError::Format("no workbook part".into()));
            }
        }
    };
    if xml.name != "workbook" {
        return Err(IoError::Format(format!("unexpected root element <{}> in workbook part", xml.name)));
    }
    Ok(xml)
}

/// Read workbook-level settings before processing the individual sheets.
fn read_workbook_properties(cx: &mut Ctx<'_>, wb: &mut Workbook, xml: &El) {
    if let Some(p) = xml.child("workbookPr") {
        if p.flag("date1904", false) {
            cx.date_system = DateSystem::D1904;
        }
        wb.remove_personal_info = p.flag("filterPrivacy", false);
        wb.show_objects = match p.attr("showObjects") {
            Some("none") => ShowObjects::None,
            Some("placeholders") => ShowObjects::Placeholders,
            _ => ShowObjects::All,
        };
    }
    wb.date_system = cx.date_system;
    if let Some(c) = xml.child("calcPr") {
        wb.calc.mode = match c.attr("calcMode") {
            Some("manual") => CalcMode::Manual,
            Some("autoNoTable") => CalcMode::AutomaticExceptTables,
            _ => CalcMode::Automatic,
        };
        wb.calc.iterative = c.flag("iterate", false);
        if let Some(n) = c.attr_u32("iterateCount") {
            wb.calc.set_max_iterations(n);
        }
        if let Some(d) = c.attr_f64("iterateDelta") {
            wb.calc.set_max_change(d);
        }
        wb.calc.precision_as_displayed = !c.flag("fullPrecision", true);
        wb.calc.r1c1 = c.attr("refMode") == Some("R1C1");
    }
    if let Some(p) = xml.child("workbookProtection") {
        wb.protected_structure = p.flag("lockStructure", false);
        wb.structure_password = if wb.protected_structure { crate::sheet_read::read_password(p, "workbook") } else { None };
    }
    if let Some(f) = xml.child("fileSharing") {
        // The iterated hash has bare attribute names; the legacy one is `reservationPassword`.
        wb.write_reservation = Some(gridcraft_model::WriteReservation {
            user_name: f.attr("userName").unwrap_or("").to_string(),
            read_only_recommended: f.flag("readOnlyRecommended", false),
            password: crate::sheet_read::read_password(f, "").or_else(|| crate::sheet_read::read_password(f, "reservation")),
        });
    }
}

pub(crate) fn is_special_defined_name(lower: &str) -> bool {
    matches!(lower, "_xlnm._filterdatabase" | "_xlnm.print_area" | "_xlnm.print_titles") || lower.starts_with("_xlchart.")
}

/// Which newer-function names are LAMBDAs, keyed by file sheet index (or workbook scope).
/// A non-LAMBDA local definition still shadows a same-named workbook LAMBDA.
fn future_name_scopes(wb_xml: &El) -> HashMap<Option<usize>, HashMap<String, bool>> {
    let mut scopes = HashMap::<_, HashMap<_, _>>::new();
    for d in wb_xml.child("definedNames").into_iter().flat_map(|dn| dn.kids("definedName")) {
        let Some(name) = d.attr("name").filter(|n| gridcraft_formula::file_prefix(n).is_some()) else { continue };
        let scope = d.attr_u32("localSheetId").map(|i| i as usize);
        scopes
            .entry(scope)
            .or_default()
            .entry(name.to_ascii_uppercase())
            .or_insert_with(|| gridcraft_model::workbook::starts_with_lambda(&crate::fmla::from_file(d.text.trim())));
    }
    scopes
}

fn read_defined_names(wb: &mut Workbook, wb_xml: &El, file_to_model: &[Option<usize>]) -> Vec<(String, String)> {
    // Chartex parts refer to their data through hidden `_xlchart.*` names.
    let mut chart_names: Vec<(String, String)> = vec![];
    if let Some(dn) = wb_xml.child("definedNames") {
        for d in dn.kids("definedName") {
            let Some(name) = d.attr("name") else { continue };
            let scope = match d.attr_u32("localSheetId") {
                Some(i) => match file_to_model.get(i as usize).copied().flatten() {
                    Some(m) => Some(m),
                    None => continue,
                },
                None => None,
            };
            let text = d.text.trim();
            let name = xml::decode_xstring(name);
            let lname = name.to_ascii_lowercase();
            if is_special_defined_name(&lname) {
                if lname.starts_with("_xlchart.") {
                    chart_names.push((lname, crate::fmla::from_file(&crate::chart::chart_ref_from_file(text))));
                } else if let Some(sheet) = scope.and_then(|si| wb.sheet_mut(si)) {
                    match lname.as_str() {
                        "_xlnm.print_area" => sheet.print.print_area = parse_print_area(text),
                        "_xlnm.print_titles" => {
                            let (rows, cols) = parse_print_titles(text);
                            sheet.print.title_rows = rows;
                            sheet.print.title_cols = cols;
                        }
                        _ => {}
                    }
                }
                continue;
            }
            wb.names.push(DefinedName {
                name,
                scope,
                formula: crate::fmla::from_file(text),
                comment: d.attr("comment").unwrap_or("").to_string(),
                hidden: d.flag("hidden", false),
                uid: Default::default(),
                legacy_grid: false,
            });
        }
    }
    chart_names
}

/// The single window modelled by GridCraft: prefer the first visible window,
/// including the format's default visibility, and otherwise retain the first one.
fn selected_workbook_view(workbook: &El) -> Option<&El> {
    let views = workbook.child("bookViews")?;
    views.kids("workbookView").find(|view| view.attr("visibility").unwrap_or("visible") == "visible").or_else(|| views.child("workbookView"))
}

pub fn read_xlsx<'a>(
    bytes: &'a [u8],
    opts: crate::ReadOptions<'a>,
    profile: fn(&gridcraft_model::Font) -> gridcraft_model::Geometry,
) -> Result<(Workbook, ReadReport), IoError> {
    let functions = opts.functions;
    let known_function = opts.known_function;
    let pkg = Package::open(bytes)?;
    let mut cx = Ctx {
        pkg,
        report: ReadReport::default(),
        sst: vec![],
        phonetics: vec![],
        si_phonetics: vec![],
        sst_rich: vec![],
        rich_texts: Default::default(),
        xf_map: vec![],
        dxfs: vec![],
        palette: crate::tables::INDEXED.to_vec(),
        date_system: DateSystem::D1900,
        styles: StyleTable::default(),
        geometry: gridcraft_model::Geometry::Legacy,
        normal_row_height_px: gridcraft_model::DEFAULT_ROW_HEIGHT,
        persons: Default::default(),
        next_id: 1,
        num_fmts: Default::default(),
        scheme_faces: Default::default(),
        cell_pictures: vec![],
        value_meta: vec![],
        rich_errors: vec![],
        cf_ext_ids: vec![],
        pivot_charts: vec![],
        chart_budget: crate::chart::ChartReadBudget::new(),
        drawing_kept: Default::default(),
        pivot_parts: vec![],
        slicers: Default::default(),
        sheet_exts: vec![],
        sheet_exts_dropped: vec![],
        legacy_formulas: vec![],
        shared_formula_bytes: 0,
        known_function,
        name_calls: HashSet::new(),
        python: Default::default(),
        file_tables: Default::default(),
        chart_parts: vec![],
        cells: 0,
        sheet_svg_blips: vec![],
        sheet_chart_user_shapes: vec![],
    };
    let root_rels = cx.pkg.rels("")?;
    let wb_part = find_rel(&root_rels, "officeDocument").map(|r| r.target.clone()).unwrap_or_else(|| "xl/workbook.xml".into());
    let wb_xml = workbook_xml(&mut cx.pkg, &wb_part)?;
    let wb_rels = cx.pkg.rels(&wb_part)?;
    let mut kept = crate::passthrough::KeptReader::new(&mut cx, &wb_xml);
    cx.cell_pictures = match crate::richdata::read(&mut cx, &wb_rels) {
        Ok(pictures) => pictures,
        Err(error) => {
            cx.warn(format!("cell-picture data could not be read ({error}); scalar fallbacks were retained"));
            vec![]
        }
    };
    cx.rich_errors = crate::rich_errors::read(&mut cx, &wb_rels);
    // The code of Python cells, which their formulas name by index.
    cx.python = crate::python_part::read(&mut cx, &wb_rels)?;
    let mut wb = Workbook::new();
    wb.sheets.clear();

    read_workbook_styles(&mut cx, &mut wb, &wb_rels)?;
    select_geometry(&mut cx, &wb, profile);
    read_shared_strings(&mut cx, &wb_rels)?;

    if let Some(r) = find_rel(&wb_rels, "person").cloned()
        && let Ok(Some(x)) = cx.pkg.read_xml(&r.target)
    {
        for p in x.kids("person") {
            if let (Some(id), Some(n)) = (p.attr("id"), p.attr("displayName")) {
                cx.persons.insert(id.to_string(), n.to_string());
            }
        }
    }

    read_workbook_properties(&mut cx, &mut wb, &wb_xml);
    let view_el = selected_workbook_view(&wb_xml);
    let active_tab = view_el.and_then(|v| v.attr_u32("activeTab")).unwrap_or(0) as usize;
    if let Some(v) = view_el {
        // The window's display settings (Excel's "Display options for this workbook").
        // Absent attributes take the format's defaults, which is also what a workbook
        // without a <workbookView> gets.
        wb.view = WorkbookView {
            show_sheet_tabs: v.flag("showSheetTabs", true),
            show_horizontal_scroll: v.flag("showHorizontalScroll", true),
            show_vertical_scroll: v.flag("showVerticalScroll", true),
            tab_ratio: v.attr_u32("tabRatio").unwrap_or(600).min(WorkbookView::MAX_TAB_RATIO),
        };
    }

    // Excel reads an unprefixed call of a newer function as a call of a same-named workbook
    // LAMBDA (Batch 5, `x30-lambda-collisions`).
    let future_names = future_name_scopes(&wb_xml);
    // Sheets. `file_to_model[i]` maps the i-th <sheet> to a model sheet index.
    let mut file_to_model: Vec<Option<usize>> = vec![];
    // Legacy formula cells per model sheet, rewritten once names and tables are known.
    let mut legacy_formulas: Vec<(usize, Vec<gridcraft_core::CellRef>)> = vec![];
    let mut pivot_caches = crate::pivot::CachesIn::new(&wb_xml, &wb_rels);
    let mut pending_pivot_sources: Vec<(usize, crate::pivot::ReadPivotSource)> = vec![];
    pivot_caches.read_connections(&mut cx, &wb_rels);
    let sheet_els: Vec<&El> = wb_xml.child("sheets").map(|s| s.kids("sheet").collect()).unwrap_or_default();
    if sheet_els.len() > MAX_SHEETS {
        return Err(IoError::TooLarge(format!("the workbook has more than {MAX_SHEETS} sheets")));
    }
    let mut rel_by_id: HashMap<&str, &Rel> = HashMap::with_capacity(wb_rels.len());
    for r in &wb_rels {
        // The first of duplicate ids wins, as a linear search would find it.
        rel_by_id.entry(r.id.as_str()).or_insert(r);
    }
    // The worksheets' names, repaired where the file formats forbid them before any sheet is read,
    // so a repaired name never takes the one a later sheet stores. `name` is an `ST_Xstring`
    // (ECMA-376 Part 1 §18.2.19, §22.9.2.19): its escapes decode first (`_x0003_` is U+0003).
    let raw: Vec<(usize, &str)> = sheet_els
        .iter()
        .enumerate()
        .filter(|(_, se)| {
            let rel = se.attr("id").and_then(|id| rel_by_id.get(id));
            rel.is_some_and(|r| r.kind == "worksheet")
                || (kept.keeps()
                    && (crate::passthrough::is_module_entry(se) || rel.is_some_and(|r| crate::passthrough::sheet_kind(&r.kind).is_some())))
        })
        .map(|(i, se)| (i, se.attr("name").unwrap_or("")))
        .collect();
    let decoded: Vec<String> = raw.iter().map(|&(_, name)| xml::decode_xstring(name)).collect();
    let stored: Vec<(usize, &str)> = raw.iter().zip(&decoded).map(|(&(i, _), name)| (i, name.as_str())).collect();
    let repaired =
        crate::import_rules::stored_sheet_names(&stored, crate::import_rules::Duplicates::Rename, &mut cx.report).map_err(IoError::Format)?;
    let final_names: Vec<&str> = repaired.as_ref().unwrap_or(&decoded).iter().map(String::as_str).collect();
    let mut names_by_file = vec![None; sheet_els.len()];
    for (&(i, _), &name) in raw.iter().zip(&final_names) {
        names_by_file[i] = Some(name);
    }
    let qualifiers = (repaired.is_some() || raw.iter().zip(&decoded).any(|(&(_, raw), decoded)| raw != decoded))
        .then(|| SheetQualifiers::new(&raw, &decoded, &final_names));
    let resolve_pivot_sheet = |raw: &str| {
        let decoded = xml::decode_xstring(raw);
        match qualifiers.as_ref() {
            Some(q) if q.repaired_only(&decoded, false) => None,
            Some(q) => Some(q.logical.get(&decoded.to_ascii_lowercase()).map_or(decoded, |n| (*n).to_owned())),
            None => Some(decoded),
        }
    };
    let mut kept_sheet_needs_sst = false;
    for (i, se) in sheet_els.iter().enumerate() {
        let name = se.attr("name").unwrap_or("").to_string();
        let rel = se.attr("id").and_then(|id| rel_by_id.get(id).copied()).cloned();
        let Some(rel) = rel else {
            // A VBA module sheet's entry has no part: it is kept as it is (see `passthrough`).
            if !crate::passthrough::is_module_entry(se) {
                cx.warn(format!("sheet \"{name}\" has no part; skipped"));
            }
            file_to_model.push(None);
            continue;
        };
        if let Some(kind) = crate::passthrough::sheet_kind(&rel.kind) {
            kept_sheet_needs_sst |= kind == PreservedSheetKind::Macro;
            // Chart, dialog and macro sheets: kept as they are and written back in place (see
            // `passthrough`); nothing to model.
            file_to_model.push(None);
            continue;
        }
        if rel.kind != "worksheet" {
            cx.warn(format!("sheet \"{name}\" is a {} and was skipped", rel.kind));
            file_to_model.push(None);
            continue;
        }
        let name = names_by_file[i].ok_or_else(|| IoError::Format("worksheet is missing its allocated sheet name".into()))?.to_owned();
        cx.legacy_formulas.clear();
        cx.drawing_kept = Default::default();
        cx.pivot_parts.clear();
        cx.value_meta.clear();
        cx.name_calls.clear();
        let local = future_names.get(&Some(i));
        if let Some(global) = future_names.get(&None) {
            cx.name_calls
                .extend(global.iter().filter(|(n, is_lambda)| **is_lambda && !local.is_some_and(|l| l.contains_key(*n))).map(|(n, _)| n.clone()));
        }
        if let Some(local) = local {
            cx.name_calls.extend(local.iter().filter(|(_, is_lambda)| **is_lambda).map(|(n, _)| n.clone()));
        }
        cx.sheet_svg_blips.clear();
        cx.sheet_chart_user_shapes.clear();
        let (mut sheet, read_controls) = match crate::sheet_read::read_sheet(&mut cx, &mut kept, &rel.target, &name) {
            Ok(s) => s,
            Err(IoError::TooLarge(m)) => return Err(IoError::TooLarge(m)),
            Err(e) => {
                cx.warn(format!("sheet \"{name}\" could not be read: {e}"));
                cx.legacy_formulas.clear();
                cx.value_meta.clear();
                cx.sheet_svg_blips.clear();
                cx.sheet_chart_user_shapes.clear();
                (Sheet::new(name.clone()), Default::default())
            }
        };
        let mut external_pivots = vec![];
        legacy_formulas.push((wb.sheets.len(), std::mem::take(&mut cx.legacy_formulas)));
        let mut sheet_pivot_sources = vec![];
        match crate::pivot::read_pivots(&mut cx, &mut pivot_caches, &rel.target, &name, &mut sheet_pivot_sources, &resolve_pivot_sheet) {
            Ok(p) => {
                sheet.pivots = p.tables;
                external_pivots = p.external;
                let si = wb.sheets.len();
                pending_pivot_sources.extend(sheet_pivot_sources.into_iter().map(|s| (si, s)));
            }
            Err(IoError::TooLarge(m)) => return Err(IoError::TooLarge(m)),
            Err(e) => cx.warn(format!("PivotTables on sheet \"{name}\" could not be read: {e}")),
        }
        sheet.preserved = kept.sheet(&mut cx, &rel.target, &name, &sheet, &external_pivots, &read_controls);
        sheet.preserved = crate::extlist::keep_sheet(&mut cx, &name, sheet.preserved.take(), kept.keeps());
        sheet.file_id = se.attr_u32("sheetId").unwrap_or(0);
        kept.charts(&mut cx, &mut sheet);
        sheet.visibility = match se.attr("state") {
            Some("hidden") => Visibility::Hidden,
            Some("veryHidden") => Visibility::VeryHidden,
            _ => Visibility::Visible,
        };
        file_to_model.push(Some(wb.sheets.len()));
        wb.sheets.push(Arc::new(sheet));
    }
    // Only kept macro sheets have a cell table whose shared string indexes are resolved later.
    cx.release_shared_strings_unless_needed(kept_sheet_needs_sst);
    if wb.sheets.is_empty() {
        cx.warn("the workbook has no worksheets; added an empty sheet");
        wb.sheets.push(Arc::new(Sheet::new("Sheet1")));
    }
    wb.set_active_sheet(file_to_model.get(active_tab).copied().flatten().unwrap_or(0));
    wb.external_books = Arc::new(crate::external::read(&mut cx, &wb_xml, &wb_rels)?);

    let chart_names = read_defined_names(&mut wb, &wb_xml, &file_to_model);
    crate::slicer::resolve(&mut cx, &wb_rels, &sheet_els, &file_to_model, &pivot_caches, &mut wb);

    if !chart_names.is_empty() {
        let resolve = |f: &mut String| {
            if let Some((_, r)) = chart_names.iter().find(|(n, _)| f.eq_ignore_ascii_case(n)) {
                *f = r.clone();
            }
        };
        for sheet in wb.sheets.iter_mut().filter(|s| !s.charts.is_empty()) {
            for ch in Arc::make_mut(sheet).charts.iter_mut() {
                for s in ch.series.iter_mut() {
                    resolve(&mut s.values);
                    s.categories.iter_mut().for_each(&resolve);
                    s.name.iter_mut().for_each(&resolve);
                }
            }
        }
    }
    if let Some(q) = &qualifiers {
        q.rewrite_modeled(&mut wb);
    }
    // Only choose a PivotChart's cached points after resolving its live references.
    crate::chart::plot_pivot_caches(&mut wb, &cx.pivot_charts);

    // Document properties.
    if let Some(r) = find_rel(&root_rels, "core-properties").cloned()
        && let Ok(Some(x)) = cx.pkg.read_xml(&r.target)
    {
        let get = |n: &str| x.child(n).map(|e| e.text.clone()).unwrap_or_default();
        wb.props.title = get("title");
        wb.props.subject = get("subject");
        wb.props.author = get("creator");
        wb.props.keywords = get("keywords");
        wb.props.description = get("description");
        wb.props.last_modified_by = get("lastModifiedBy");
        wb.props.created = get("created");
        wb.props.modified = get("modified");
    }
    if let Some(r) = find_rel(&root_rels, "extended-properties").cloned()
        && let Ok(Some(x)) = cx.pkg.read_xml(&r.target)
    {
        wb.props.company = x.child("Company").map(|e| e.text.clone()).unwrap_or_default();
    }

    // A VBA project is carried through unchanged: GridCraft never runs macros, but preserving the
    // binary keeps macro-enabled workbooks from being silently stripped on save.
    if let Some(r) = find_rel(&wb_rels, "vbaProject").cloned() {
        match cx.pkg.read(&r.target) {
            Ok(Some(data)) => {
                wb.vba_project = Some(data.into());
                cx.warn("macros (VBA project) were kept but not executed");
            }
            Ok(None) => cx.warn("macros (VBA project) reference a missing part and were dropped"),
            Err(IoError::TooLarge(m)) => return Err(IoError::TooLarge(m)),
            Err(e) => cx.warn(format!("macros (VBA project) could not be read and were dropped: {e}")),
        }
    }
    preserve_unresolvable_pivots(&mut cx, &mut kept, &mut wb, pending_pivot_sources);
    // The kept macro sheets name their text by shared-string index: they are resolved here.
    wb.preserved = kept.workbook(&mut cx, &wb_part, &wb_xml, &file_to_model, &names_by_file);
    if let Some(q) = &qualifiers {
        q.rewrite_kept(&mut wb, &mut cx);
    }
    if repaired.is_some()
        && (wb.vba_project.is_some()
            || wb.preserved.as_ref().is_some_and(|p| p.sheets.iter().any(|s| s.kind != PreservedSheetKind::Chart))
            || cx.python.has_scripts())
    {
        crate::import_rules::warn_opaque_sheet_references(&mut cx.report.warnings);
    }
    crate::pivot::bind_sources(&mut wb, &pivot_caches);
    let names = wb_xml
        .child("definedNames")
        .into_iter()
        .flat_map(|dn| dn.kids("definedName"))
        .filter_map(|d| d.attr("name"))
        .filter(|n| is_special_defined_name(&n.to_ascii_lowercase()))
        .map(str::to_owned);
    let mut owned = std::borrow::Cow::Owned(wb);
    crate::table_names::repair(&mut owned, names, &mut cx.report.warnings);
    wb = owned.into_owned();
    crate::slicer::attach_tables(&mut cx, &mut wb);
    discard_unresolved_slicer_placements(&mut wb);
    cx.release_shared_strings_unless_needed(false);
    if let Some(w) = cx.python.warning() {
        cx.warn(w);
    }
    // Calls of LAMBDA names are spelled like the names (the parser upper-cases them).
    wb.apply_name_call_case();
    // Legacy formulas read as dynamic-array formulas with Excel's implicit `@`.
    crate::array_formula::apply_legacy(&mut wb, legacy_formulas, functions);
    crate::passthrough::seal_cell_meta(&mut wb);
    // Assign opaque IDs after importing visible objects, so they do not renumber `display` IDs.
    for sh in wb.sheets.iter_mut().filter(|sh| !sh.opaque_drawings.is_empty()) {
        crate::drawing::finish_opaque_ids(&mut cx, Arc::make_mut(sh));
    }
    wb.styles = cx.styles;
    wb.phonetics = cx.phonetics;
    if cx.palette != crate::tables::INDEXED {
        wb.rich_text_palette = Some(cx.palette.into());
    }
    wb.rich_texts = cx.rich_texts;
    Ok((wb, cx.report))
}

impl SheetQualifiers<'_> {
    fn rewrite_modeled(&self, wb: &mut Workbook) {
        // Worksheet sources and consolidation ranges already hold final sheet names from
        // `read_pivots`. Do not interpret them as stored spellings a second time. This rewrite
        // does not change the sheet list, so restore each pivot list to its original sheet.
        let pivots: Vec<_> = wb
            .sheets
            .iter_mut()
            .enumerate()
            .filter(|(_, sheet)| !sheet.pivots.is_empty())
            .map(|(si, sheet)| (si, std::mem::take(&mut Arc::make_mut(sheet).pivots)))
            .collect();
        wb.rewrite_references(&|_, e| self.rewrite(e));
        for (si, tables) in pivots {
            Arc::make_mut(&mut wb.sheets[si]).pivots = tables;
        }
        let fix = |link: &str| {
            let (old, pivot) = gridcraft_core::split_sheet(link);
            let old = old?;
            let name = self.resolve(&old)?;
            (!name.eq_ignore_ascii_case(&old)).then(|| format!("{}!{pivot}", gridcraft_core::quote_sheet(name)))
        };
        for sheet in &mut wb.sheets {
            if sheet.charts.iter().filter_map(|c| c.pivot.as_deref()).any(|l| fix(l).is_some()) {
                for chart in &mut Arc::make_mut(sheet).charts {
                    if let Some(link) = chart.pivot.as_deref().and_then(fix) {
                        chart.pivot = Some(link);
                    }
                }
            }
        }
    }

    fn rewrite_kept(&self, wb: &mut Workbook, cx: &mut Ctx<'_>) {
        crate::passthrough::rewrite_kept_names(wb, |e| self.rewrite(e));
        if let Some(kept) = wb.preserved.as_mut().filter(|p| !p.sheets.is_empty()) {
            let (rewritten, omitted) = crate::passthrough::repair_kept_chart_refs(Arc::make_mut(kept), |a, b| self.chart_qualifier(a, b));
            if rewritten {
                cx.warn("References in kept chart parts followed repaired sheet names.");
            }
            for name in omitted {
                crate::import_rules::append_rename_warning(
                    &mut cx.report.warnings,
                    &format!(" Kept sheet {name:?} has a chart reference that could not follow the repair and will be left out on save."),
                );
            }
        }
        if self.replaced.get() {
            cx.warn(crate::import_rules::REPAIRED_ONLY);
        }
        let mut ambiguous: Vec<_> = self.ambiguous.borrow_mut().drain().collect();
        ambiguous.sort_unstable();
        for (_, warning) in ambiguous {
            cx.warn(warning);
        }
    }
}

fn preserve_unresolvable_pivots(
    cx: &mut Ctx<'_>,
    kept: &mut crate::passthrough::KeptReader,
    wb: &mut Workbook,
    sources: Vec<(usize, crate::pivot::ReadPivotSource)>,
) {
    for (si, src) in sources {
        let Some((sheet_name, pt_source)) =
            wb.sheet(si).and_then(|s| s.pivots.iter().find(|p| p.id == src.pivot_id).map(|p| (s.name.clone(), p.source.clone())))
        else {
            continue;
        };
        if src.external_source || crate::pivot::resolve_source(wb, wb, &pt_source, si, 0).is_none() {
            let mut preserved = wb.sheet(si).and_then(|s| s.preserved.clone());
            kept.keep_pivot_passthrough(cx, &mut preserved, &sheet_name, &src, &pt_source);
            if let Some(sheet) = wb.sheet_mut(si) {
                sheet.preserved = preserved;
            }
        }
    }
}

/// Strips a sheet qualifier (`'My Sheet'!$A$1` → `$A$1`).
fn strip_sheet(s: &str) -> &str {
    match s.rfind('!') {
        Some(i) => s.get(i + 1..).unwrap_or(""),
        None => s,
    }
}

pub fn parse_print_area(text: &str) -> Option<RangeRef> {
    let first = text.split(',').next()?;
    let r = strip_sheet(first.trim()).replace('$', "");
    RangeRef::parse(&r)
}

/// A print-titles span: the first and last row (or column) repeated on each page.
type TitleSpan = Option<(u32, u32)>;

pub fn parse_print_titles(text: &str) -> (TitleSpan, TitleSpan) {
    let mut rows = None;
    let mut cols = None;
    for part in text.split(',') {
        let p = strip_sheet(part.trim()).replace('$', "");
        let Some((a, b)) = p.split_once(':') else { continue };
        if let (Ok(r0), Ok(r1)) = (a.parse::<u32>(), b.parse::<u32>()) {
            if r0 >= 1 && r1 >= r0 && r1 <= gridcraft_core::MAX_ROWS {
                rows = Some((r0 - 1, r1 - 1));
            }
        } else if let (Some(c0), Some(c1)) = (gridcraft_core::letters_to_col(a), gridcraft_core::letters_to_col(b))
            && c1 >= c0
        {
            cols = Some((c0, c1));
        }
    }
    (rows, cols)
}

/// Removes drawing metadata reserved for frames whose cache could not be resolved.
fn discard_unresolved_slicer_placements(wb: &mut Workbook) {
    for sh in &mut wb.sheets {
        let sh = Arc::make_mut(sh);
        let slicers = &sh.slicers;
        let keep = |r: &gridcraft_model::DrawingRef| match r {
            gridcraft_model::DrawingRef::Slicer(id) => slicers.iter().any(|s| s.id == *id),
            _ => true,
        };
        sh.drawing_files.retain(|r, _| keep(r));
        sh.drawing_names.retain(|r, _| keep(r));
        sh.drawing_order.retain(|r, _| keep(r));
    }
}
