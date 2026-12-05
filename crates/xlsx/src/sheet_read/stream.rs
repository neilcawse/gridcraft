//! Direct streaming `quick-xml` reader for worksheet XML parts.
//!
//! Parses `<sheetData>` rows and cells straight from XML byte events into `Sheet` without
//! constructing intermediate `El` trees or buffering `Vec<Row>`, while collecting the small
//! non-`<sheetData>` worksheet children (`cols`, `sheetViews`, `mergeCells`, `conditionalFormatting`,
//! `autoFilter`, `printOptions`, `extLst`, …) into a compact `xml::El` root.

use std::io::{self, BufRead, Read};
use std::sync::Arc;

use gridcraft_core::{CellError, CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value};
use gridcraft_model::{LineInfo, Sheet};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::{MAX_COLUMN_ASSIGNMENTS, RowState, StreamedFormula, StreamedFormulaKind, apply_sheet_columns, apply_streamed_cell, charge_cells};
use crate::IoError;
use crate::read::Ctx;
use crate::xml::{self, El, MAX_DEPTH, MAX_XML_NODES};

#[inline]
fn local_bytes(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b':') {
        Some(i) => name.get(i + 1..).unwrap_or(name),
        None => name,
    }
}

/// Fast ASCII parser for cell references like `A1`, `XFD1048576` without allocating a `String`.
pub(super) fn parse_cell_ref_bytes(raw: &[u8]) -> Option<CellRef> {
    let b = trim_ascii(raw);
    if b.is_empty() {
        return None;
    }
    let mut i = 0usize;
    let mut col = 0u32;
    let mut has_col = false;
    while i < b.len() {
        let ch = b[i];
        let digit = if ch.is_ascii_uppercase() {
            (ch - b'A') as u32 + 1
        } else if ch.is_ascii_lowercase() {
            (ch - b'a') as u32 + 1
        } else {
            break;
        };
        has_col = true;
        col = col.checked_mul(26)?.checked_add(digit)?;
        if col > MAX_COLS {
            return None;
        }
        i += 1;
    }
    if !has_col || i >= b.len() {
        return None;
    }
    let mut row = 0u32;
    let mut has_row = false;
    while i < b.len() {
        let ch = b[i];
        if !ch.is_ascii_digit() {
            return None;
        }
        has_row = true;
        row = row.checked_mul(10)?.checked_add((ch - b'0') as u32)?;
        if row > MAX_ROWS {
            return None;
        }
        i += 1;
    }
    if !has_row || row == 0 || col == 0 {
        return None;
    }
    Some(CellRef::new(row - 1, col - 1))
}

#[inline]
fn trim_ascii(mut b: &[u8]) -> &[u8] {
    while let Some(&first) = b.first() {
        if first.is_ascii_whitespace() {
            b = &b[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = b.last() {
        if last.is_ascii_whitespace() {
            b = &b[..b.len() - 1];
        } else {
            break;
        }
    }
    b
}

#[inline]
fn parse_u32_bytes(raw: &[u8]) -> Option<u32> {
    let b = trim_ascii(raw);
    if b.is_empty() {
        return None;
    }
    let mut n = 0u32;
    for &ch in b {
        if !ch.is_ascii_digit() {
            return None;
        }
        n = n.checked_mul(10)?.checked_add((ch - b'0') as u32)?;
    }
    Some(n)
}

#[inline]
fn parse_f64_bytes(raw: &[u8]) -> Option<f64> {
    let s = std::str::from_utf8(trim_ascii(raw)).ok()?;
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

#[inline]
fn parse_bool_bytes(raw: &[u8]) -> Option<bool> {
    match trim_ascii(raw) {
        b"1" | b"true" | b"TRUE" | b"on" | b"t" => Some(true),
        b"0" | b"false" | b"FALSE" | b"off" | b"f" => Some(false),
        _ => None,
    }
}

#[inline]
fn append_normalized_str(dst: &mut String, s: &str) {
    if !s.as_bytes().contains(&b'\r') {
        dst.push_str(s);
        return;
    }
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            dst.push_str(&s[start..i]);
            dst.push('\n');
            if bytes.get(i + 1) == Some(&b'\n') {
                i += 2;
            } else {
                i += 1;
            }
            start = i;
        } else {
            i += 1;
        }
    }
    dst.push_str(&s[start..]);
}

#[inline]
fn append_general_ref(dst: &mut String, r: &quick_xml::events::BytesRef<'_>) {
    match r.resolve_char_ref() {
        Ok(Some(c)) => dst.push(c),
        _ => match xml::named_entity(r) {
            Some(c) => dst.push(c),
            None => {
                dst.push('&');
                dst.push_str(r);
                dst.push(';');
            }
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellType {
    Number,
    Shared,
    Str,
    InlineStr,
    Bool,
    Error,
    Date,
}

#[derive(Clone, PartialEq, Eq)]
enum SdTag {
    Row,
    C,
    V,
    F,
    Is,
    R,
    T,
    RPh,
    Other(Vec<u8>),
}

impl SdTag {
    #[inline]
    fn from_local(name: &[u8]) -> Self {
        match name {
            b"row" => Self::Row,
            b"c" => Self::C,
            b"v" => Self::V,
            b"f" => Self::F,
            b"is" => Self::Is,
            b"r" => Self::R,
            b"t" => Self::T,
            b"rPh" => Self::RPh,
            _ => Self::Other(name.to_vec()),
        }
    }

    #[inline]
    fn matches(&self, local: &[u8]) -> bool {
        match self {
            Self::Row => local == b"row",
            Self::C => local == b"c",
            Self::V => local == b"v",
            Self::F => local == b"f",
            Self::Is => local == b"is",
            Self::R => local == b"r",
            Self::T => local == b"t",
            Self::RPh => local == b"rPh",
            Self::Other(b) => b.as_slice() == local,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellSub {
    None,
    V,
    F,
    Is { in_t: bool },
    Other,
}

struct CellAcc {
    pos: Option<CellRef>,
    style: u32,
    ty: CellType,
    cm: Option<u32>,
    vm: Option<u32>,
    has_v: bool,
    has_is: bool,
    has_f: bool,
    f_kind: StreamedFormulaKind,
    f_si: Option<u32>,
    f_ref: Option<RangeRef>,
    sub: CellSub,
}

impl Default for CellAcc {
    fn default() -> Self {
        Self {
            pos: None,
            style: 0,
            ty: CellType::Number,
            cm: None,
            vm: None,
            has_v: false,
            has_is: false,
            has_f: false,
            f_kind: StreamedFormulaKind::Normal,
            f_si: None,
            f_ref: None,
            sub: CellSub::None,
        }
    }
}

impl CellAcc {
    fn reset(&mut self) {
        *self = Self::default();
    }
}

pub(super) struct StreamResult {
    pub root: El,
    pub has_trailing_col: bool,
    pub rows_read: u64,
    pub total_cells: u64,
    pub dropped: u64,
    pub dropped_cells: u64,
    pub damaged: Option<String>,
    /// The stream reached the end of the worksheet with no element left open for recovery to
    /// unwind and none left out after the root closed: `root` holds all of the sheet's metadata.
    pub metadata_complete: bool,
}

fn parse_row_start(e: &BytesStart<'_>, next_row: &mut u32, cx: &Ctx<'_>, sheet: &mut Sheet, st: &mut RowState) -> Option<u32> {
    let mut r_attr: Option<Option<u32>> = None;
    let mut ht: Option<f64> = None;
    let mut custom_height = false;
    let mut hidden = false;
    let mut outline = 0u8;
    let mut collapsed = false;
    let mut style_id: Option<u32> = None;
    let mut custom_format = false;
    let mut thick_edges = (false, false);
    for a in e.attributes().with_checks(false).flatten() {
        let value = a.value.as_bytes();
        match local_bytes(a.key.as_ref().as_bytes()) {
            b"r" => r_attr = Some(parse_u32_bytes(value)),
            b"ht" => ht = parse_f64_bytes(value),
            b"customHeight" => custom_height = parse_bool_bytes(value).unwrap_or(false),
            b"hidden" => hidden = parse_bool_bytes(value).unwrap_or(false),
            b"outlineLevel" => outline = parse_u32_bytes(value).unwrap_or(0).min(7) as u8,
            b"collapsed" => collapsed = parse_bool_bytes(value).unwrap_or(false),
            b"s" => style_id = parse_u32_bytes(value),
            b"customFormat" => custom_format = parse_bool_bytes(value).unwrap_or(false),
            b"thickTop" => thick_edges.0 = parse_bool_bytes(value).unwrap_or(false),
            b"thickBot" => thick_edges.1 = parse_bool_bytes(value).unwrap_or(false),
            _ => {}
        }
    }
    let index = match r_attr {
        Some(Some(r)) if (1..=MAX_ROWS).contains(&r) => r - 1,
        Some(_) => return None,
        None if *next_row < MAX_ROWS => *next_row,
        None => return None,
    };
    *next_row = index + 1;
    // The file's height is kept as it was saved; a sheet of custom geometry sizes only the rows
    // set by hand from it, the others fit their contents.
    let mut info = LineInfo { custom: custom_height, saved_size: ht.filter(|h| h.is_finite()), thick_edges, ..Default::default() };
    if let Some(ht) = ht {
        let px = sheet.geometry.custom_height_px(ht);
        if info.custom || (sheet.geometry == gridcraft_model::Geometry::Legacy && (px - sheet.default_row_height).abs() > 0.5) {
            info.size = Some(px);
        }
    }
    info.hidden = hidden;
    info.outline = outline;
    info.collapsed = collapsed;
    if custom_format && let Some(s) = style_id {
        info.style = Some(cx.style(Some(s)));
    }
    if info != LineInfo::default() && sheet.rows.insert(index, info).is_some_and(|previous| !previous.saved_element) {
        st.repeated = st.repeated.saturating_add(1);
    }
    if st.seen_row != Some(index) {
        st.seen.clear();
        st.seen_row = Some(index);
    }
    Some(index)
}

/// Once row `r` is read: a `<row>` with nothing in it (no attribute, no cell) is retained for
/// writeback and for fitting on a switched custom-default sheet (H5).
fn keep_bare_row(sheet: &mut Sheet, r: u32) {
    if !sheet.rows.contains_key(&r) && !sheet.row_has_cells(r) {
        sheet.rows.insert(r, LineInfo { saved_element: true, ..Default::default() });
    }
}

fn parse_cell_start(e: &BytesStart<'_>, row_idx: u32, next_col: &mut u32, acc: &mut CellAcc) -> bool {
    acc.reset();
    let mut r_present = false;
    let mut r_parsed: Option<CellRef> = None;
    for a in e.attributes().with_checks(false).flatten() {
        let value = a.value.as_bytes();
        match local_bytes(a.key.as_ref().as_bytes()) {
            b"r" => {
                r_present = true;
                r_parsed = parse_cell_ref_bytes(value);
            }
            b"s" => acc.style = parse_u32_bytes(value).unwrap_or(0),
            b"t" => {
                acc.ty = match value {
                    b"s" => CellType::Shared,
                    b"str" => CellType::Str,
                    b"inlineStr" => CellType::InlineStr,
                    b"b" => CellType::Bool,
                    b"e" => CellType::Error,
                    b"d" => CellType::Date,
                    _ => CellType::Number,
                };
            }
            b"cm" => acc.cm = parse_u32_bytes(value),
            b"vm" => acc.vm = parse_u32_bytes(value),
            _ => {}
        }
    }
    let pos = if r_present {
        let Some(p) = r_parsed else { return false };
        p
    } else if *next_col < MAX_COLS {
        CellRef::new(row_idx, *next_col)
    } else {
        return false;
    };
    *next_col = pos.col + 1;
    acc.pos = Some(pos);
    true
}

fn parse_f_attrs(e: &BytesStart<'_>, acc: &mut CellAcc) {
    acc.has_f = true;
    acc.f_kind = StreamedFormulaKind::Normal;
    acc.f_si = None;
    acc.f_ref = None;
    for a in e.attributes().with_checks(false).flatten() {
        match local_bytes(a.key.as_ref().as_bytes()) {
            b"t" => {
                acc.f_kind = match a.value.as_ref() {
                    "shared" => StreamedFormulaKind::Shared,
                    "array" => StreamedFormulaKind::Array,
                    "dataTable" => StreamedFormulaKind::DataTable,
                    _ => StreamedFormulaKind::Normal,
                };
            }
            b"si" => acc.f_si = parse_u32_bytes(a.value.as_bytes()),
            b"ref" => acc.f_ref = RangeRef::parse(a.value.trim()),
            _ => {}
        }
    }
}

/// The parts of an inline string (`<is>`): each `<t>` or `<r>` child as a span of the raw text
/// read, with the run's `<rPr>`.
#[derive(Default)]
struct InlineParts {
    spans: Vec<(std::ops::Range<usize>, Option<El>)>,
    start: usize,
    rpr: Option<El>,
    has_runs: bool,
}

impl InlineParts {
    fn clear(&mut self) {
        self.spans.clear();
        self.rpr = None;
        self.has_runs = false;
    }

    /// The runs of the string, or none when the string has no `<r>`.
    fn runs(&self, raw: &str) -> Option<gridcraft_model::RichText> {
        if !self.has_runs {
            return None;
        }
        let runs = self
            .spans
            .iter()
            .map(|(span, rpr)| gridcraft_model::TextRun {
                text: xml::decode_xstring(raw.get(span.clone()).unwrap_or_default()),
                font: rpr.as_ref().map(crate::rich_text::run_font),
            })
            .collect();
        Some(gridcraft_model::RichText { runs })
    }
}

/// A property of a run's `<rPr>` (`<b/>`, `<sz val="..."/>`, ...), read in an inline string.
fn push_rpr_child(parts: &mut InlineParts, e: &BytesStart<'_>) {
    if let Some(rpr) = &mut parts.rpr {
        rpr.children.push(xml::start_el(e));
    }
}

fn decode_cell_value(
    cx: &mut Ctx<'_>,
    sheet: &mut Sheet,
    acc: &CellAcc,
    val_buf: &str,
    inline: (&str, &InlineParts),
    rich: &mut gridcraft_model::RichId,
    long: &mut bool,
) -> Value {
    let (is_buf, parts) = inline;
    match acc.ty {
        CellType::Shared => {
            if !acc.has_v {
                return Value::Empty;
            }
            match val_buf.trim().parse::<u32>() {
                Ok(idx) => match cx.sst.get(idx as usize).and_then(Option::as_ref) {
                    Some(s) => {
                        *long = s.len() > gridcraft_core::MAX_CELL_CHARS as usize && cx.long_strings.contains(&(idx as usize));
                        if let (Some(&Some(reading)), Some(pos)) = (cx.si_phonetics.get(idx as usize), acc.pos) {
                            sheet.phonetic_cells.insert(pos, reading);
                        }
                        if let Some(&id) = cx.sst_rich.get(idx as usize) {
                            *rich = id;
                        }
                        Value::Text(Arc::clone(s))
                    }
                    None => {
                        cx.warn("some cells refer to missing shared strings");
                        Value::Empty
                    }
                },
                Err(_) => {
                    cx.warn("some numeric cells could not be read");
                    Value::Empty
                }
            }
        }
        CellType::Number => {
            let t = if acc.has_v { val_buf.trim() } else { "" };
            if t.is_empty() {
                return Value::Empty;
            }
            match t.parse::<f64>() {
                Ok(n) if n.is_finite() => Value::Number(if n == 0.0 { 0.0 } else { n }),
                _ => {
                    cx.warn("some numeric cells could not be read");
                    Value::Empty
                }
            }
        }
        CellType::Str => {
            if acc.has_v {
                let text = xml::decode_xstring(val_buf);
                *long = xml::exceeds_cell_text(&text);
                Value::Text(Arc::from(text))
            } else {
                Value::Empty
            }
        }
        CellType::InlineStr => {
            if acc.has_is {
                let text = if let Some(runs) = parts.runs(is_buf) {
                    let text = runs.text();
                    *rich = cx.rich_texts.intern(runs);
                    text
                } else {
                    xml::decode_xstring(is_buf)
                };
                *long = xml::exceeds_cell_text(&text);
                Value::Text(Arc::from(text))
            } else if acc.has_v {
                let text = xml::decode_xstring(val_buf);
                *long = xml::exceeds_cell_text(&text);
                Value::Text(Arc::from(text))
            } else {
                Value::Empty
            }
        }
        CellType::Bool => {
            if acc.has_v {
                Value::Bool(matches!(val_buf.trim(), "1" | "true" | "TRUE"))
            } else {
                Value::Empty
            }
        }
        CellType::Error => {
            if acc.has_v {
                // A rich error (value metadata naming an error type the cached code can't carry).
                let rich = acc.vm.and_then(|vm| vm.checked_sub(1)).and_then(|i| cx.rich_errors.get(i as usize)).copied().flatten();
                Value::Error(rich.unwrap_or_else(|| CellError::parse(val_buf.trim()).unwrap_or(CellError::Value)))
            } else {
                Value::Empty
            }
        }
        CellType::Date => {
            let d = if acc.has_v { val_buf.trim() } else { "" };
            if d.is_empty() {
                return Value::Empty;
            }
            match super::parse_iso_datetime(d, cx.date_system) {
                Some(n) => Value::number(n),
                None => {
                    cx.warn("some date cells could not be read");
                    Value::Empty
                }
            }
        }
    }
}

struct SheetStreamer {
    stack: Vec<El>,
    root: Option<El>,
    kept: usize,
    in_sheet_data: bool,
    sd_stack: Vec<SdTag>,
    next_row: u32,
    cur_row: Option<u32>,
    next_col: u32,
    rightmost: Option<u32>,
    row_node_count: usize,
    rows_read: u64,
    total_cells: u64,
    dropped: u64,
    dropped_cells: u64,
    val_buf: String,
    fmla_buf: String,
    is_buf: String,
    is_parts: InlineParts,
    cell_acc: CellAcc,
    damaged: Option<String>,
    /// An element completed after the root element had closed (a stray end tag closed the root
    /// early) and was left out of `root`.
    after_root: bool,
}

impl SheetStreamer {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            root: None,
            kept: 0,
            in_sheet_data: false,
            sd_stack: Vec::with_capacity(8),
            next_row: 0,
            cur_row: None,
            next_col: 0,
            rightmost: None,
            row_node_count: 0,
            rows_read: 0,
            total_cells: 0,
            dropped: 0,
            dropped_cells: 0,
            val_buf: String::with_capacity(64),
            fmla_buf: String::with_capacity(128),
            is_buf: String::new(),
            is_parts: InlineParts::default(),
            cell_acc: CellAcc::default(),
            damaged: None,
            after_root: false,
        }
    }

    /// Tracks even blank cells in consecutive elements for their row, without retaining an
    /// address set for the worksheet. For an older row, only stored cells and the highest address
    /// seen so far can be recognized as repeats.
    fn record_cell(&mut self, sheet: &mut Sheet, st: &mut RowState, pos: CellRef) {
        let own_row = self.cur_row == Some(pos.row);
        let mut held = false;
        if own_row {
            let word = (pos.col / 64) as usize;
            let bit = 1u64 << (pos.col % 64);
            if word >= st.seen.len() {
                st.seen.resize(word + 1, 0);
            }
            held = st.seen[word] & bit != 0;
            st.seen[word] |= bit;
        }
        let past = st.furthest.is_none_or(|f| pos > f);
        let repeat = held
            || !past
                && (st.furthest == Some(pos)
                    || sheet.cells.get(pos).is_some()
                    || sheet.cell_pictures.contains_key(&pos)
                    || sheet.spill.contains_key(&pos));
        if repeat {
            st.repeated = st.repeated.saturating_add(1);
            sheet.phonetic_cells.remove(&pos);
        } else if !own_row || self.rightmost.is_some_and(|m| pos.col <= m) {
            st.elsewhere = st.elsewhere.saturating_add(1);
        }
        if past {
            st.furthest = Some(pos);
        }
        self.rightmost = self.rightmost.max(Some(pos.col));
    }

    fn charge_row_node(&mut self, sheet: &Sheet) -> Result<(), IoError> {
        self.row_node_count += 1;
        if self.row_node_count > MAX_XML_NODES {
            return Err(IoError::Format(format!("sheet \"{}\" is damaged (more than {MAX_XML_NODES} elements in one row)", sheet.name)));
        }
        Ok(())
    }

    fn finish_cell(&mut self, cx: &mut Ctx<'_>, sheet: &mut Sheet, st: &mut RowState, empty: bool) -> Result<(), IoError> {
        let Some(pos) = self.cell_acc.pos else { return Ok(()) };
        charge_cells(cx, 1)?;
        self.total_cells += 1;
        self.record_cell(sheet, st, pos);
        let (vb, ib, fb) = if empty { ("", "", "") } else { (self.val_buf.as_str(), self.is_buf.as_str(), self.fmla_buf.as_str()) };
        let mut rich = gridcraft_model::RichId::NONE;
        let mut long = false;
        let value = decode_cell_value(cx, sheet, &self.cell_acc, vb, (ib, &self.is_parts), &mut rich, &mut long);
        let formula = self.cell_acc.has_f.then_some(StreamedFormula {
            kind: self.cell_acc.f_kind,
            text: fb.trim(),
            shared_index: self.cell_acc.f_si,
            range: self.cell_acc.f_ref,
        });
        apply_streamed_cell(cx, sheet, st, pos, self.cell_acc.style, value, formula, self.cell_acc.vm, self.cell_acc.cm, rich, long);
        Ok(())
    }

    fn handle_sd_start(&mut self, e: &BytesStart<'_>, cx: &Ctx<'_>, sheet: &mut Sheet, st: &mut RowState) -> Result<(), IoError> {
        let qname = e.name();
        let name = local_bytes(qname.as_ref().as_bytes());
        if self.stack.len() + self.sd_stack.len() >= MAX_DEPTH {
            return Err(IoError::Format(format!("sheet \"{}\" is damaged (XML nested too deeply)", sheet.name)));
        }
        let depth = self.sd_stack.len();
        if depth > 0 {
            self.charge_row_node(sheet)?;
        } else {
            self.row_node_count = 0;
        }
        self.sd_stack.push(SdTag::from_local(name));
        match depth {
            0 => {
                if name == b"row" {
                    self.rightmost = None;
                    self.cur_row = parse_row_start(e, &mut self.next_row, cx, sheet, st);
                    if self.cur_row.is_some() {
                        self.rows_read += 1;
                    } else {
                        self.dropped += 1;
                    }
                    self.next_col = 0;
                } else {
                    self.cur_row = None;
                }
            }
            1 => {
                self.val_buf.clear();
                self.fmla_buf.clear();
                self.is_buf.clear();
                self.is_parts.clear();
                if name == b"c" && self.sd_stack.first() == Some(&SdTag::Row) {
                    if let Some(r) = self.cur_row {
                        if !parse_cell_start(e, r, &mut self.next_col, &mut self.cell_acc) {
                            self.dropped += 1;
                            self.dropped_cells += 1;
                        }
                    } else {
                        self.cell_acc.pos = None;
                        self.dropped_cells += 1;
                    }
                } else {
                    self.cell_acc.pos = None;
                }
            }
            2 => {
                if self.cell_acc.pos.is_some() {
                    match name {
                        b"v" => {
                            self.cell_acc.has_v = true;
                            self.val_buf.clear();
                            self.cell_acc.sub = CellSub::V;
                        }
                        b"f" => {
                            self.fmla_buf.clear();
                            parse_f_attrs(e, &mut self.cell_acc);
                            self.cell_acc.sub = CellSub::F;
                        }
                        b"is" => {
                            self.cell_acc.has_is = true;
                            self.is_buf.clear();
                            self.is_parts.clear();
                            self.cell_acc.sub = CellSub::Is { in_t: false };
                        }
                        _ => self.cell_acc.sub = CellSub::Other,
                    }
                }
            }
            _ => {
                if let CellSub::Is { in_t } = &mut self.cell_acc.sub {
                    *in_t = matches!(self.sd_stack.get(3..), Some([SdTag::T] | [SdTag::R, SdTag::T]));
                    match self.sd_stack.get(3..) {
                        Some([SdTag::T | SdTag::R]) => {
                            self.is_parts.start = self.is_buf.len();
                            self.is_parts.rpr = None;
                        }
                        Some([SdTag::R, SdTag::Other(n)]) if n == b"rPr" => self.is_parts.rpr = Some(El { name: "rPr".into(), ..El::default() }),
                        Some([SdTag::R, SdTag::Other(n), _]) if n == b"rPr" => push_rpr_child(&mut self.is_parts, e),
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    fn handle_sd_empty(&mut self, e: &BytesStart<'_>, cx: &mut Ctx<'_>, sheet: &mut Sheet, st: &mut RowState) -> Result<(), IoError> {
        let qname = e.name();
        let name = local_bytes(qname.as_ref().as_bytes());
        if !self.sd_stack.is_empty() {
            self.charge_row_node(sheet)?;
        }
        match self.sd_stack.len() {
            0 => {
                if name == b"row" {
                    if let Some(r) = parse_row_start(e, &mut self.next_row, cx, sheet, st) {
                        keep_bare_row(sheet, r);
                        self.rows_read += 1;
                    } else {
                        self.dropped += 1;
                    }
                }
            }
            1 => {
                if name == b"c" && self.sd_stack.first() == Some(&SdTag::Row) {
                    if let Some(r) = self.cur_row {
                        if parse_cell_start(e, r, &mut self.next_col, &mut self.cell_acc) {
                            self.finish_cell(cx, sheet, st, true)?;
                        } else {
                            self.dropped += 1;
                            self.dropped_cells += 1;
                        }
                    } else {
                        self.dropped_cells += 1;
                    }
                }
            }
            2 => {
                if self.cell_acc.pos.is_some() {
                    match name {
                        b"v" => {
                            self.cell_acc.has_v = true;
                            self.val_buf.clear();
                        }
                        b"f" => {
                            self.fmla_buf.clear();
                            parse_f_attrs(e, &mut self.cell_acc);
                        }
                        b"is" => {
                            self.cell_acc.has_is = true;
                            self.is_buf.clear();
                            self.is_parts.clear();
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                if matches!(self.cell_acc.sub, CellSub::Is { .. }) {
                    match self.sd_stack.get(3..) {
                        Some([SdTag::R]) if name == b"rPr" => self.is_parts.rpr = Some(El { name: "rPr".into(), ..El::default() }),
                        Some([SdTag::R, SdTag::Other(n)]) if n == b"rPr" => push_rpr_child(&mut self.is_parts, e),
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    fn pop_sd_level(&mut self, cx: &mut Ctx<'_>, sheet: &mut Sheet, st: &mut RowState) -> Result<(), IoError> {
        let Some(popped) = self.sd_stack.pop() else {
            return Ok(());
        };
        match self.sd_stack.len() {
            0 => {
                if let Some(r) = self.cur_row.take() {
                    keep_bare_row(sheet, r);
                }
            }
            1 => {
                if self.cell_acc.pos.is_some() {
                    self.finish_cell(cx, sheet, st, false)?;
                    self.cell_acc.pos = None;
                }
                self.cell_acc.sub = CellSub::None;
            }
            2 => {
                self.cell_acc.sub = CellSub::None;
            }
            _ => {
                if let CellSub::Is { in_t } = &mut self.cell_acc.sub {
                    *in_t = matches!(self.sd_stack.get(3..), Some([SdTag::T] | [SdTag::R, SdTag::T]));
                    if self.sd_stack.len() == 3 && matches!(popped, SdTag::T | SdTag::R) {
                        let p = &mut self.is_parts;
                        let rpr = if popped == SdTag::R { p.rpr.take() } else { None };
                        p.has_runs |= popped == SdTag::R;
                        if popped == SdTag::R || p.start != self.is_buf.len() {
                            p.spans.push((p.start..self.is_buf.len(), rpr));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn handle_sd_end(&mut self, e: &quick_xml::events::BytesEnd<'_>, cx: &mut Ctx<'_>, sheet: &mut Sheet, st: &mut RowState) -> Result<(), IoError> {
        let qname = e.name();
        let name = local_bytes(qname.as_ref().as_bytes());
        if let Some(pos) = self.sd_stack.iter().rposition(|t| t.matches(name)) {
            while self.sd_stack.len() > pos {
                self.pop_sd_level(cx, sheet, st)?;
            }
        } else if name == b"sheetData" {
            while !self.sd_stack.is_empty() {
                self.pop_sd_level(cx, sheet, st)?;
            }
            self.in_sheet_data = false;
            if let Some(el) = self.stack.pop() {
                if let Some(parent) = self.stack.last_mut() {
                    parent.children.push(el);
                } else if self.root.is_none() {
                    self.root = Some(el);
                } else {
                    self.after_root = true;
                }
            }
        }
        Ok(())
    }

    /// Attaches a completed metadata element outside `<sheetData>`. Returns `false` if damaged (stop parsing).
    fn push_meta_el(&mut self, el: El) -> bool {
        match self.stack.last_mut() {
            Some(parent) => {
                self.kept = self.kept.saturating_add(1);
                if self.kept > MAX_XML_NODES {
                    self.damaged = Some(format!("more than {MAX_XML_NODES} elements"));
                    if self.stack.len() > 1 {
                        self.stack.pop();
                    }
                    return false;
                }
                parent.children.push(el);
            }
            None if self.root.is_none() => self.root = Some(el),
            None => self.after_root = true,
        }
        true
    }

    /// Handles one event outside `<sheetData>`. Returns `false` to stop parsing (EOF or damage).
    fn handle_meta_event(&mut self, ev: Event<'_>) -> bool {
        match ev {
            Event::Start(e) => {
                if self.stack.len() >= MAX_DEPTH {
                    self.damaged = Some("XML nested too deeply".into());
                    return false;
                }
                let is_sd = self.stack.len() == 1 && local_bytes(e.name().as_ref().as_bytes()) == b"sheetData";
                self.stack.push(xml::start_el(&e));
                if is_sd {
                    self.in_sheet_data = true;
                    self.sd_stack.clear();
                }
            }
            Event::Empty(e) => return self.push_meta_el(xml::start_el(&e)),
            Event::End(_) => {
                if let Some(el) = self.stack.pop() {
                    return self.push_meta_el(el);
                }
            }
            Event::Text(t) => {
                if let Some(top) = self.stack.last_mut() {
                    append_normalized_str(&mut top.text, &t);
                }
            }
            Event::CData(t) => {
                if let Some(top) = self.stack.last_mut() {
                    append_normalized_str(&mut top.text, &t);
                }
            }
            Event::GeneralRef(r) => {
                if let Some(top) = self.stack.last_mut() {
                    append_general_ref(&mut top.text, &r);
                }
            }
            Event::Eof => return false,
            _ => {}
        }
        true
    }
}

/// quick-xml 0.42 requires valid UTF-8 before emitting events. Borrow the valid
/// spans and substitute invalid sequences without copying the worksheet.
struct LossyUtf8<'a> {
    remaining: &'a [u8],
    chunk: &'a [u8],
}

impl BufRead for LossyUtf8<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.chunk.is_empty() && !self.remaining.is_empty() {
            let len = self.remaining.len().min(64 * 1024);
            let valid = match std::str::from_utf8(&self.remaining[..len]) {
                Ok(_) => len,
                // Serve the valid prefix first. If the window splits a codepoint,
                // the next window begins at that codepoint and can validate it whole.
                Err(err) if err.valid_up_to() != 0 => err.valid_up_to(),
                Err(err) => {
                    self.remaining = &self.remaining[err.error_len().unwrap_or(len)..];
                    self.chunk = "\u{FFFD}".as_bytes();
                    return Ok(self.chunk);
                }
            };
            (self.chunk, self.remaining) = self.remaining.split_at(valid);
        }
        Ok(self.chunk)
    }

    fn consume(&mut self, amt: usize) {
        self.chunk = &self.chunk[amt..];
    }
}

impl Read for LossyUtf8<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = self.fill_buf()?.read(out)?;
        self.consume(count);
        Ok(count)
    }
}

/// Streams `xml` in a single pass: cells inside `<worksheet>/<sheetData>` go straight into
/// `sheet`, while all other elements of `<worksheet>` are collected into `StreamResult::root`.
pub(super) fn stream_worksheet(xml: &[u8], cx: &mut Ctx<'_>, sheet: &mut Sheet, st: &mut RowState) -> Result<StreamResult, IoError> {
    let data = xml::to_utf8(xml);
    let mut reader = Reader::from_reader(LossyUtf8 { remaining: data.as_ref(), chunk: &[] });
    {
        let cfg = reader.config_mut();
        cfg.check_end_names = false;
        cfg.allow_unmatched_ends = true;
        cfg.allow_dangling_amp = true;
        cfg.trim_text_start = false;
        cfg.trim_text_end = false;
    }

    let mut s = SheetStreamer::new();
    let mut applied_children = 0;
    let mut remaining_cols = MAX_COLUMN_ASSIGNMENTS;
    let mut has_trailing_col = false;
    let mut buf = Vec::with_capacity(4096);

    loop {
        buf.clear();
        let ev = match reader.read_event_into(&mut buf) {
            Ok(ev) => ev,
            Err(e) => {
                if s.in_sheet_data {
                    while !s.sd_stack.is_empty() {
                        s.pop_sd_level(cx, sheet, st)?;
                    }
                    s.in_sheet_data = false;
                }
                s.damaged = Some(format!("{e} at byte {}", reader.buffer_position()));
                break;
            }
        };
        if s.in_sheet_data {
            match ev {
                Event::Start(e) => s.handle_sd_start(&e, cx, sheet, st)?,
                Event::Empty(e) => s.handle_sd_empty(&e, cx, sheet, st)?,
                Event::End(e) => s.handle_sd_end(&e, cx, sheet, st)?,
                Event::Text(t) => match s.cell_acc.sub {
                    CellSub::V => append_normalized_str(&mut s.val_buf, &t),
                    CellSub::F => append_normalized_str(&mut s.fmla_buf, &t),
                    CellSub::Is { in_t: true } => append_normalized_str(&mut s.is_buf, &t),
                    _ => {}
                },
                Event::CData(t) => match s.cell_acc.sub {
                    CellSub::V => append_normalized_str(&mut s.val_buf, &t),
                    CellSub::F => append_normalized_str(&mut s.fmla_buf, &t),
                    CellSub::Is { in_t: true } => append_normalized_str(&mut s.is_buf, &t),
                    _ => {}
                },
                Event::GeneralRef(r) => match s.cell_acc.sub {
                    CellSub::V => append_general_ref(&mut s.val_buf, &r),
                    CellSub::F => append_general_ref(&mut s.fmla_buf, &r),
                    CellSub::Is { in_t: true } => append_general_ref(&mut s.is_buf, &r),
                    _ => {}
                },
                Event::Eof => {
                    while !s.sd_stack.is_empty() {
                        s.pop_sd_level(cx, sheet, st)?;
                    }
                    s.in_sheet_data = false;
                    s.damaged.get_or_insert_with(|| "unexpected end of file".into());
                    break;
                }
                _ => {}
            }
        } else {
            if !s.handle_meta_event(ev) {
                break;
            }
            // In SpreadsheetML, <cols> precedes <sheetData>. Install the column defaults
            // at this boundary so a blank can be classified without buffering the cells.
            if s.in_sheet_data
                && let Some(root) = s.stack.first()
            {
                let children = root.children.get(applied_children..).unwrap_or_default();
                apply_sheet_columns(cx, root, children, &mut remaining_cols, sheet, &mut has_trailing_col)?;
                applied_children = root.children.len();
            }
        }
    }

    let metadata_complete = s.damaged.is_none() && s.stack.is_empty() && !s.after_root;
    while let Some(el) = s.stack.pop() {
        match s.stack.last_mut() {
            Some(parent) => parent.children.push(el),
            None if s.root.is_none() => s.root = Some(el),
            None => {}
        }
    }
    if let Some(root) = &s.root {
        apply_sheet_columns(cx, root, root.children.get(applied_children..).unwrap_or_default(), &mut remaining_cols, sheet, &mut has_trailing_col)?;
    }

    Ok(StreamResult {
        root: s.root.unwrap_or_default(),
        has_trailing_col,
        rows_read: s.rows_read,
        total_cells: s.total_cells,
        dropped: s.dropped,
        dropped_cells: s.dropped_cells,
        damaged: s.damaged,
        metadata_complete,
    })
}
