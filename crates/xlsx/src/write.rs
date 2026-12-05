//! Writing a workbook as an XLSX package.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use gridcraft_core::RangeRef;
use gridcraft_formula::quote_sheet;
use gridcraft_model::{CalcMode, CalcSettings, PhoneticString, ShowObjects, Style, Visibility, Workbook, WorkbookView};
use sha2::Digest as _;

use crate::package::ZipOut;
use crate::xml::{esc, esc_attr};
use crate::{FunctionInfo, IoError, XlsxKind};

pub const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

pub const CT_WORKSHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
pub const CT_DRAWING: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
pub const CT_CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
pub const CT_TABLE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml";
pub const CT_QUERY_TABLE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.queryTable+xml";
pub const CT_COMMENTS: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml";
pub const CT_VBA: &str = "application/vnd.ms-office.vbaProject";
pub const CT_THEME: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
pub const CT_THREADED_COMMENTS: &str = "application/vnd.ms-excel.threadedcomments+xml";
pub const CT_PERSONS: &str = "application/vnd.ms-excel.person+xml";
pub const REL_THREADED_COMMENT: &str = "http://schemas.microsoft.com/office/2017/10/relationships/threadedComment";
pub const REL_PERSON: &str = "http://schemas.microsoft.com/office/2017/10/relationships/person";
/// Namespace of the threaded comments and persons parts ([MS-XLSX]).
pub const NS_THREADED: &str = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";

/// A part's relationships.
#[derive(Default)]
pub struct Rels {
    items: Vec<(String, String, String, bool)>,
    kept_ids: std::collections::HashSet<String>,
    next: usize,
}

impl Rels {
    fn next_id(&mut self) -> String {
        loop {
            self.next += 1;
            let id = format!("rId{}", self.next);
            if !self.kept_ids.contains(&id) {
                return id;
            }
        }
    }

    /// Reserve and emit a relationship named by retained XML before generating other IDs.
    pub fn add_kept(&mut self, id: &str, ty: &str, target: String, external: bool) {
        self.kept_ids.insert(id.to_string());
        self.items.push((id.to_string(), esc_attr(ty), target, external));
    }

    /// Adds a relationship of type `kind` (last segment, e.g. `worksheet`); returns its id.
    pub fn add(&mut self, kind: &str, target: &str) -> String {
        let id = self.next_id();
        let ty = match kind {
            "core-properties" => "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties".to_string(),
            // The VBA project relationship lives in the Microsoft-documented namespace, not the
            // OpenXML one; Excel rejects the file if this type is wrong.
            "vbaProject" => "http://schemas.microsoft.com/office/2006/relationships/vbaProject".to_string(),
            k => format!("{NS_REL}/{k}"),
        };
        self.items.push((id.clone(), ty, target.to_string(), false));
        id
    }
    pub fn add_external(&mut self, kind: &str, target: &str) -> String {
        let id = self.next_id();
        self.items.push((id.clone(), format!("{NS_REL}/{kind}"), target.to_string(), true));
        id
    }
    /// Adds a Microsoft extension relationship with its complete namespace URI.
    pub fn add_uri(&mut self, ty: &str, target: &str) -> String {
        let id = self.next_id();
        self.items.push((id.clone(), ty.to_string(), target.to_string(), false));
        id
    }
    /// Adds a relationship with its complete type URI, internal or external (kept content).
    pub fn add_raw(&mut self, ty: &str, target: &str, external: bool) -> String {
        let id = self.next_id();
        self.items.push((id.clone(), crate::xml::esc_attr(ty), target.to_string(), external));
        id
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn xml(&self) -> String {
        let mut s = format!("{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
        for (id, ty, target, ext) in &self.items {
            let _ = write!(
                s,
                "<Relationship Id=\"{}\" Type=\"{ty}\" Target=\"{}\"{}/>",
                esc_attr(id),
                esc_attr(target),
                if *ext { " TargetMode=\"External\"" } else { "" }
            );
        }
        s.push_str("</Relationships>");
        s
    }
}

/// Shared string table being built: one entry per text, plus one per other reading of a text
/// that some cells carry (`Sheet::phonetic_cells`) and one per formatted runs of a text
/// (`Cell::rich`).
#[derive(Default)]
pub struct Sst {
    /// Text, the reading the entry names (`None`: the text's first, `Workbook::phonetics`), and
    /// its runs in `Workbook::rich_texts`.
    list: Vec<(std::sync::Arc<str>, Option<Option<u32>>, gridcraft_model::RichId)>,
    map: HashMap<std::sync::Arc<str>, u32>,
    named: HashMap<(std::sync::Arc<str>, Option<u32>), u32>,
    /// Rich entries by runs and reading; the runs spell the text.
    rich: HashMap<(gridcraft_model::RichId, Option<Option<u32>>), u32>,
    pub count: u64,
}

impl Sst {
    pub fn index(&mut self, s: &str) -> u32 {
        self.count += 1;
        if let Some(&i) = self.map.get(s) {
            return i;
        }
        let i = self.list.len() as u32;
        let rc: std::sync::Arc<str> = std::sync::Arc::from(s);
        self.list.push((std::sync::Arc::clone(&rc), None, gridcraft_model::RichId::NONE));
        self.map.insert(rc, i);
        i
    }

    /// The entry of `s` with reading `reading` (an index into `Workbook::phonetics`, or none).
    pub fn index_with(&mut self, s: &str, reading: Option<u32>) -> u32 {
        self.count += 1;
        let key: (std::sync::Arc<str>, Option<u32>) = (std::sync::Arc::from(s), reading);
        if let Some(&i) = self.named.get(&key) {
            return i;
        }
        let i = self.list.len() as u32;
        self.list.push((std::sync::Arc::clone(&key.0), Some(reading), gridcraft_model::RichId::NONE));
        self.named.insert(key, i);
        i
    }

    /// The entry of `s` written as the runs `rich`, with the reading a cell names (as for
    /// [`Sst::index_with`]) or its text's first.
    pub fn index_rich(&mut self, s: &str, rich: gridcraft_model::RichId, reading: Option<Option<u32>>) -> u32 {
        self.count += 1;
        if let Some(&i) = self.rich.get(&(rich, reading)) {
            return i;
        }
        let i = self.list.len() as u32;
        self.list.push((std::sync::Arc::from(s), reading, rich));
        self.rich.insert((rich, reading), i);
        i
    }
}

/// Package being assembled.
pub struct Out {
    parts: Vec<(String, Vec<u8>)>,
    /// Large worksheet parts compressed immediately as they are produced so only one sheet's
    /// uncompressed XML lives in RAM at a time (critical for 32-bit WASM heap limits).
    staged_sheets: Option<zip::ZipWriter<std::io::Cursor<Vec<u8>>>>,
    overrides: Vec<(String, String)>,
    defaults: BTreeMap<String, String>,
    pub dxfs: Vec<Style>,
    pub num_fmts: crate::styles::NumFmts,
    /// Excel 2010 conditional format rules written so far (each needs a unique id).
    pub x14_cf_rules: u32,
    pub sst: Sst,
    pub images: u32,
    /// Media parts written so far, by extension and SHA-256 of their bytes: a picture used again
    /// is found here instead of being compared byte by byte with every earlier one.
    media: HashMap<(String, [u8; 32]), String>,
    pub charts: u32,
    /// The workbook's file name, which a PivotChart's link to its PivotTable names in brackets.
    pub book_name: String,
    /// References of chartex parts, defined as hidden `_xlchart.v1.N` names.
    pub chart_names: Vec<String>,
    pub drawings: u32,
    pub tables: u32,
    pub comments: u32,
    /// VML drawings written, the last VML shape-id block used, and control properties parts.
    pub vmls: u32,
    pub vml_block: u32,
    pub ctrl_props: u32,
    /// Authors of threaded comments, in first-use order; written to `xl/persons/person.xml`.
    pub persons: Vec<String>,
    pub table_id: u32,
    pub dynamic_arrays: bool,
    pub needs_calc: bool,
    pub cell_pictures: crate::richdata::PicturesOut,
    pub slicers: crate::slicer::SlicerWriter,
    /// Kept (pass-through) parts written so far.
    pub kept: crate::passthrough::KeptOut,
    /// Decides which formulas need dynamic-array metadata.
    pub functions: FunctionInfo,
    /// Defined names analysed for implicit intersection, shared by every formula written.
    pub(crate) names: crate::array_formula::NameCache,
    /// Expansion charge of shared formulas emitted so far, across worksheets.
    pub(crate) shared_formula_bytes: u64,
    /// What the save left out of the file, once each ([`crate::WriteReport`]).
    pub warnings: Vec<String>,
    /// The code of the Python cells written so far, in order: script `i` of the Python part.
    pub python_scripts: Vec<String>,
}

impl Out {
    /// Notes something the file is written without.
    pub fn warn(&mut self, w: impl Into<String>) {
        let w = w.into();
        if !self.warnings.contains(&w) {
            self.warnings.push(w);
        }
    }

    pub fn part(&mut self, name: &str, content_type: Option<&str>, data: Vec<u8>) {
        if let Some(ct) = content_type {
            self.overrides.push((format!("/{name}"), ct.to_string()));
        }
        // Every `xl/media/image*.ext` part is indexed as it is added, preserved ones included, so a
        // later identical picture finds it instead of writing a second copy.
        if let Some((ext, file)) = name.strip_prefix("xl/media/").filter(|f| f.starts_with("image")).and_then(|f| Some((f.rsplit_once('.')?.1, f))) {
            self.media.entry((ext.to_string(), sha2::Sha256::digest(&data).into())).or_insert_with(|| file.to_string());
        }
        self.parts.push((name.to_string(), data));
    }
    /// Stores a worksheet part, immediately deflating large sheets (`>= 256 KiB`) into the staging
    /// zip so uncompressed XML from earlier sheets is freed before the next sheet is generated.
    pub fn worksheet_part(&mut self, name: &str, content_type: &str, data: Vec<u8>) {
        const STAGE_THRESHOLD: usize = 256 * 1024;
        if data.len() < STAGE_THRESHOLD {
            self.part(name, Some(content_type), data);
            return;
        }
        self.overrides.push((format!("/{name}"), content_type.to_string()));
        let writer = self.staged_sheets.get_or_insert_with(|| zip::ZipWriter::new(std::io::Cursor::new(Vec::new())));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        if writer.start_file(name, opts).is_err() || std::io::Write::write_all(writer, &data).is_err() {
            self.parts.push((name.to_string(), data));
        }
    }
    /// The `xl/media` file name (`imageN.ext`) holding `data`. A picture used on several sheets,
    /// or twice on one, is written once and every drawing points to that part, as in Excel.
    pub fn image_part(&mut self, ext: &str, data: &[u8]) -> String {
        let key = (ext.to_string(), sha2::Sha256::digest(data).into());
        if let Some(file) = self.media.get(&key) {
            return file.clone();
        }
        self.images += 1;
        let file = format!("image{}.{ext}", self.images);
        // Not through `part`: that would hash the same bytes again to index them.
        self.parts.push((format!("xl/media/{file}"), data.to_vec()));
        self.media.insert(key, file.clone());
        file
    }
    /// Replaces the bytes of a part already added.
    pub fn replace(&mut self, name: &str, data: Vec<u8>) {
        if let Some(p) = self.parts.iter_mut().find(|(n, _)| n == name) {
            p.1 = data;
        }
    }
    pub fn default_type(&mut self, ext: &str, ct: &str) {
        self.defaults.entry(ext.to_string()).or_insert_with(|| ct.to_string());
    }
}

/// Id of the i-th person of `xl/persons/person.xml`: a GUID-shaped, deterministic id (the
/// file only needs ids that are unique within it).
pub fn person_guid(i: usize) -> String {
    format!("{{00000000-0000-4000-8002-{:012X}}}", i as u64 & 0xFFFF_FFFF_FFFF)
}

/// Id of the i-th Excel 2010 conditional format rule of the package (deterministic and unique,
/// like [`person_guid`]).
pub fn x14_cf_rule_guid(i: u32) -> String {
    format!("{{00000000-0000-4000-8003-{i:012X}}}")
}

/// `$A$1:$D$20` (or `$1:$3` / `$A:$C`).
pub fn abs_range(r: &RangeRef) -> String {
    let c = |col: u32| gridcraft_core::col_to_letters(col);
    if r.is_full_rows() && !r.is_full_cols() {
        return format!("${}:${}", r.start.row + 1, r.end.row + 1);
    }
    if r.is_full_cols() && !r.is_full_rows() {
        return format!("${}:${}", c(r.start.col), c(r.end.col));
    }
    if r.is_single() {
        return format!("${}${}", c(r.start.col), r.start.row + 1);
    }
    format!("${}${}:${}${}", c(r.start.col), r.start.row + 1, c(r.end.col), r.end.row + 1)
}

/// Refuses sheet names XLSX cannot hold. The reader repairs such names (cuts, strips, renames
/// duplicates) but formulas keep the old spelling, so the saved file would turn into `#REF!`.
fn check_sheet_names(wb: &Workbook) -> Result<(), IoError> {
    let mut seen = std::collections::HashSet::new();
    for sheet in &wb.sheets {
        let name = &sheet.name;
        let bad = if name.is_empty() {
            Some("is blank")
        } else if name.chars().count() > 31 {
            Some("is longer than 31 characters")
        } else if name.chars().any(|c| matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']')) {
            Some("contains one of : \\ / ? * [ ]")
        } else if !seen.insert(name.to_ascii_lowercase()) {
            Some("is used by another sheet")
        } else {
            None
        };
        if let Some(why) = bad {
            return Err(IoError::Format(format!("sheet name \"{name}\" {why}; rename the sheet before saving as XLSX")));
        }
    }
    Ok(())
}

/// Workbook name written in a PivotChart's link when the file name isn't known.
const DEFAULT_BOOK_NAME: &str = "Workbook.xlsx";

fn append_file_sharing(w: &mut String, wb: &Workbook) {
    let Some(r) = &wb.write_reservation else { return };
    w.push_str("<fileSharing");
    if r.read_only_recommended {
        w.push_str(" readOnlyRecommended=\"1\"");
    }
    // Office needs a userName beside a legacy reservationPassword, so a nameless one gets a placeholder
    // rather than losing the password.
    let legacy = matches!(r.password, Some(gridcraft_model::PasswordHash::Legacy(_)));
    let name = if r.user_name.is_empty() && legacy { "GridCraft" } else { r.user_name.as_str() };
    if !name.is_empty() {
        let _ = write!(w, " userName=\"{}\"", esc_attr(name));
    }
    match &r.password {
        Some(gridcraft_model::PasswordHash::Legacy(h)) => {
            let _ = write!(w, " reservationPassword=\"{h:04X}\"");
        }
        Some(h) => w.push_str(&crate::sheet_write::password_attrs(h, "")),
        None => {}
    }
    w.push_str("/>");
}

pub fn write_xlsx(wb: &Workbook, kind: XlsxKind, functions: FunctionInfo) -> Result<Vec<u8>, IoError> {
    write_xlsx_named_with(wb, kind, None, functions).map(|(bytes, _)| bytes)
}

/// The `<workbookView>` attributes beyond `activeTab`: the window's display settings
/// that differ from the format's defaults. An ordinary workbook gets none, so its file
/// is unchanged; a workbook Excel saved with the sheet tabs or scroll bars hidden
/// keeps them that way (#3057).
fn workbook_view_attrs(wb: &Workbook) -> String {
    let mut attrs = String::new();
    if !wb.view.show_sheet_tabs {
        attrs.push_str(" showSheetTabs=\"0\"");
    }
    if !wb.view.show_horizontal_scroll {
        attrs.push_str(" showHorizontalScroll=\"0\"");
    }
    if !wb.view.show_vertical_scroll {
        attrs.push_str(" showVerticalScroll=\"0\"");
    }
    let tab_ratio = wb.view.tab_ratio.min(WorkbookView::MAX_TAB_RATIO);
    if tab_ratio != 600 {
        let _ = write!(attrs, " tabRatio=\"{tab_ratio}\"");
    }
    attrs
}

/// A written package and what it was written without.
type Written = (Vec<u8>, crate::WriteReport);

/// Writes the workbook for the file `book_name` (a bare file name). A PivotChart is bound to its
/// PivotTable in Excel only when its link starts with the workbook in brackets.
pub fn write_xlsx_named_with(wb: &Workbook, kind: XlsxKind, book_name: Option<&str>, functions: FunctionInfo) -> Result<Written, IoError> {
    let mut repaired = std::borrow::Cow::Borrowed(wb);
    let mut renames = Vec::new();
    crate::table_names::repair(&mut repaired, crate::chartex::generated_names(wb), &mut renames);
    crate::table_names::reconcile_xlsx_names(&mut repaired);
    // Names read from an `.xls` workbook, converted once for the file: both attempts below write
    // this one projection.
    let legacy = crate::export_names::prepare(repaired.as_ref(), functions);
    let wb = legacy.wb.as_ref();
    // The workbook's kept cell and value metadata is written when it fits what GridCraft writes
    // with it. Its dynamic-array formulas are marked `cm="1"`, an entry the kept part may lack:
    // the workbook is then written again without the kept metadata.
    let (bytes, mut report) = match write_package(wb, kind, book_name, functions, true)? {
        Some(written) => written,
        None => {
            let (bytes, mut report) =
                write_package(wb, kind, book_name, functions, false)?.ok_or_else(|| IoError::Format("the workbook could not be written".into()))?;
            report
                .warnings
                .insert(0, "The cell and value metadata kept from the file did not fit the dynamic-array formulas and was left out.".into());
            (bytes, report)
        }
    };
    report.warnings.extend(renames);
    // What the `.xls` names' conversion can change comes first, so a notice that shows only the
    // first warning shows it.
    if let Some(notice) = legacy.notice {
        report.warnings.insert(0, notice);
    }
    Ok((bytes, report))
}

/// The `<calcPr>` element: the calculation mode, iteration and precision settings, and a full
/// recalculation on load when the written formulas have no saved results (`needs_calc`).
fn calc_pr(calc: &CalcSettings, needs_calc: bool) -> String {
    let mut w = String::from("<calcPr calcId=\"191029\"");
    match calc.mode {
        CalcMode::Automatic => {}
        CalcMode::Manual => w.push_str(" calcMode=\"manual\""),
        CalcMode::AutomaticExceptTables => w.push_str(" calcMode=\"autoNoTable\""),
    }
    // CT_CalcPr defaults: iterate off, 100 iterations, 0.001 maximum change. The limits are kept
    // while iteration is off, as Options keeps them.
    if calc.iterative {
        w.push_str(" iterate=\"1\"");
    }
    if calc.iterative || calc.max_iterations != CalcSettings::DEFAULT_ITERATIONS {
        let _ = write!(w, " iterateCount=\"{}\"", calc.max_iterations);
    }
    if calc.iterative || calc.max_change != CalcSettings::DEFAULT_CHANGE {
        let _ = write!(w, " iterateDelta=\"{}\"", crate::xml::num(calc.max_change));
    }
    if calc.precision_as_displayed {
        w.push_str(" fullPrecision=\"0\"");
    }
    if calc.r1c1 {
        w.push_str(" refMode=\"R1C1\"");
    }
    if needs_calc {
        w.push_str(" fullCalcOnLoad=\"1\"");
    }
    w.push_str("/>");
    w
}

/// [`write_xlsx_named_with`] with or without (`keep_metadata`) the kept cell and value metadata.
/// `None` when it can't be written next to the dynamic-array formulas.
fn write_package(
    wb: &Workbook,
    kind: XlsxKind,
    book_name: Option<&str>,
    functions: FunctionInfo,
    keep_metadata: bool,
) -> Result<Option<Written>, IoError> {
    if wb.sheets.is_empty() {
        return Err(IoError::Format("a workbook needs at least one sheet".into()));
    }
    if wb.sheets.iter().any(|sheet| sheet.cell_pictures.keys().any(|c| sheet.cell(*c).is_some_and(|cell| cell.formula.is_some()))) {
        return Err(IoError::Format("a static cell picture cannot also contain a formula".into()));
    }
    check_sheet_names(wb)?;
    let table_names = crate::sheet_write::table_names(wb);
    let mut warnings = vec![];
    let mut slicers = crate::slicer::SlicerWriter::new(wb, &table_names, &mut warnings);
    let defined_names = defined_names_to_write(wb, &mut warnings);
    let mut catalog = pivot_catalog(wb, &table_names, &defined_names, &slicers);
    while let Some(projection) = &catalog {
        if !slicers.prune_targets(wb, projection) {
            slicers.finish_plan(wb, projection);
            break;
        }
        catalog = pivot_catalog(wb, &table_names, &defined_names, &slicers);
    }
    let mut out = Out {
        parts: vec![],
        staged_sheets: None,
        overrides: vec![],
        defaults: BTreeMap::new(),
        dxfs: vec![],
        num_fmts: Default::default(),
        x14_cf_rules: 0,
        sst: Sst::default(),
        images: 0,
        media: HashMap::new(),
        charts: 0,
        book_name: book_name.filter(|n| !n.is_empty() && !n.contains(['[', ']'])).unwrap_or(DEFAULT_BOOK_NAME).to_string(),
        chart_names: vec![],
        drawings: 0,
        tables: 0,
        comments: 0,
        vmls: 0,
        vml_block: 0,
        ctrl_props: 0,
        persons: vec![],
        table_id: 0,
        dynamic_arrays: false,
        needs_calc: false,
        cell_pictures: Default::default(),
        slicers,
        kept: Default::default(),
        functions,
        names: Default::default(),
        shared_formula_bytes: 0,
        warnings,
        python_scripts: vec![],
    };
    out.kept.reserve_vml_blocks(wb);
    out.kept.use_metadata(wb, keep_metadata, kind.is_macro_enabled());
    out.default_type("rels", "application/vnd.openxmlformats-package.relationships+xml");
    out.default_type("xml", "application/xml");

    // Which sheet is active (must be visible), and at least one visible sheet.
    let active = if wb.sheets.get(wb.active_sheet()).is_some_and(|s| s.visibility == Visibility::Visible) {
        wb.active_sheet()
    } else {
        wb.sheets.iter().position(|s| s.visibility == Visibility::Visible).unwrap_or(0)
    };

    let mut wb_rels = Rels::default();
    let (sheets_xml, kept, mut pivots, sheet_ids) =
        write_sheets(wb, (&table_names, catalog.as_ref()), &mut out, active, &mut wb_rels, kind.is_macro_enabled());
    let chart_renames = pivots.assign_names(wb);
    let names = write_defined_names(wb, &defined_names, &kept, &out.chart_names, &out.slicers);
    let pivots_xml = pivots.workbook_xml(&mut wb_rels);
    let slicer_ext = std::mem::take(&mut out.slicers).finish(wb, &sheet_ids, &pivots, &mut out, &mut wb_rels);

    let w = write_workbook_xml(WorkbookHeader { wb, active }, &sheets_xml, &names, &kept, &pivots_xml, &slicer_ext, out.needs_calc);

    // Workbook-level parts.
    let mut extra_fmts = pivots.number_formats(wb);
    for code in out.kept.num_fmt_codes() {
        if !extra_fmts.contains(&code) {
            extra_fmts.push(code);
        }
    }
    let (styles, fmt_ids) = crate::styles::write_styles(wb, &out.dxfs, &extra_fmts, std::mem::take(&mut out.num_fmts));
    let fmt_id = |code: &str| crate::tables::builtin_id(code).or_else(|| fmt_ids.get(code).copied());
    pivots.finish(wb, &mut out, &|fmt| fmt.builtin_id().or_else(|| fmt_id(fmt.as_str())));
    crate::passthrough::finish_style_ids(&mut out, &fmt_id);
    out.part("xl/styles.xml", Some("application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"), styles.into_bytes());
    wb_rels.add("styles", "styles.xml");
    if !out.python_scripts.is_empty() {
        use crate::python_part as py;
        let part = py::write(&out.python_scripts);
        out.part(py::PART, Some(py::CONTENT_TYPE), part.into_bytes());
        wb_rels.add_uri(py::REL, "python.xml");
    }
    if wb.styles.iter().any(|(_, st)| st.num_fmt.as_str() == "checkbox") {
        use crate::feature_bags as fpb;
        out.part(fpb::PART, Some(fpb::CONTENT_TYPE), fpb::checkbox_part().into_bytes());
        wb_rels.add_uri(fpb::REL, "featurePropertyBag/featurePropertyBag.xml");
    }
    // The theme part: as the file had it while the theme is unchanged, otherwise from the model.
    const THEME_PART: &str = "xl/theme/theme1.xml";
    if !crate::passthrough::write_theme(wb, THEME_PART, CT_THEME, &mut out) {
        out.part(THEME_PART, Some(CT_THEME), crate::theme::write_theme(&wb.theme).into_bytes());
    }
    wb_rels.add("theme", "theme/theme1.xml");
    // Phonetic (furigana) data: an entry takes the first reading of its text
    // (`Workbook::phonetics`), or the one it names (`Sheet::phonetic_cells`).
    out.sst.map = HashMap::new();
    out.sst.named = HashMap::new();
    out.sst.rich = HashMap::new();
    let sst_list = std::mem::take(&mut out.sst.list);
    let mut phonetics: HashMap<&str, &PhoneticString> = HashMap::new();
    for p in &wb.phonetics {
        phonetics.entry(p.text.as_str()).or_insert(p);
    }
    let mut sst = format!("{XML_DECL}<sst xmlns=\"{NS_MAIN}\" count=\"{}\" uniqueCount=\"{}\">", out.sst.count, sst_list.len());
    for (t, named, rich) in sst_list {
        let reading = match named {
            None => phonetics.get(t.as_ref()).copied(),
            Some(i) => i.and_then(|i| wb.phonetics.get(i as usize)),
        };
        let _ = write!(sst, "<si>{}</si>", crate::xml::si_body(&t, wb.rich_texts.get(rich), reading));
    }
    drop(phonetics);
    sst.push_str("</sst>");
    out.part("xl/sharedStrings.xml", Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"), sst.into_bytes());
    wb_rels.add("sharedStrings", "sharedStrings.xml");
    if !write_cell_metadata(wb, &mut out, &mut wb_rels)? {
        return Ok(None);
    }
    if !out.persons.is_empty() {
        let mut x = format!("{XML_DECL}<personList xmlns=\"{NS_THREADED}\" xmlns:x=\"{NS_MAIN}\">");
        for (i, name) in out.persons.iter().enumerate() {
            let n = esc_attr(name);
            let _ = write!(x, "<person displayName=\"{n}\" id=\"{}\" userId=\"{n}\" providerId=\"None\"/>", person_guid(i));
        }
        x.push_str("</personList>");
        out.part("xl/persons/person.xml", Some(CT_PERSONS), x.into_bytes());
        wb_rels.add_uri(REL_PERSON, "persons/person.xml");
    }
    out.part("xl/workbook.xml", Some(kind.main_content_type()), w.into_bytes());
    // A macro-free package can't hold a VBA project (Excel refuses such a file).
    if let Some(data) = wb.vba_project.as_ref().filter(|_| kind.is_macro_enabled()) {
        wb_rels.add("vbaProject", "vbaProject.bin");
        out.part("xl/vbaProject.bin", Some(CT_VBA), data.to_vec());
    }
    out.part("xl/_rels/workbook.xml.rels", None, wb_rels.xml().into_bytes());

    write_doc_props(wb, &mut out);
    let mut root = Rels::default();
    root.add("officeDocument", "xl/workbook.xml");
    root.add("core-properties", "docProps/core.xml");
    root.add("extended-properties", "docProps/app.xml");
    crate::passthrough::write_package_rels(&mut root, &mut out);
    out.part("_rels/.rels", None, root.xml().into_bytes());

    // Content types first, then the parts in creation order.
    let mut ct = format!("{XML_DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">");
    for (ext, t) in &out.defaults {
        // Kept parts bring their content types (and extensions) from the input file: escape them.
        let _ = write!(ct, "<Default Extension=\"{}\" ContentType=\"{}\"/>", esc_attr(ext), esc_attr(t));
    }
    for (part, t) in &out.overrides {
        let _ = write!(ct, "<Override PartName=\"{}\" ContentType=\"{}\"/>", esc_attr(part), esc_attr(t));
    }
    ct.push_str("</Types>");
    // Rebind modeled and kept Chart parts, including those on opaque chart sheets. Only
    // worksheet XML can have been staged already; drawings and chart children stay intact.
    if !chart_renames.is_empty() {
        let chart_parts: std::collections::HashSet<&str> =
            out.overrides.iter().filter(|(_, ty)| ty == CT_CHART).filter_map(|(part, _)| part.strip_prefix('/')).collect();
        for (name, data) in &mut out.parts {
            if chart_parts.contains(name.as_str()) {
                let rename = |sheet: &str, pivot: &str| chart_renames.get(&(wb.sheet_index(sheet)?, pivot.to_lowercase())).map(String::as_str);
                let _ = crate::chart::rebind_pivot_source(data, &out.book_name, rename);
            }
        }
    }
    let warnings = std::mem::take(&mut out.warnings);
    finish_zip_parts(ct.as_bytes(), std::mem::take(&mut out.parts), out.staged_sheets.take())
        .map(|bytes| Some((bytes, crate::WriteReport { warnings })))
}

fn part_rank(name: &str) -> u8 {
    match name {
        "_rels/.rels" => 0,
        "xl/_rels/workbook.xml.rels" => 1,
        "xl/workbook.xml" => 2,
        n if n.starts_with("docProps/") => 4,
        _ => 3,
    }
}

fn copy_staged_entries(
    staged_archive: &mut zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
    zw: &mut zip::ZipWriter<std::io::Cursor<Vec<u8>>>,
) -> Result<(), IoError> {
    for i in 0..staged_archive.len() {
        let entry = staged_archive.by_index_raw(i).map_err(|e| IoError::Zip(e.to_string()))?;
        zw.raw_copy_file(entry).map_err(|e| IoError::Zip(e.to_string()))?;
    }
    Ok(())
}

fn finish_zip_parts(
    content_types: &[u8],
    mut parts: Vec<(String, Vec<u8>)>,
    staged: Option<zip::ZipWriter<std::io::Cursor<Vec<u8>>>>,
) -> Result<Vec<u8>, IoError> {
    parts.sort_by_key(|(n, _)| part_rank(n));
    if let Some(staged) = staged {
        let staged_buf = staged.finish().map_err(|e| IoError::Zip(e.to_string()))?.into_inner();
        let mut staged_archive = zip::ZipArchive::new(std::io::Cursor::new(staged_buf)).map_err(|e| IoError::Zip(e.to_string()))?;
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        let write_entry = |zw: &mut zip::ZipWriter<std::io::Cursor<Vec<u8>>>, name: &str, data: &[u8]| -> Result<(), IoError> {
            zw.start_file(name, opts).map_err(|e| IoError::Zip(e.to_string()))?;
            std::io::Write::write_all(zw, data).map_err(|e| IoError::Zip(e.to_string()))?;
            Ok(())
        };
        write_entry(&mut zw, "[Content_Types].xml", content_types)?;
        let mut staged_copied = false;
        for (name, data) in parts {
            if !staged_copied && part_rank(&name) >= 3 {
                copy_staged_entries(&mut staged_archive, &mut zw)?;
                staged_copied = true;
            }
            write_entry(&mut zw, &name, &data)?;
        }
        if !staged_copied {
            copy_staged_entries(&mut staged_archive, &mut zw)?;
        }
        return Ok(zw.finish().map_err(|e| IoError::Zip(e.to_string()))?.into_inner());
    }
    let mut zip = ZipOut::new();
    zip.add("[Content_Types].xml", content_types)?;
    for (name, data) in parts {
        zip.add(&name, &data)?;
    }
    zip.finish()
}

/// Writes the workbook's cell and value metadata: GridCraft's own for its cell pictures, the kept
/// metadata of the file (decided by `KeptOut::use_metadata`), or the dynamic-array flag alone.
/// `false` when the kept metadata can't sit next to the dynamic-array formulas written.
fn write_cell_metadata(wb: &Workbook, out: &mut Out, wb_rels: &mut Rels) -> Result<bool, IoError> {
    if !out.cell_pictures.is_empty() {
        crate::richdata::write(out, wb_rels)?;
        crate::passthrough::write_rich_types(wb, wb_rels, out);
    } else if out.kept.metadata() {
        if out.dynamic_arrays && !crate::passthrough::metadata_fits_dynamic_arrays(wb) {
            return Ok(false);
        }
        crate::passthrough::write_metadata(wb, wb_rels, out);
    } else if out.dynamic_arrays {
        out.part(
            "xl/metadata.xml",
            Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml"),
            METADATA.as_bytes().to_vec(),
        );
        wb_rels.add("sheetMetadata", "metadata.xml");
    }
    Ok(true)
}

struct WorkbookHeader<'a> {
    wb: &'a Workbook,
    active: usize,
}

fn write_workbook_xml(
    header: WorkbookHeader<'_>,
    sheets_xml: &str,
    names: &str,
    kept: &crate::passthrough::WorkbookKept,
    pivots_xml: &str,
    slicer_ext: &str,
    needs_calc: bool,
) -> String {
    let WorkbookHeader { wb, active } = header;
    let mut w = format!("{XML_DECL}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">");
    // A workbook read from a file keeps its <fileVersion> as it was: Excel trusts the saved values
    // only when appName is "xl" (#799). One without names GridCraft (#1699), and Excel recalculates it.
    let file_version = crate::passthrough::workbook_elements(wb, "fileVersion");
    w.push_str(if file_version.is_empty() { "<fileVersion appName=\"gridcraft\"/>" } else { &file_version });
    append_file_sharing(&mut w, wb);
    w.push_str("<workbookPr");
    match wb.show_objects {
        ShowObjects::All => {}
        ShowObjects::Placeholders => w.push_str(" showObjects=\"placeholders\""),
        ShowObjects::None => w.push_str(" showObjects=\"none\""),
    }
    if wb.date_system == gridcraft_core::DateSystem::D1904 {
        w.push_str(" date1904=\"1\"");
    }
    if wb.remove_personal_info {
        w.push_str(" filterPrivacy=\"1\"");
    }
    w.push_str("/>");
    if wb.protected_structure {
        let pw = wb.structure_password.as_ref().map(|h| crate::sheet_write::password_attrs(h, "workbook")).unwrap_or_default();
        let _ = write!(w, "<workbookProtection{pw} lockStructure=\"1\"/>");
    }
    let _ = write!(w, "<bookViews><workbookView activeTab=\"{}\"", kept.file_index(active));
    w.push_str(&workbook_view_attrs(wb));
    let _ = write!(w, "/></bookViews><sheets>{sheets_xml}</sheets>");
    w.push_str(&kept.elements);
    if !names.is_empty() {
        let _ = write!(w, "<definedNames>{names}</definedNames>");
    }
    w.push_str(&calc_pr(&wb.calc, needs_calc));
    // The kept custom views (View › Custom Views) follow the calculation properties.
    w.push_str(&crate::passthrough::workbook_elements(wb, crate::passthrough::SLOT_CUSTOM_WORKBOOK_VIEWS));
    w.push_str(pivots_xml);
    let exts = crate::passthrough::workbook_elements(wb, "ext");
    if !slicer_ext.is_empty() || !exts.is_empty() {
        let _ = write!(w, "<extLst>{slicer_ext}{exts}</extLst>");
    }
    w.push_str("</workbook>");
    w
}

fn write_sheets(
    wb: &Workbook,
    (table_names, catalog): (&[Vec<Option<String>>], Option<&Workbook>),
    out: &mut Out,
    active: usize,
    wb_rels: &mut Rels,
    macros: bool,
) -> (String, crate::passthrough::WorkbookKept, crate::pivot::PivotWriter, Vec<usize>) {
    // Kept content first: the chart, dialog and macro sheets among the worksheets need their
    // relationship ids. Macro sheets only go into a macro-enabled package, like the VBA project.
    let kept = crate::passthrough::write_workbook(wb, wb_rels, out, macros);
    let mut pivots = crate::pivot::PivotWriter::new(kept.pivot_cache_ids(), kept.pivot_cache_entries());
    let mut sheets_xml = String::new();
    let mut sheet_ids = Vec::with_capacity(wb.sheets.len());
    let any_visible = wb.sheets.iter().any(|s| s.visibility == Visibility::Visible);
    let mut ids = crate::passthrough::SheetIds::new(wb, &kept);
    for (i, sheet) in wb.sheets.iter().enumerate() {
        sheets_xml.push_str(&kept.sheet_entries(i, false, &mut ids));
        let (xml, mut rels) = crate::sheet_write::write_sheet(wb, i, i == active, &table_names[i], out);
        if let Some(catalog) = catalog {
            pivots.add_sheet(wb, catalog, i, out, &mut rels);
        }
        let name = format!("xl/worksheets/sheet{}.xml", i + 1);
        out.worksheet_part(&name, CT_WORKSHEET, xml.into_bytes());
        if !rels.is_empty() {
            out.part(&format!("xl/worksheets/_rels/sheet{}.xml.rels", i + 1), None, rels.xml().into_bytes());
        }
        let rid = wb_rels.add("worksheet", &format!("worksheets/sheet{}.xml", i + 1));
        let state = match sheet.visibility {
            Visibility::Visible => "",
            _ if !any_visible && i == active => "",
            Visibility::Hidden => " state=\"hidden\"",
            Visibility::VeryHidden => " state=\"veryHidden\"",
        };
        let name: String = sheet.name.chars().take(31).collect();
        let sheet_id = ids.take(sheet.file_id);
        sheet_ids.push(sheet_id as usize);
        let _ = write!(sheets_xml, "<sheet name=\"{}\" sheetId=\"{sheet_id}\"{state} r:id=\"{rid}\"/>", esc_attr(&name));
    }
    sheets_xml.push_str(&kept.sheet_entries(wb.sheets.len(), true, &mut ids));

    (sheets_xml, kept, pivots, sheet_ids)
}

/// The defined names written as such: one per name and scope.
fn defined_names_to_write<'a>(wb: &'a Workbook, warnings: &mut Vec<String>) -> Vec<&'a gridcraft_model::DefinedName> {
    let mut seen = std::collections::HashSet::new();
    wb.names
        .iter()
        .filter(|n| {
            if n.name.is_empty() || n.scope.is_some_and(|sc| sc >= wb.sheets.len()) {
                return false;
            }
            if seen.insert((n.name.to_ascii_lowercase(), n.scope)) {
                return true;
            }
            let w = "Defined names that differ only in case from an earlier one in the same scope were left out.";
            if !warnings.iter().any(|s| s == w) {
                warnings.push(w.into());
            }
            false
        })
        .collect()
}

/// A small projection of the definitions native import will see, with the original identities.
/// Never use this workbook as the source of data to build a cache.
fn pivot_catalog(
    wb: &Workbook,
    table_names: &[Vec<Option<String>>],
    names: &[&gridcraft_model::DefinedName],
    slicers: &crate::slicer::SlicerWriter,
) -> Option<Workbook> {
    if !wb.sheets.iter().any(|s| !s.pivots.is_empty()) {
        return None;
    }
    let mut catalog = Workbook::new();
    catalog.sheets = wb
        .sheets
        .iter()
        .zip(table_names)
        .map(|(s, names)| {
            let mut sheet = gridcraft_model::Sheet::new(&s.name);
            sheet.tables = s
                .tables
                .iter()
                .zip(names)
                .filter_map(|(tb, name)| {
                    let mut tb = tb.clone();
                    tb.name.clone_from(name.as_ref()?);
                    Some(tb)
                })
                .collect();
            std::sync::Arc::new(sheet)
        })
        .collect();
    catalog.names = names
        .iter()
        .filter(|n| !crate::read::is_special_defined_name(&n.name.to_ascii_lowercase()))
        .map(|&n| {
            let mut n = n.clone();
            n.formula = crate::fmla::from_file(crate::fmla::text_to_file(&n.formula).trim());
            n
        })
        .chain(slicers.new_marker_names().map(|name| gridcraft_model::DefinedName {
            name: name.into(),
            formula: "#N/A".into(),
            scope: None,
            hidden: false,
            comment: String::new(),
            uid: Default::default(),
            legacy_grid: false,
        }))
        .collect();
    Some(catalog)
}

fn write_defined_names(
    wb: &Workbook,
    defined_names: &[&gridcraft_model::DefinedName],
    kept: &crate::passthrough::WorkbookKept,
    chart_names: &[String],
    slicers: &crate::slicer::SlicerWriter,
) -> String {
    // Defined names, then print areas and titles.
    let mut names = String::new();
    for n in defined_names {
        let _ = write!(names, "<definedName name=\"{}\"", esc_attr(&crate::xml::encode_xstring(&n.name)));
        if let Some(sc) = n.scope {
            let _ = write!(names, " localSheetId=\"{}\"", kept.file_index(sc));
        }
        if n.hidden {
            names.push_str(" hidden=\"1\"");
        }
        if !n.comment.is_empty() {
            let _ = write!(names, " comment=\"{}\"", esc_attr(&n.comment));
        }
        let _ = write!(names, ">{}</definedName>", esc(&crate::fmla::text_to_file(&n.formula)));
    }
    for (i, f) in chart_names.iter().enumerate() {
        let _ = write!(
            names,
            "<definedName name=\"{}{i}\" hidden=\"1\">{}</definedName>",
            crate::chartex::NAME_PREFIX,
            esc(&crate::fmla::text_to_file(f))
        );
    }
    for (i, sheet) in wb.sheets.iter().enumerate() {
        let q = quote_sheet(&sheet.name);
        if let Some(pa) = &sheet.print.print_area {
            let _ = write!(
                names,
                "<definedName name=\"_xlnm.Print_Area\" localSheetId=\"{}\">{}!{}</definedName>",
                kept.file_index(i),
                esc(&q),
                abs_range(pa)
            );
        }
        let mut titles = vec![];
        if let Some((c0, c1)) = sheet.print.title_cols {
            titles.push(format!("{q}!{}", abs_range(&RangeRef::cols(c0.min(c1), c0.max(c1)))));
        }
        if let Some((r0, r1)) = sheet.print.title_rows {
            titles.push(format!("{q}!{}", abs_range(&RangeRef::rows(r0.min(r1), r0.max(r1)))));
        }
        if !titles.is_empty() {
            let _ = write!(
                names,
                "<definedName name=\"_xlnm.Print_Titles\" localSheetId=\"{}\">{}</definedName>",
                kept.file_index(i),
                esc(&titles.join(","))
            );
        }
    }

    names.push_str(&slicers.defined_names());
    // The names scoped to the kept chart, dialog and macro sheets.
    names.push_str(&kept.names);
    names
}

fn write_doc_props(wb: &Workbook, out: &mut Out) {
    let p = &wb.props;
    // "Remove personal information on save": the author and company are not saved (#3089).
    let private = |v: &String| if wb.remove_personal_info { String::new() } else { v.clone() };
    let (author, company, last_modified_by) = (private(&p.author), private(&p.company), private(&p.last_modified_by));
    let mut core = format!(
        "{XML_DECL}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">"
    );
    for (tag, v) in [
        ("dc:title", &p.title),
        ("dc:subject", &p.subject),
        ("dc:creator", &author),
        ("cp:keywords", &p.keywords),
        ("dc:description", &p.description),
        ("cp:lastModifiedBy", &last_modified_by),
    ] {
        if !v.is_empty() {
            let _ = write!(core, "<{tag}>{}</{tag}>", esc(v));
        }
    }
    for (tag, v) in [("dcterms:created", &p.created), ("dcterms:modified", &p.modified)] {
        if !v.is_empty() {
            let _ = write!(core, "<{tag} xsi:type=\"dcterms:W3CDTF\">{}</{tag}>", esc(v));
        }
    }
    core.push_str(&crate::passthrough::workbook_elements(wb, crate::passthrough::SLOT_CORE_PROPERTIES));
    core.push_str("</cp:coreProperties>");
    out.part("docProps/core.xml", Some("application/vnd.openxmlformats-package.core-properties+xml"), core.into_bytes());
    let mut app = String::from(XML_DECL);
    app.push_str("<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\"><Application>GridCraft</Application>");
    if !company.is_empty() {
        let _ = write!(app, "<Company>{}</Company>", esc(&company));
    }
    app.push_str(&crate::passthrough::workbook_elements(wb, crate::passthrough::SLOT_EXTENDED_PROPERTIES));
    app.push_str("</Properties>");
    out.part("docProps/app.xml", Some("application/vnd.openxmlformats-officedocument.extended-properties+xml"), app.into_bytes());
}

/// Cell metadata declaring dynamic-array formulas (MS-XLSX `XLDAPR`).
const METADATA: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<metadata xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:xda=\"http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray\"><metadataTypes count=\"1\"><metadataType name=\"XLDAPR\" minSupportedVersion=\"120000\" copy=\"1\" pasteAll=\"1\" pasteValues=\"1\" merge=\"1\" splitFirst=\"1\" rowColShift=\"1\" clearFormats=\"1\" clearComments=\"1\" assign=\"1\" coerce=\"1\" cellMeta=\"1\"/></metadataTypes><futureMetadata name=\"XLDAPR\" count=\"1\"><bk><extLst><ext uri=\"{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}\"><xda:dynamicArrayProperties fDynamic=\"1\" fCollapsed=\"0\"/></ext></extLst></bk></futureMetadata><cellMetadata count=\"1\"><bk><rc t=\"1\" v=\"0\"/></bk></cellMetadata></metadata>";
/// Writes a workbook with a caller-supplied file name and the default function facts.
pub fn write_xlsx_named(wb: &Workbook, kind: XlsxKind, book_name: Option<&str>) -> Result<Vec<u8>, IoError> {
    write_xlsx_named_with(wb, kind, book_name, FunctionInfo::default()).map(|(bytes, _)| bytes)
}
