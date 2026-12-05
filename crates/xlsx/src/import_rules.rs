//! Rules the readers (XLSX, `.xls`, XLSB, ODS, and GridCraft's JSON format through
//! [`repair_sheet_names`]) share: what a file says about its sheets never fails the import. A
//! workbook with nothing to show still opens, and names Excel forbids are repaired, each with a
//! warning.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gridcraft_core::{CellRef, is_r1c1_name, valid_defined_name};
use gridcraft_model::{MAX_SHEET_NAME_UNITS, Sheet, Workbook, forbidden_in_sheet_name, sheet_name_fault, sheet_name_prefix};

use crate::ReadReport;

/// Said once when any sheet was renamed.
pub(crate) const RENAMED: &str = "Some sheet names were shortened or renamed to valid, unique sheet names.";

pub(crate) fn warn_opaque_sheet_references(warnings: &mut [String]) {
    append_rename_warning(warnings, " References inside kept dialog or macro sheets, VBA or Python code were not updated.");
}

pub(crate) fn append_rename_warning(warnings: &mut [String], sentence: &str) {
    if let Some(warning) = warnings.iter_mut().find(|w| w.starts_with(RENAMED)) {
        warning.push_str(sentence);
    }
}

/// The name for the sheet a file calls `original`, as its `index`-th sheet, with previous names
/// already recorded: the characters [`forbidden_in_sheet_name`] rejects are dropped, as are apostrophes at either end,
/// the rest is cut to 31 UTF-16 code units, an empty name becomes `Sheet<n>` (a name of spaces only is
/// one Excel takes and is kept), and a name another sheet already has gets a ` (2)`, ` (3)`…
/// suffix. `History` is a name the file formats allow, so a repair may give it.
///
/// Excel refuses all of these when a person types a name, but files written by other programs
/// (or by Excel itself, long ago) carry them, and a reader that refuses the file for that is
/// refusing data it could show. An XLSX written from the result is one Excel opens.
pub(crate) fn readable_sheet_name(names: &mut crate::read::SheetNames, original: &str, index: usize) -> String {
    let kept: String = original.chars().filter(|c| !forbidden_in_sheet_name(*c)).collect();
    let cut = sheet_name_prefix(kept.trim_matches('\''), MAX_SHEET_NAME_UNITS);
    // Cutting can leave the apostrophe that sat at the 31st character at the end.
    names.unique(cut.trim_end_matches('\''), index)
}

/// Whether a defined name reads as a cell reference (`MU1`, `TAX2012`) or as an R1C1 one (`R`,
/// `C`, `RC`, `R2C3`), which Excel doesn't accept as a name. Files written when the grid ended at
/// column IV carry names such as `MU1`; in today's 16,384-column grid they are cells.
pub(crate) fn reads_as_reference(name: &str) -> bool {
    CellRef::parse(name).is_some() || is_r1c1_name(name)
}

/// Said once when a reader renamed defined names Excel can't hold.
pub(crate) const NAMES_RENAMED: &str = "Some defined names Excel doesn't allow (a cell reference such as TAX2020, or a name with spaces, hyphens or a leading digit) were renamed to valid, unique names with a leading underscore or underscores for the characters Excel forbids; formulas that use them follow.";

/// The longest defined name Excel holds, in characters.
const MAX_NAME_CHARS: usize = 255;

/// The name for the defined name `original` when Excel can't hold it: each character Excel
/// forbids (a space, `-`, `/`…) becomes `_`, and a `_` goes in front of a name that doesn't start
/// with a letter, `_` or `\` (`1st`) or that reads as a reference ([`reads_as_reference`]: `MU1`
/// becomes `_MU1`), and a name
/// that is too long is cut. The result passes [`valid_defined_name`]; making it unique is the
/// caller's, by putting more underscores in front.
pub(crate) fn excel_name(original: &str) -> String {
    let mut name: String = original.chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '?') { c } else { '_' }).collect();
    while !valid_defined_name(&name) {
        if name.chars().count() > MAX_NAME_CHARS {
            name = name.chars().take(MAX_NAME_CHARS).collect();
        } else {
            name.insert(0, '_');
        }
    }
    name
}

/// The names Excel holds for the defined names (`written`) that `needs_rename` says it can't hold
/// as they are, by the written name in lower case (names compare without regard to case): each
/// gets [`excel_name`], made different from every name the document keeps (the `written` ones
/// `needs_rename` passes) and from every other new one by more underscores in front. One map
/// serves a name's definition and every formula that uses it, so a sheet's name that hides the
/// workbook's of its spelling still does. An empty name is left out. The ODS reader renames
/// whatever [`valid_defined_name`] refuses and reserves existing valid names before assigning
/// the replacements.
pub(crate) fn excel_names<'a>(written: impl Iterator<Item = &'a str> + Clone, needs_rename: impl Fn(&str) -> bool) -> HashMap<String, String> {
    let mut taken: HashSet<String> = written.clone().filter(|n| !n.is_empty() && !needs_rename(n)).map(str::to_lowercase).collect();
    // How many underscores each base has tried, so a crowd of names meeting at one base stays linear.
    let mut tried: HashMap<String, usize> = HashMap::new();
    let mut renamed = HashMap::new();
    for name in written.filter(|n| !n.is_empty() && needs_rename(n)) {
        let key = name.to_lowercase();
        if renamed.contains_key(&key) {
            continue;
        }
        let base = excel_name(name);
        let k = tried.entry(base.to_lowercase()).or_default();
        let new = loop {
            let digits = k.to_string();
            let candidate = if base.chars().count() + *k <= MAX_NAME_CHARS {
                format!("{}{base}", "_".repeat(*k))
            } else {
                // Past the length limit: the counter replaces the end of the name.
                format!("{}{digits}", base.chars().take(MAX_NAME_CHARS - digits.len()).collect::<String>())
            };
            *k += 1;
            if taken.insert(candidate.to_lowercase()) {
                break candidate;
            }
        };
        renamed.insert(key, new);
    }
    renamed
}

/// What a reader does with two worksheets a file stores under one name (ASCII case folded).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Duplicates {
    /// The import fails (the `.xls` and XLSB readers: a reference can't tell the sheets apart).
    Refuse,
    /// The later sheet is renamed (the XLSX reader and the JSON format); references keep
    /// reading the first.
    Rename,
}

/// The names a reader gives the worksheets a file stores as `stored` (each with its index among
/// the file's sheets), in order, or `None` when every one is kept as stored. A name the file
/// formats allow ([`sheet_name_fault`]) is kept as stored, `History` included. A name they forbid
/// (see [`sheet_name_fault`]) is repaired using [`readable_sheet_name`], after every allowed name
/// is taken, so a repaired name never takes a stored one; [`RENAMED`] is said once. A later
/// stored name equal to an earlier one is refused or repaired as `duplicates` says.
pub(crate) fn stored_sheet_names(stored: &[(usize, &str)], duplicates: Duplicates, report: &mut ReadReport) -> Result<Option<Vec<String>>, String> {
    stored_sheet_names_reserving(stored, duplicates, report, std::iter::empty())
}

pub(crate) fn stored_sheet_names_reserving<'a>(
    stored: &[(usize, &str)],
    duplicates: Duplicates,
    report: &mut ReadReport,
    reserved: impl Iterator<Item = &'a str>,
) -> Result<Option<Vec<String>>, String> {
    let mut names = crate::read::SheetNames::default();
    let mut invalid_names = HashSet::new();
    let mut kept = Vec::with_capacity(stored.len());
    for &(_, name) in stored {
        let allowed = sheet_name_fault(name).is_none();
        let new = if allowed { names.insert(name) } else { invalid_names.insert(name.to_ascii_lowercase()) };
        if !new && duplicates == Duplicates::Refuse {
            return Err("That name is already taken. Try a different one.".into());
        }
        kept.push(allowed && new);
    }
    if !kept.contains(&false) {
        return Ok(None);
    }
    // Reserve skipped tabs after keeping valid worksheet names but before allocating repairs.
    for name in reserved {
        names.insert(name);
    }
    report.warn(RENAMED);
    Ok(Some(
        stored.iter().zip(&kept).map(|(&(i, name), &kept)| if kept { name.to_owned() } else { readable_sheet_name(&mut names, name, i) }).collect(),
    ))
}

/// The renames references follow after [`stored_sheet_names`] gave `stored` the names `repaired`:
/// each name the formats forbid, to its repair. A later sheet stored under an allowed name another
/// sheet already has is renamed too, but references to that name read the first sheet, so they
/// stay. Of two forbidden names stored alike, references read the first ([`follow_sheet_renames`]
/// renames in order, so the later pair finds nothing left to rename).
fn sheet_renames<'a>(stored: &[(usize, &'a str)], repaired: &'a [String]) -> Vec<(&'a str, &'a str)> {
    stored.iter().zip(repaired).filter(|((_, old), _)| sheet_name_fault(old).is_some()).map(|(&(_, old), new)| (old, new.as_str())).collect()
}

/// Said once when a reference named a sheet the file doesn't have whose name repair gave another
/// sheet ([`follow_sheet_renames`]).
pub const REPAIRED_ONLY: &str = "Some formulas refer to a sheet the file doesn't have, under a name another sheet was given when it was repaired. GridCraft replaced those references with #REF! (#NAME? for a defined name of that sheet).";

/// Repairs the sheet names of a workbook no reader here built (GridCraft's JSON format) as the
/// readers do ([`stored_sheet_names`], later duplicates renamed), with every reference to a
/// repaired sheet following it ([`follow_sheet_renames`]). Returns what to say: [`RENAMED`] when
/// it renamed a sheet, and [`REPAIRED_ONLY`] when a reference had to be replaced.
pub fn repair_sheet_names(wb: &mut Workbook) -> Vec<&'static str> {
    let stored: Vec<(usize, String)> = wb.sheets.iter().map(|s| s.name.clone()).enumerate().collect();
    let stored: Vec<(usize, &str)> = stored.iter().map(|(i, name)| (*i, name.as_str())).collect();
    let Some(repaired) = stored_sheet_names(&stored, Duplicates::Rename, &mut ReadReport::default()).ok().flatten() else { return vec![] };
    for (sheet, name) in wb.sheets.iter_mut().zip(&repaired) {
        if sheet.name != *name {
            name.clone_into(&mut Arc::make_mut(sheet).name);
        }
    }
    if follow_sheet_renames(wb, &stored, &repaired) { vec![RENAMED, REPAIRED_ONLY] } else { vec![RENAMED] }
}

/// Binary readers flatten local, span and external reference identities into formula text.
/// Check the original text, before normalization or a parse can lose the distinction.
pub(crate) struct AmbiguousQualifiers<'a>(HashMap<String, &'a str>);

impl<'a> AmbiguousQualifiers<'a> {
    pub(crate) fn new(names: impl Iterator<Item = &'a str>) -> Self {
        Self(
            names
                .filter(|n| {
                    let book = n.strip_prefix('[').and_then(|rest| rest.split_once(']')).map(|(book, _)| book);
                    n.is_empty() || n.contains(':') || book.is_some_and(|book| !book.is_empty() && book.bytes().all(|b| b.is_ascii_digit()))
                })
                .map(|n| (n.to_ascii_lowercase(), n))
                .collect(),
        )
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn check(&self, text: &str) -> Result<(), String> {
        if self.is_empty() || !text.contains('!') {
            return Ok(());
        }
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?' | ':');
        let mut rest = text;
        let mut previous_sheet: Option<&str> = None;
        while let Some(c) = rest.chars().next() {
            let after = &rest[c.len_utf8()..];
            let preceding_sheet = previous_sheet.take();
            if c == '"' || c == '\'' {
                // The readers quote a sheet or a text literal by doubling its delimiter.
                let mut tail = after;
                rest = "";
                while let Some(i) = tail.find(c) {
                    tail = &tail[i + 1..];
                    if let Some(next) = tail.strip_prefix(c) {
                        tail = next;
                        continue;
                    }
                    if c == '\'' && tail.starts_with('!') {
                        let written = after[..after.len() - tail.len() - 1].replace("''", "'");
                        if let Some(name) = self.match_qualifier(&written.to_ascii_lowercase()) {
                            return Err(ambiguous_reference(&written, name));
                        }
                    }
                    rest = tail;
                    break;
                }
            } else if c == '[' {
                // `[digits]` before a sheet or a name is a workbook ordinal. Other bracketed
                // text here is a structured reference; its labels aren't sheet qualifiers.
                let digits = after.bytes().take_while(u8::is_ascii_digit).count();
                if let Some(sheet) = after[digits..].strip_prefix(']').filter(|_| digits != 0) {
                    let end = sheet.find(|c| !word(c)).unwrap_or(sheet.len());
                    if sheet[end..].starts_with('!') {
                        let qualifier = &rest[..rest.len() - sheet.len() + end];
                        if let Some(name) = self.match_qualifier(&qualifier.to_ascii_lowercase()) {
                            return Err(ambiguous_reference(qualifier, name));
                        }
                    }
                    rest = if sheet[end..].starts_with('!') { &sheet[end + 1..] } else { sheet };
                } else {
                    let mut depth = 1;
                    let mut chars = after.char_indices();
                    rest = "";
                    while let Some((i, c)) = chars.next() {
                        match c {
                            '\'' => {
                                chars.next();
                            }
                            '[' => depth += 1,
                            ']' => {
                                depth -= 1;
                                if depth == 0 {
                                    rest = &after[i + 1..];
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
            } else if word(c) {
                let end = rest.find(|c| !word(c)).unwrap_or(rest.len());
                let (qualifier, tail) = rest.split_at(end);
                // `Data!A1:Data!A2` repeats a sheet in a cell range, not a 3-D span.
                let qualifier = qualifier
                    .split_once(':')
                    .filter(|(left, right)| preceding_sheet.is_some_and(|sheet| sheet.eq_ignore_ascii_case(right)) && CellRef::parse(left).is_some())
                    .map_or(qualifier, |(_, right)| right);
                if tail.starts_with('!')
                    && let Some(name) = self.match_qualifier(&qualifier.to_ascii_lowercase())
                {
                    return Err(ambiguous_reference(qualifier, name));
                }
                previous_sheet = tail.starts_with('!').then_some(qualifier);
                rest = tail.strip_prefix('!').unwrap_or(tail);
            } else {
                rest = after;
            }
        }
        Ok(())
    }

    fn match_qualifier(&self, text: &str) -> Option<&str> {
        self.0
            .get(text)
            .or_else(|| {
                // A span can also include an endpoint whose stored name has a colon.
                text.match_indices(':').find_map(|(i, _)| self.0.get(&text[..i]).or_else(|| self.0.get(&text[i + 1..])))
            })
            .copied()
    }
}

/// Why a binary workbook is refused when a formula's sheet part (`written`, as the formula spells
/// it) could mean the stored sheet `sheet` or another reference, in words a spreadsheet user
/// knows.
fn ambiguous_reference(written: &str, sheet: &str) -> String {
    const REFUSED: &str = "so the file can't be opened without changing what the formula means";
    if written.is_empty() {
        return format!(
            "A formula refers to a sheet with no name, which could mean the sheet stored without a name or another reference, {REFUSED}."
        );
    }
    let external = written
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .filter(|(book, _)| !book.is_empty() && book.bytes().all(|b| b.is_ascii_digit()));
    if !written.eq_ignore_ascii_case(sheet) {
        // The guard matched one end of the span, not the whole reference.
        let location = if external.is_some() { " in another workbook" } else { "" };
        let stored = if sheet.is_empty() { "a sheet stored without a name".to_owned() } else { format!("the sheet name \"{sheet}\"") };
        return format!("A formula refers to \"{written}\", where {stored} can be mistaken for part of a range of sheets{location}, {REFUSED}.");
    }
    let other = match external {
        Some((_, name)) if name.contains(':') => "a range of sheets in another workbook".to_owned(),
        Some((_, name)) => format!("the sheet \"{name}\" in another workbook"),
        None => match written.split_once(':') {
            Some((first, last)) if !last.contains(':') => format!("the sheets from {first} to {last}"),
            _ => "a range of sheets".to_owned(),
        },
    };
    format!("A formula refers to \"{written}\", which could mean the sheet named \"{sheet}\" or {other}, {REFUSED}.")
}

#[cfg(test)]
#[test]
fn binary_qualifier_guard_distinguishes_formulas_from_literals_and_ranges() {
    let guard = AmbiguousQualifiers::new(["A1:Data", "a:b", "[1]Data", "[1]Jan:Mar", "O'Brien:a", "", ".csv]Name[1]"].into_iter());
    let refused = ", so the file can't be opened without changing what the formula means.";
    for (text, message) in [
        ("SUM(A:B!A1)", r#"A formula refers to "A:B", which could mean the sheet named "a:b" or the sheets from A to B"#),
        ("'[1]DATA'!A1", r#"A formula refers to "[1]DATA", which could mean the sheet named "[1]Data" or the sheet "DATA" in another workbook"#),
        ("[1]Data!A1", r#"A formula refers to "[1]Data", which could mean the sheet named "[1]Data" or the sheet "Data" in another workbook"#),
        (
            "'[1]Data:Feb'!A1",
            r#"A formula refers to "[1]Data:Feb", where the sheet name "[1]Data" can be mistaken for part of a range of sheets in another workbook"#,
        ),
        ("'O''Brien:a:c'!A1", r#"A formula refers to "O'Brien:a:c", where the sheet name "O'Brien:a" can be mistaken for part of a range of sheets"#),
        (
            "'[1]Jan:Mar'!A1",
            r#"A formula refers to "[1]Jan:Mar", which could mean the sheet named "[1]Jan:Mar" or a range of sheets in another workbook"#,
        ),
        ("''!A1", "A formula refers to a sheet with no name, which could mean the sheet stored without a name or another reference"),
        ("':a'!A1", r#"A formula refers to ":a", where a sheet stored without a name can be mistaken for part of a range of sheets"#),
        ("'Feb:[1]Data'!A1", r#"A formula refers to "Feb:[1]Data", where the sheet name "[1]Data" can be mistaken for part of a range of sheets"#),
    ] {
        assert_eq!(guard.check(text), Err(format!("{message}{refused}")), "{text}");
    }
    for text in ["\"a:b!A1\"", "Table[[a:b!A1],[Q4]]", "[2]Data!A1", "Data!A1:Data!A2", "#REF!", "'.csv]Name[1]'!A1"] {
        assert!(guard.check(text).is_ok(), "{text}");
    }
}

/// Points imported references (cells, defined names and validations) at the sheets `stored`
/// names were repaired to (`repaired`). No new name is any stored name, so the renames don't
/// chain. A reference naming no stored sheet but a name repair gave (`'Sheet1 (2)'` beside a
/// renamed second `Sheet1`) named no sheet when it was written: it becomes `#REF!` (`#NAME?` for a
/// sheet's defined name, `Sheet1 (2)!Rate`) instead of binding to that sheet. True when one did.
pub(crate) fn follow_sheet_renames(wb: &mut Workbook, stored: &[(usize, &str)], repaired: &[String]) -> bool {
    use gridcraft_core::CellError;
    use gridcraft_formula::{Expr, SheetSel};
    let renames = sheet_renames(stored, repaired);
    let given: Vec<&str> =
        stored.iter().zip(repaired).filter(|((_, old), new)| !old.eq_ignore_ascii_case(new)).map(|(_, new)| new.as_str()).collect();
    if renames.is_empty() && given.is_empty() {
        return false;
    }
    let only_given = |n: &str| given.iter().any(|g| g.eq_ignore_ascii_case(n)) && !stored.iter().any(|(_, s)| s.eq_ignore_ascii_case(n));
    let unbound = std::cell::Cell::new(false);
    wb.rewrite_references(&|_, e| {
        let e = e.map(&mut |x| match x {
            Expr::Ref(r)
                if matches!(&r.sheet, SheetSel::Named(n) if only_given(n))
                    || matches!(&r.sheet, SheetSel::Span(a, b) if !a.starts_with('[') && (only_given(a) || only_given(b))) =>
            {
                unbound.set(true);
                Expr::Error(CellError::Ref)
            }
            Expr::Name(n) if n.rsplit_once('!').is_some_and(|(sheet, _)| only_given(sheet)) => {
                unbound.set(true);
                Expr::Error(CellError::Name)
            }
            other => other,
        });
        renames.iter().fold(e, |e, &(old, new)| gridcraft_formula::adjust::rename_sheet(e, old, new))
    });
    unbound.get()
}

/// A workbook whose file holds no worksheet to show (a chart-only workbook, which Excel opens)
/// gets one empty sheet and a warning, as when an XLSX has none, instead of failing to open.
pub(crate) fn ensure_a_sheet(wb: &mut Workbook, report: &mut ReadReport) {
    if wb.sheets.is_empty() {
        report.warn("the workbook has no worksheets; added an empty sheet");
        wb.sheets.push(Arc::new(Sheet::new("Sheet1")));
    }
}
