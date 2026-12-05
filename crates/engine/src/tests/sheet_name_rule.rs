//! One sheet-name rule on every path that names a sheet: commands (desktop, web, MCP and API
//! all run `home.insertSheet` and `sheet.rename`) refuse what the model rule forbids, and a
//! GridCraft JSON file's forbidden names are repaired on open as every other reader repairs them.

use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_model::{Cell, DefinedName, Formula, Sheet, Workbook};
use serde_json::json;

use super::s;
use crate::io::{open_bytes, save_bytes};

/// What the model rule forbids when a person names a sheet: the formats' rule (controls,
/// punctuation, end apostrophes, blank, too long) and the reserved `History`.
const FORBIDDEN: [&str; 12] =
    ["a\u{3}b", "a\0b", "a\u{1}b", "a\t", "\na", "a\r", "a\u{ffff}b", "'Edge", "Edge'", "a:b", "History", "1234567890123456789012345678901x"];

#[test]
fn creating_or_renaming_a_sheet_refuses_what_the_rule_forbids_with_its_message() {
    let mut s = s();
    for bad in FORBIDDEN {
        let expected = s.doc().unwrap().wb.check_sheet_name(bad, None).unwrap_err();
        let err = s.execute("home.insertSheet", json!({"name": bad})).unwrap_err().to_string();
        assert!(err.contains(&expected), "insert {bad:?}: {err}");
        let err = s.execute("sheet.rename", json!({"sheet": 0, "name": bad})).unwrap_err().to_string();
        assert!(err.contains(&expected), "rename {bad:?}: {err}");
    }
    let wb = &s.doc().unwrap().wb;
    assert_eq!(wb.sheets.iter().map(|sh| sh.name.as_str()).collect::<Vec<_>>(), ["Sheet1"], "nothing was created or renamed");
    s.execute("home.insertSheet", json!({"name": "it's"})).unwrap();
    s.execute("sheet.rename", json!({"sheet": 0, "name": "Q1 2026"})).unwrap();
}

#[test]
fn interactive_astral_sheet_names_and_copy_obey_the_utf16_limit() {
    let mut s = s();
    let base = "𝄞".repeat(15);
    let fits = format!("{base}X");
    let too_long = format!("{base}𝄞");
    assert!(s.execute("home.insertSheet", json!({"name": too_long})).is_err());
    assert!(s.execute("sheet.rename", json!({"sheet": 0, "name": too_long})).is_err());
    s.execute("sheet.rename", json!({"sheet": 0, "name": fits})).unwrap();
    s.execute("sheet.move", json!({"sheet": 0, "to": 1, "copy": true})).unwrap();
    let wb = &s.doc().unwrap().wb;
    assert_eq!(wb.sheets[0].name, fits);
    assert_eq!(wb.sheets[1].name, format!("{} (2)", "𝄞".repeat(13)));
    assert!(save_bytes(wb, "book.xlsx").is_ok());
}

#[test]
fn analysis_new_sheet_refuses_trailing_control() {
    let mut s = s();
    s.execute("range.setValues", json!({"range": "A1", "values": [[1], [2], [4], [7], [3], [5]]})).unwrap();
    let bad = "Report\t";
    let expected = s.doc().unwrap().wb.check_sheet_name(bad, None).unwrap_err();
    let err = s.execute("data.analysisToolPak", json!({"tool": "histogram", "range": "Sheet1!A1:A6", "newSheet": bad})).unwrap_err().to_string();
    assert!(err.contains(&expected), "{err}");
    assert_eq!(s.doc().unwrap().wb.sheets.len(), 1);
}

/// A GridCraft JSON workbook written with names the formats forbid (by an older build, or by
/// hand) opens with them repaired, one warning, and the formulas and defined names that name a
/// repaired sheet following it; it then saves as XLSX.
#[test]
fn a_json_workbook_with_forbidden_sheet_names_opens_repaired_with_references_following() -> Result<(), Box<dyn std::error::Error>> {
    let mut saved = Workbook::new();
    saved.sheets = ["Main", "Q?1", "'Edge'", "a\u{3}b", "Data", "data", "Q1"].map(|n| Arc::new(Sheet::new(n))).to_vec();
    let main = Arc::make_mut(&mut saved.sheets[0]);
    for (a1, f) in [("A1", "'Q?1'!A1"), ("A2", "'''Edge'''!A1"), ("A3", "Data!A1")] {
        main.set_cell(CellRef::parse(a1).ok_or(a1)?, Cell::formula(Formula::new(f)));
    }
    saved.names.push(DefinedName {
        name: "Rate".into(),
        scope: None,
        formula: "'Q?1'!$A$1".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    let (wb, warnings) = open_bytes("book.json", &save_bytes(&saved, "book.json")?)?;
    let names: Vec<&str> = wb.sheets.iter().map(|sh| sh.name.as_str()).collect();
    assert_eq!(names, ["Main", "Q1 (2)", "Edge", "ab", "Data", "data (2)", "Q1"]);
    assert_eq!(warnings.iter().filter(|w| w.contains("sheet names were shortened or renamed")).count(), 1, "{warnings:?}");
    let text = |a1: &str| wb.sheets[0].cell(CellRef::parse(a1)?).and_then(|c| c.formula.as_ref()).map(|f| f.text().into_owned());
    assert_eq!([text("A1"), text("A2"), text("A3")].map(Option::unwrap_or_default), ["'Q1 (2)'!A1", "Edge!A1", "Data!A1"]);
    assert_eq!(wb.names[0].formula, "'Q1 (2)'!$A$1");
    save_bytes(&wb, "book.xlsx")?;
    // Re-saving the repaired workbook as JSON is idempotent.
    let (back, warnings) = open_bytes("book.json", &save_bytes(&wb, "book.json")?)?;
    assert_eq!(back.sheets.iter().map(|sh| sh.name.as_str()).collect::<Vec<_>>(), names);
    assert_eq!(back.names[0].formula, wb.names[0].formula);
    assert!(warnings.is_empty(), "{warnings:?}");
    Ok(())
}

/// A GridCraft JSON workbook holding two sheets named `Sheet1` opens with the second repaired to
/// `Sheet1 (2)`; a formula and a defined name that named `'Sheet1 (2)'` named no sheet when they
/// were written, so they read `#REF!` with one warning instead of binding to the repaired sheet.
#[test]
fn a_json_reference_to_a_name_only_repair_gave_stays_unresolved() -> Result<(), Box<dyn std::error::Error>> {
    let mut saved = Workbook::new();
    saved.sheets = ["Main", "Sheet1", "Sheet1"].map(|n| Arc::new(Sheet::new(n))).to_vec();
    let main = Arc::make_mut(&mut saved.sheets[0]);
    for (a1, f) in [("A1", "'Sheet1 (2)'!A1"), ("A2", "Sheet1!A1"), ("A3", "SUM('[1]Main:Sheet1 (2)'!A1)")] {
        main.set_cell(CellRef::parse(a1).ok_or(a1)?, Cell::formula(Formula::new(f)));
    }
    saved.names.push(DefinedName {
        name: "Far".into(),
        scope: None,
        formula: "'Sheet1 (2)'!$A$1".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    let (wb, warnings) = open_bytes("book.json", &save_bytes(&saved, "book.json")?)?;
    assert_eq!(wb.sheets.iter().map(|sh| sh.name.as_str()).collect::<Vec<_>>(), ["Main", "Sheet1", "Sheet1 (2)"]);
    assert_eq!(warnings.iter().filter(|w| *w == gridcraft_xlsx::REPAIRED_ONLY).count(), 1, "{warnings:?}");
    let text = |a1: &str| wb.sheets[0].cell(CellRef::parse(a1)?).and_then(|c| c.formula.as_ref()).map(|f| f.text().into_owned());
    assert_eq!([text("A1"), text("A2"), text("A3")].map(Option::unwrap_or_default), ["#REF!", "Sheet1!A1", "SUM('[1]Main:Sheet1 (2)'!A1)"]);
    assert_eq!(wb.names[0].formula, "#REF!");
    Ok(())
}
