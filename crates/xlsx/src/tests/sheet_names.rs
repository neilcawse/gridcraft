//! Sheet names XLSX cannot hold are refused on export instead of breaking formulas on reopen,
//! and repaired on import with the references that name them.

use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_model::{Sheet, Workbook, sheet_name_fault};

use crate::{IoError, read_xlsx, write_xlsx};

fn book(names: &[&str]) -> Workbook {
    let mut wb = Workbook::new();
    wb.sheets = names.iter().map(|n| Arc::new(Sheet::new(*n))).collect();
    wb
}

#[test]
fn unrepresentable_sheet_names_are_refused() {
    let long_a = format!("{}X", "A".repeat(31));
    let long_b = format!("{}Y", "A".repeat(31));
    for names in [vec!["Data", "a/b"], vec![long_a.as_str(), long_b.as_str()], vec!["Data", "data"], vec!["Data", ""]] {
        assert!(matches!(write_xlsx(&book(&names)), Err(IoError::Format(_))), "{names:?}");
    }
    assert!(write_xlsx(&book(&["Data", "Other"])).is_ok());
}

/// The writer is the last line: no reader or command gives a sheet these names, but a workbook
/// built in code that does is refused with the model rule's reason. `History` is a name the
/// file formats allow, so it saves.
#[test]
fn the_writer_refuses_every_name_the_model_rule_forbids() {
    for bad in ["'Quoted", "Quoted'", "a\u{3}b", "a\0b", "a\u{1}b", "a\nb", "a\tb", "a\u{ffff}b"] {
        let fault = sheet_name_fault(bad).unwrap();
        match write_xlsx(&book(&["Data", bad])) {
            Err(IoError::Format(m)) => assert!(m.contains(fault), "{bad:?}: {m}"),
            other => panic!("{bad:?} was not refused: {:?}", other.map(|b| b.len())),
        }
    }
    let (back, _) = read_xlsx(&write_xlsx(&book(&["Data", "History"])).unwrap()).unwrap();
    assert_eq!(back.sheets[1].name, "History");
}

/// A package whose workbook part lists `sheets` (the `name` attribute as it is in the XML, and
/// the worksheet's `sheetData`), with `defined` names.
fn package(sheets: &[(&str, &str)], defined: &str) -> Vec<u8> {
    let list: String =
        sheets.iter().enumerate().map(|(i, (name, _))| format!(r#"<sheet name="{name}" sheetId="{}" r:id="rId{}"/>"#, i + 1, i + 1)).collect();
    let wb = format!(
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{list}</sheets><definedNames>{defined}</definedNames></workbook>"#
    );
    let rels: String = (1..=sheets.len())
        .map(|i| format!(r#"<Relationship Id="rId{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{i}.xml"/>"#))
        .collect();
    let rels =
        format!(r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#);
    let bodies: Vec<(String, String)> = sheets
        .iter()
        .enumerate()
        .map(|(i, (_, data))| {
            let xml = format!(
                r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{data}</sheetData></worksheet>"#
            );
            (format!("xl/worksheets/sheet{}.xml", i + 1), xml)
        })
        .collect();
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", super::CT.as_bytes()),
        ("_rels/.rels", super::ROOT_RELS.as_bytes()),
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
    ];
    parts.extend(bodies.iter().map(|(n, x)| (n.as_str(), x.as_bytes())));
    super::make_zip(&parts)
}

fn formula(wb: &Workbook, a1: &str) -> Option<String> {
    wb.sheets[0].cell(CellRef::parse(a1)?).and_then(|c| c.formula.as_ref()).map(|f| f.text().into_owned())
}

/// The XLSX reader repairs names the formats forbid as the `.xls` and XLSB readers do: one
/// warning, every allowed stored name taken first (the later stored `Q1` keeps its name, so the
/// repaired `Q?1` becomes `Q1 (2)`), and formulas and defined names follow a repaired sheet. The
/// name is an `ST_Xstring` (ECMA-376 Part 1 §18.2.19): a `_x0003_` escape decodes to U+0003,
/// which [MS-XLS] 2.4.28 and [MS-XLSB] 2.4.316 forbid, so it is dropped; an escaped literal
/// `_x0041_` decodes and is kept. A formula spells the sheet as the file does, and follows. A
/// later sheet stored under an allowed name another sheet has is renamed, and references to
/// that name keep reading the first.
#[test]
fn xlsx_sheet_names_the_formats_forbid_are_repaired_and_references_follow() {
    let cell = |r: &str, f: &str| format!(r#"<row r="{}"><c r="{r}"><f>{f}</f><v>0</v></c></row>"#, &r[1..]);
    let main = [
        cell("A1", "'Q?1'!A1"),
        cell("A2", "'''Edge'''!A1"),
        cell("A3", "Data!A1"),
        cell("A4", "SUM('Q?1'!A1,Q1!A1)"),
        cell("A5", "a_x0003_b!A1"),
        cell("A6", "E_x005F_x0041_!A1"),
    ]
    .concat();
    let value = r#"<row r="1"><c r="A1"><v>7</v></c></row>"#;
    let bytes = package(
        &[
            ("Main", &main),
            ("Q?1", value),
            ("'Edge'", value),
            ("a_x0003_b", value),
            ("Data", value),
            ("data", value),
            ("Q1", value),
            ("E_x005F_x0041_", value),
        ],
        r#"<definedName name="Rate">'Q?1'!$A$1</definedName>"#,
    );
    let (wb, report) = read_xlsx(&bytes).unwrap();
    let names: Vec<&str> = wb.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Main", "Q1 (2)", "Edge", "ab", "Data", "data (2)", "Q1", "E_x0041_"]);
    for (i, name) in names.iter().enumerate() {
        assert!(wb.check_read_sheet_name(name, Some(i)).is_ok(), "{name:?}");
    }
    assert_eq!(report.warnings.iter().filter(|w| *w == crate::import_rules::RENAMED).count(), 1, "{:?}", report.warnings);
    let expected =
        [("A1", "'Q1 (2)'!A1"), ("A2", "Edge!A1"), ("A3", "Data!A1"), ("A4", "SUM('Q1 (2)'!A1,'Q1'!A1)"), ("A5", "ab!A1"), ("A6", "E_x0041_!A1")];
    for (a1, text) in expected {
        assert_eq!(formula(&wb, a1).as_deref(), Some(text), "{a1}");
    }
    assert_eq!(wb.names[0].formula, "'Q1 (2)'!$A$1");
    let (back, report) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(back.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), names);
    assert!(!report.warnings.iter().any(|w| w == crate::import_rules::RENAMED), "{:?}", report.warnings);
    for (a1, text) in expected {
        assert_eq!(formula(&back, a1).as_deref(), Some(text), "{a1}");
    }
}

/// A formula naming a sheet the file doesn't have stays unresolved when repair gives another sheet
/// that name: the second `Sheet1` becomes `Sheet1 (2)`, and `'Sheet1 (2)'!A1` (alone, in a range,
/// as a 3-D span's end, a defined name's reference, a sheet's defined name) named no sheet when
/// the file was written, so it reads `#REF!` (`#NAME?` for the name), with one warning, and stays
/// so after a save; references to `Sheet1` still read the first.
#[test]
fn a_reference_to_a_name_only_repair_gave_stays_unresolved() {
    let cell = |r: &str, f: &str| format!(r#"<row r="{}"><c r="{r}"><f>{f}</f><v>0</v></c></row>"#, &r[1..]);
    let main = [
        cell("A1", "'Sheet1 (2)'!A1"),
        cell("A2", "SUM('Sheet1 (2)'!A1:A2)"),
        cell("A3", "SUM('Main:Sheet1 (2)'!A1)"),
        cell("A4", "'Sheet1 (2)'!Rate+1"),
        cell("A5", "Sheet1!A1"),
        cell("A6", "SUM('Sheet1 (3):Main'!A1)"),
        cell("A7", "'[1]Sheet1 (2)'!A1"),
    ]
    .concat();
    let (first, second) = (r#"<row r="1"><c r="A1"><v>7</v></c></row>"#, r#"<row r="1"><c r="A1"><v>99</v></c></row>"#);
    let bytes = package(
        &[("Main", &main), ("Sheet1", first), ("Sheet1", second), ("Sheet1", second)],
        r#"<definedName name="Far">'Sheet1 (2)'!$A$1</definedName>"#,
    );
    let (mut wb, report) = read_xlsx(&bytes).unwrap();
    assert_eq!(wb.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Main", "Sheet1", "Sheet1 (2)", "Sheet1 (3)"]);
    assert_eq!(report.warnings.iter().filter(|w| w.contains("the file doesn't have")).count(), 1, "{:?}", report.warnings);
    let expected = [
        ("A1", "#REF!"),
        ("A2", "SUM(#REF!)"),
        ("A3", "SUM(#REF!)"),
        ("A4", "#NAME?+1"),
        ("A5", "Sheet1!A1"),
        ("A6", "SUM(#REF!)"),
        ("A7", "'[1]Sheet1 (2)'!A1"),
    ];
    for _ in 0..2 {
        for (a1, text) in expected {
            assert_eq!(formula(&wb, a1).as_deref(), Some(text), "{a1}");
        }
        assert_eq!(wb.names[0].formula, "#REF!");
        let report;
        (wb, report) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
        assert!(!report.warnings.iter().any(|w| w.contains("the file doesn't have")), "{:?}", report.warnings);
    }
}

fn control_name_repair_keeps_reference(encoded: &str) {
    let main = format!(r#"<row r="1"><c r="A1"><f>g{encoded}h!A1</f><v>7</v></c></row>"#);
    let data = r#"<row r="1"><c r="A1"><v>7</v></c></row>"#;
    let other = r#"<row r="1"><c r="A1"><v>99</v></c></row>"#;
    let bytes = package(&[("Main", &main), (&format!("g{encoded}h"), data), ("gh", other)], "");
    let (wb, report) = read_xlsx(&bytes).unwrap();
    assert_eq!(report.warnings.iter().filter(|w| *w == crate::import_rules::RENAMED).count(), 1, "{:?}", report.warnings);
    let (back, report) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert!(!report.warnings.iter().any(|w| w == crate::import_rules::RENAMED), "{:?}", report.warnings);
    for book in [&wb, &back] {
        assert_eq!(book.sheets[1].name, "gh (2)");
        assert_eq!(book.sheets[2].name, "gh");
        assert_eq!(formula(book, "A1").as_deref(), Some("'gh (2)'!A1"));
        assert_eq!(book.sheets[1].value(CellRef::new(0, 0)), gridcraft_core::Value::Number(7.0));
        assert_eq!(book.sheets[2].value(CellRef::new(0, 0)), gridcraft_core::Value::Number(99.0));
    }
}

#[test]
fn sheet_name_c0_reference_follows() {
    control_name_repair_keeps_reference("_x0001_");
}

#[test]
fn sheet_name_lf_reference_follows() {
    control_name_repair_keeps_reference("_x000A_");
}

#[test]
fn sheet_name_tab_reference_follows() {
    control_name_repair_keeps_reference("_x0009_");
}

#[test]
fn sheet_name_noncharacters_reference_follows() {
    for encoded in ["_xFFFE_", "_xFFFF_"] {
        control_name_repair_keeps_reference(encoded);
    }
}

fn sheet_qualifier_fixture(sheets: &[&str], refs: &[&str]) -> (Workbook, crate::ReadReport) {
    let main: String = refs.iter().enumerate().map(|(i, f)| format!(r#"<row r="{n}"><c r="A{n}"><f>{f}</f><v>7</v></c></row>"#, n = i + 1)).collect();
    let mut sheet_data = vec![("Main", main.as_str())];
    sheet_data.extend(sheets.iter().copied().map(|n| (n, "")));
    read_xlsx(&package(&sheet_data, "")).unwrap()
}

#[test]
fn sheet_qualifier_prefers_logical_names_across_round_trip() {
    let names = ["Main", "_x0042_", "_x005F_x0042_", "_x005F_x005F_x0042_"];
    let mut wb = book(&names);
    let refs = ["_x0042_!A1", "_x005F_x0042_!A1", "_x005F_x005F_x0042_!A1"];
    for (i, text) in refs.iter().enumerate() {
        wb.sheet_mut(0).unwrap().set_cell(CellRef::new(i as u32, 0), gridcraft_model::Cell::formula(gridcraft_model::Formula::new(text)));
    }
    for _ in 0..2 {
        let (back, report) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
        assert_eq!(back.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), names);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        for (a1, text) in ["A1", "A2", "A3"].into_iter().zip(refs) {
            let (qualifier, _) = gridcraft_core::split_sheet(text);
            assert_eq!(back.sheet_index(qualifier.as_deref().unwrap()), wb.sheet_index(qualifier.as_deref().unwrap()));
            assert_eq!(formula(&back, a1).as_deref(), Some(text));
        }
        wb = back;
    }
}

#[test]
fn sheet_qualifier_uses_raw_fallback_when_no_logical_name_matches() {
    let main = r#"<row r="1"><c r="A1"><f>A_x0042_!A1</f><v>73</v></c></row><row r="2"><c r="A2"><f>AB!A1</f><v>73</v></c></row>"#;
    let target = r#"<row r="1"><c r="A1"><v>73</v></c></row>"#;
    let (wb, report) = read_xlsx(&package(&[("Main", main), ("A_x0042_", target)], "")).unwrap();
    for a1 in ["A1", "A2"] {
        let text = formula(&wb, a1).unwrap();
        let (sheet, addr) = gridcraft_core::split_sheet(&text);
        let bound = wb.sheet(wb.sheet_index(sheet.as_deref().unwrap()).unwrap()).unwrap();
        assert_eq!(bound.value(CellRef::parse(addr).unwrap()), gridcraft_core::Value::Number(73.0));
    }
    assert_eq!(report.warnings, ["no styles part"]);
}

#[test]
fn sheet_name_limit_counts_utf16_units_and_repairs_at_a_scalar_boundary() {
    let astral = "𝄞".repeat(15);
    let full = "𝄞".repeat(16);
    let edge = format!("{astral}X");
    let cut_inside_pair = format!("{astral}𝄞X");
    assert_eq!(sheet_name_fault(&edge), None);
    assert!(sheet_name_fault(&full).is_some());
    assert!(write_xlsx(&book(&[&full])).is_err());
    let (wb, report) = read_xlsx(&package(&[(&edge, ""), (&cut_inside_pair, "")], "")).unwrap();
    assert_eq!(wb.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), [edge.as_str(), astral.as_str()]);
    assert!(report.warnings.iter().any(|w| w == crate::import_rules::RENAMED));
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(back.sheets[1].name, astral);
}

#[test]
fn sheet_qualifier_3d_collision_is_unresolved() {
    let (wb, report) = sheet_qualifier_fixture(&["Jan", "Feb", "Jan:Feb"], &["IFERROR('JAN:Feb'!A1,0)"]);
    assert_eq!(formula(&wb, "A1").as_deref(), Some("IFERROR(#REF!,0)"));
    let warning = r#"A formula refers to "JAN:Feb", which could mean the sheet named "JAN:Feb" (now "JanFeb") or the sheets from JAN to Feb. GridCraft replaced that reference with #REF!."#;
    assert_eq!(report.warnings.iter().filter(|w| *w == warning).count(), 1, "{:?}", report.warnings);
    assert!(!report.warnings.iter().any(|w| w.contains("qualifier") || w.contains("3-D")), "{:?}", report.warnings);
}

#[test]
fn sheet_qualifier_3d_single_resolution_follows() {
    let (wb, _) = sheet_qualifier_fixture(&["Jan:Feb"], &["SUM('Jan:Feb'!A1)"]);
    assert_eq!(formula(&wb, "A1").as_deref(), Some("SUM(JanFeb!A1)"));
    let (wb, report) = sheet_qualifier_fixture(&["J_x0061_n", "Feb"], &["SUM('J_x0061_n:Feb'!A1)"]);
    assert_eq!(formula(&wb, "A1").as_deref(), Some("SUM(Jan:Feb!A1)"));
    assert!(!report.warnings.iter().any(|w| w.contains("could mean")), "{:?}", report.warnings);
}

/// A workbook whose names are all allowed reads with no rename and no warning, `History`
/// included.
#[test]
fn xlsx_allowed_sheet_names_are_kept_without_a_warning() {
    let bytes = package(&[("History", ""), ("Q1", ""), ("it's", "")], "");
    let (wb, report) = read_xlsx(&bytes).unwrap();
    assert_eq!(wb.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["History", "Q1", "it's"]);
    assert!(!report.warnings.iter().any(|w| w == crate::import_rules::RENAMED), "{:?}", report.warnings);
}

/// A saved sheet keeps its `sheetId`; a copied or new sheet gets one no other sheet asks for.
#[test]
fn sheet_ids_survive_a_save() {
    let mut wb = book(&["A", "B", "C", "D"]);
    for (sheet, id) in wb.sheets.iter_mut().zip([3, 7, 0, 3]) {
        Arc::make_mut(sheet).file_id = id;
    }
    let (read, _) = crate::read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    let ids: Vec<u32> = read.sheets.iter().map(|s| s.file_id).collect();
    assert_eq!(ids, [3, 7, 1, 2]);
    let (again, _) = crate::read_xlsx(&write_xlsx(&read).unwrap()).unwrap();
    assert_eq!(again.sheets.iter().map(|s| s.file_id).collect::<Vec<_>>(), ids);
}

/// A name of spaces only is one Excel takes (and writes): it is read as it is, so the sheet
/// after it that the file calls `Sheet2` keeps that name instead of becoming `Sheet2 (2)`.
#[test]
fn space_only_sheet_names_survive_a_read() {
    let wb = book(&["Data", " ", "Sheet2"]);
    let (read, report) = crate::read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    let names: Vec<&str> = read.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Data", " ", "Sheet2"]);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

/// Repairing repeated names takes one set lookup per candidate, so thousands of sheets sharing
/// a name are renamed without rescanning the workbook for every suffix tried.
#[test]
fn repeated_sheet_names_are_repaired_without_rescans() {
    let mut names = crate::read::SheetNames::default();
    assert_eq!(names.unique("Data", 0), "Data");
    assert_eq!(names.unique("data", 1), "data (2)");
    assert_eq!(names.unique("", 2), "Sheet3");
    assert_eq!(names.unique("Data (3)", 3), "Data (3)");
    for i in 4..100_000 {
        assert_eq!(names.unique("Data", i), format!("Data ({i})"));
    }
}
