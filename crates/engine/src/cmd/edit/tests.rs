use super::*;

#[test]
fn clear_commands_keep_their_existing_styled_line_results() {
    use gridcraft_model::{Cell, LineInfo, NumFmt, StyleId};

    let at = CellRef::new(1, 1);
    for is_row in [false, true] {
        for has_value in [false, true] {
            for command in ["edit.clearFormats", "edit.clearContents", "edit.clearAll"] {
                let mut session = Session::new();
                session.new_workbook();
                let wb = std::sync::Arc::make_mut(&mut session.doc_mut().unwrap().wb);
                let inherited = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("0.00"));
                let individual = wb.styles.derive(StyleId::DEFAULT, |s| s.font.bold = true);
                let sheet = wb.sheet_mut(0).unwrap();
                let info = LineInfo { style: Some(inherited), ..Default::default() };
                if is_row {
                    sheet.rows.insert(at.row, info);
                } else {
                    sheet.cols.insert(at.col, info);
                }
                let start_style = if has_value { StyleId::DEFAULT } else { individual };
                let start_value = if has_value { Value::Number(42.0) } else { Value::Empty };
                sheet.set_cell(at, Cell::styled(start_value, start_style));

                session.execute(command, json!({"range": "B2"})).unwrap();
                let sheet = session.doc().unwrap().wb.sheet(0).unwrap();
                let (style, stored, value) = match (command, has_value) {
                    ("edit.clearFormats", true) => (StyleId::DEFAULT, true, Value::Number(42.0)),
                    ("edit.clearContents", false) => (individual, true, Value::Empty),
                    _ => (inherited, false, Value::Empty),
                };
                assert_eq!(sheet.style_id(at), style, "{command}: row={is_row}, valued={has_value}");
                assert_eq!(sheet.cells.get(at).is_some(), stored, "{command}: row={is_row}, valued={has_value}");
                assert_eq!(sheet.value(at), value, "{command}: row={is_row}, valued={has_value}");
            }
        }
    }
}

#[test]
fn undo_clear_formats_restores_an_imported_normal_blank() {
    use gridcraft_model::{Cell, LineInfo, StyleId, Workbook};

    let at = CellRef::new(1, 1);
    let mut wb = Workbook::new();
    let inherited = wb.styles.derive(StyleId::DEFAULT, |s| s.font.bold = true);
    let sh = wb.sheet_mut(0).unwrap();
    sh.cols.insert(at.col, LineInfo { style: Some(inherited), ..Default::default() });
    sh.set_cell(at, Cell::default());
    let bytes = gridcraft_xlsx::write_xlsx(&wb).unwrap();
    let mut session = Session::new();
    session.execute("file.open", json!({"name": "blank.xlsx", "base64": crate::io::base64_encode(&bytes)})).unwrap();
    let record = |session: &Session| session.doc().unwrap().wb.sheet(0).unwrap().cells.get(at).cloned();
    let imported = record(&session).expect("XLSX open retains the explicit blank");
    assert!(imported.is_blank());
    session.execute("edit.clearFormats", json!({"range": "B2"})).unwrap();
    let sh = session.doc().unwrap().wb.sheet(0).unwrap();
    assert!(sh.cells.get(at).is_none());
    assert!(session.doc().unwrap().wb.styles.get(sh.style_id(at)).font.bold);
    session.execute("edit.undo", json!({})).unwrap();
    assert_eq!(record(&session), Some(imported));
}

/// Commands that leave formats alone keep an empty Normal record that overrides its column
/// format: Clear Contents, Paste Special Values or Formulas of an empty cell and Fill Without
/// Formatting from one.
#[test]
fn format_keeping_commands_leave_an_explicit_normal_blank() {
    use gridcraft_model::{Cell, LineInfo, NumFmt, StyleId};

    let at = CellRef::new(1, 1);
    let commands = [
        ("edit.clearContents", json!({"range": "B2"})),
        ("edit.pasteSpecial", json!({"what": "values", "at": "B2"})),
        ("edit.pasteSpecial", json!({"what": "formulas", "at": "B2"})),
        ("edit.pasteSpecial", json!({"what": "valuesAndNumberFormats", "at": "B2"})),
        ("edit.autoFill", json!({"source": "B1", "target": "B1:B2", "mode": "values"})),
    ];
    let mut changed = Vec::new();
    for (command, params) in commands {
        let mut session = Session::new();
        session.new_workbook();
        let wb = std::sync::Arc::make_mut(&mut session.doc_mut().unwrap().wb);
        let inherited = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("0.00"));
        let sheet = wb.sheet_mut(0).unwrap();
        sheet.cols.insert(at.col, LineInfo { style: Some(inherited), ..Default::default() });
        sheet.set_cell(at, Cell::default());
        assert!(sheet.cells.get(at).is_some());
        if command == "edit.pasteSpecial" {
            session.execute("edit.copy", json!({"range": "D5"})).unwrap();
        }
        session.execute(command, params.clone()).unwrap();
        let sheet = session.doc().unwrap().wb.sheet(0).unwrap();
        if sheet.cells.get(at) != Some(&Cell::default()) || sheet.style_id(at) != StyleId::DEFAULT {
            changed.push(format!("{command} {params}"));
        }
    }
    assert!(changed.is_empty(), "these commands changed the cell's format: {changed:?}");
}

/// Sheet1 and Sheet2 with a workbook range name, a name scoped to each sheet, a constant, a
/// formula and a hidden name.
fn go_to_workbook() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.insertSheet", json!({"name": "Sheet2"})).unwrap();
    s.execute("selection.set", json!({"sheet": 0})).unwrap();
    let define = |s: &mut Session, name: &str, refers: &str, scope: &str| {
        s.execute("formulas.defineName", json!({"name": name, "refersTo": refers, "scope": scope})).unwrap();
    };
    define(&mut s, "Price", "=Sheet1!$B$2:$B$5", "Workbook");
    define(&mut s, "type", "=Sheet1!$D$2:$D$5", "Workbook");
    define(&mut s, "Areas", "=Sheet1!$A$1,Sheet1!$C$3:$C$4", "Workbook");
    define(&mut s, "Local", "=Sheet2!$C$3", "Sheet2");
    define(&mut s, "Own", "=Sheet1!$E$1", "Sheet1");
    define(&mut s, "Rate", "=0.07", "Workbook");
    define(&mut s, "Total", "=SUM(Sheet1!$B$2:$B$5)", "Workbook");
    let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
    wb.names.push(gridcraft_model::DefinedName {
        name: "Secret".into(),
        scope: None,
        formula: "Sheet1!$Z$9".into(),
        comment: String::new(),
        hidden: true,
        uid: Default::default(),
        legacy_grid: false,
    });
    s
}

/// "The Go to popup window shows named ranges on every worksheet in your workbook." Names
/// that are not ranges, and hidden names, are not listed.
#[test]
fn go_to_lists_the_named_ranges_of_every_sheet() {
    let mut s = go_to_workbook();
    let list = s.execute("edit.goTo", json!({"list": true})).unwrap();
    assert_eq!(list["names"], json!(["Areas", "Own", "Price", "Sheet2!Local", "type"]), "{list}");
    assert_eq!(list["recent"], json!([]), "{list}");
    // Seen from Sheet2, its own name is bare and Sheet1's is qualified.
    s.execute("selection.set", json!({"sheet": 1})).unwrap();
    let list = s.execute("edit.goTo", json!({"list": true})).unwrap();
    assert_eq!(list["names"], json!(["Areas", "Local", "Price", "Sheet1!Own", "type"]), "{list}");
}

/// Thousands of names that alias other names are listed with one lookup per alias, not a scan of
/// every name for each; aliases resolve through the chain like a single name does.
#[test]
fn go_to_lists_many_aliases_and_follows_them() {
    let mut s = go_to_workbook();
    let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
    let alias = |name: String, formula: String| gridcraft_model::DefinedName {
        name,
        scope: None,
        formula,
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    };
    wb.names.push(alias("Chain0".into(), "Areas".into()));
    for i in 1..20_000 {
        wb.names.push(alias(format!("Chain{i}"), format!("Chain{},price", i - 1)));
    }
    let list = s.execute("edit.goTo", json!({"list": true})).unwrap();
    let names: Vec<&str> = list["names"].as_array().unwrap().iter().filter_map(|n| n.as_str()).collect();
    // Chain0..Chain6 are within the name depth Go To follows; longer chains are not ranges.
    for i in 0..7 {
        assert!(names.contains(&format!("Chain{i}").as_str()), "Chain{i} in {names:?}");
    }
    assert!(!names.contains(&"Chain7"), "{names:?}");
    let out = s.execute("edit.goTo", json!({"reference": "chain1"})).unwrap();
    assert_eq!(out["selection"], "A1,C3:C4,B2:B5", "{out}");
}

#[test]
fn go_to_a_name_scoped_to_another_sheet_goes_to_that_sheet() {
    let mut s = go_to_workbook();
    let out = s.execute("edit.goTo", json!({"reference": "Sheet2!Local"})).unwrap();
    assert_eq!(out["selection"], "C3", "{out}");
    assert_eq!(s.doc().unwrap().wb.active_sheet(), 1);
    // A name of several areas selects all of them.
    let out = s.execute("edit.goTo", json!({"reference": "Areas"})).unwrap();
    assert_eq!(out["selection"], "A1,C3:C4", "{out}");
    assert_eq!(s.doc().unwrap().wb.active_sheet(), 0);
}

/// A name matches in any case and any script, as a formula matches it.
#[test]
fn go_to_matches_a_sheet_name_in_any_case() {
    let mut s = go_to_workbook();
    s.execute("formulas.defineName", json!({"name": "Größe", "refersTo": "=Sheet2!$D$4", "scope": "Sheet2"})).unwrap();
    s.execute("formulas.defineName", json!({"name": "GRÖSSE", "refersTo": "=Sheet1!$F$6", "scope": "Workbook"})).unwrap();
    let out = s.execute("edit.goTo", json!({"reference": "Sheet2!GRÖSSE"})).unwrap();
    assert_eq!(out["selection"], "D4", "{out}");
    // Seen from Sheet2, its own name hides the workbook name it shares.
    let list = s.execute("edit.goTo", json!({"list": true})).unwrap();
    assert_eq!(list["names"], json!(["Areas", "Größe", "Local", "Price", "Sheet1!Own", "type"]), "{list}");
}

/// "You can enter multiple named ranges or cell references in the Reference box. Separating
/// each with a comma ... Excel will highlight all the ranges."
#[test]
fn go_to_selects_every_reference_and_name_in_a_list() {
    let mut s = go_to_workbook();
    let out = s.execute("edit.goTo", json!({"reference": "B14:C22,F19:G30,H21:H29"})).unwrap();
    assert_eq!(out["selection"], "B14:C22,F19:G30,H21:H29", "{out}");
    let out = s.execute("edit.goTo", json!({"reference": "Price, Type"})).unwrap();
    assert_eq!(out["selection"], "B2:B5,D2:D5", "{out}");
    let out = s.execute("edit.goTo", json!({"reference": "Sheet2!$A$1,Sheet2!B2"})).unwrap();
    assert_eq!(out["selection"], "A1,B2", "{out}");
    assert_eq!(s.doc().unwrap().wb.active_sheet(), 1);
    // Areas on two sheets, and a part that is not a reference, leave the selection alone.
    for bad in ["A1,Sheet1!B2", "A1,Rate", "A1,", "Total"] {
        assert!(s.execute("edit.goTo", json!({"reference": bad})).is_err(), "{bad}");
        assert_eq!(s.doc().unwrap().selection.a1(), "A1,B2", "{bad}");
    }
}

#[test]
fn go_to_reads_the_parts_of_a_long_reference_one_at_a_time() {
    let mut parts = reference_parts("A1, 'Q1, Q2'!B2,SUM(C3,D4)");
    assert_eq!(parts.next(), Some("A1"));
    assert_eq!(parts.next(), Some("'Q1, Q2'!B2"));
    assert_eq!(parts.next(), Some("SUM(C3,D4)"));
    assert_eq!(parts.next(), None);
    assert_eq!(reference_parts("").collect::<Vec<_>>(), vec![""]);
    let mut s = go_to_workbook();
    let err = s.execute("edit.goTo", json!({"reference": "A1,".repeat(GO_TO_MAX_AREAS + 1)})).unwrap_err();
    assert!(err.to_string().contains("at most"), "{err}");
    let bad = format!("Total{}", ",".repeat(1_000_000));
    assert!(s.execute("edit.goTo", json!({"reference": bad})).is_err());
}

/// "The Go to box keeps track of ranges as you enter them, and you can return to any of them."
#[test]
fn go_to_keeps_the_references_entered_newest_first() {
    let mut s = go_to_workbook();
    s.execute("edit.goTo", json!({"reference": "B14:C22,F19:G30", "record": true})).unwrap();
    s.execute("edit.goTo", json!({"reference": "Sheet2!A5", "record": true})).unwrap();
    // Names are listed already; a call without `record` (the Name Box) is not kept.
    s.execute("edit.goTo", json!({"reference": "Price", "record": true})).unwrap();
    s.execute("edit.goTo", json!({"reference": "Z9"})).unwrap();
    s.execute("edit.goTo", json!({"reference": "b14:c22,f19:g30", "record": true})).unwrap();
    let list = s.execute("edit.goTo", json!({"list": true})).unwrap();
    assert_eq!(list["recent"], json!(["Sheet1!B14:C22,Sheet1!F19:G30", "Sheet2!A5"]), "{list}");
    // Going back from Sheet2 to a recent reference returns to its sheet.
    s.execute("selection.set", json!({"sheet": 1})).unwrap();
    let out = s.execute("edit.goTo", json!({"reference": "Sheet1!B14:C22,Sheet1!F19:G30", "record": true})).unwrap();
    assert_eq!(out["selection"], "B14:C22,F19:G30", "{out}");
    assert_eq!(s.doc().unwrap().wb.active_sheet(), 0);
    for i in 0..GO_TO_RECENT + 2 {
        s.execute("edit.goTo", json!({"reference": format!("A{}", i + 1), "record": true})).unwrap();
    }
    let list = s.execute("edit.goTo", json!({"list": true})).unwrap();
    assert_eq!(list["recent"].as_array().map(Vec::len), Some(GO_TO_RECENT), "{list}");
    assert_eq!(list["recent"][0], format!("Sheet1!A{}", GO_TO_RECENT + 2), "{list}");
}

#[test]
fn cell_set_cuts_text_to_32767_characters() {
    // Excel cuts a 40,000-character entry to 32,767; a formula is left alone.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "é".repeat(40_000)})).unwrap();
    s.execute("cell.set", json!({"cell": "A2", "input": "=LEN(A1)"})).unwrap();
    // An apostrophe prefix isn't text, and a text-formatted cell takes `=` as text.
    s.execute("cell.set", json!({"cell": "B1", "input": format!("'{}", "x".repeat(40_000))})).unwrap();
    s.execute("home.numberFormat", json!({"range": "C1", "code": "@"})).unwrap();
    s.execute("cell.set", json!({"cell": "C1", "input": format!("={}", "x".repeat(40_000))})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap()["value"].clone();
    for at in ["B1", "C1"] {
        assert_eq!(get(&mut s, at).as_str().map(|t| t.chars().count()), Some(32_767), "{at}");
    }
    assert_eq!(get(&mut s, "A1").as_str().map(|t| t.chars().count()), Some(32_767));
    assert_eq!(get(&mut s, "A2"), json!(32767.0));
    s.execute("cell.set", json!({"cell": "D1", "input": "😀".repeat(16_384)})).unwrap();
    assert_eq!(get(&mut s, "D1").as_str().map(|t| t.encode_utf16().count()), Some(32_766));
}

#[test]
fn cell_set_takes_numbers_for_input_and_value() {
    // #697: a JSON number for `input` used to clear the cell instead of entering it.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": 123.5})).unwrap();
    s.execute("cell.set", json!({"cell": "A2", "value": 77})).unwrap();
    s.execute("cell.set", json!({"cell": "A3", "input": true})).unwrap();
    s.execute("cell.set", json!({"cell": "A4", "input": "=A1+A2"})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "A1")["value"], json!(123.5));
    assert_eq!(get(&mut s, "A2")["value"], json!(77.0));
    assert_eq!(get(&mut s, "A3")["value"], json!(true));
    assert_eq!(get(&mut s, "A4")["value"], json!(200.5));
    assert!(s.execute("cell.set", json!({"cell": "A5"})).is_err());
}

/// Every string in `values` went through typed input, read with en-US rules, in silence: a
/// caller sending "05.04.2026" from a dd.mm.yyyy export stored 4 May, "2.500" became 2.5 and
/// "4.25 %" became a percentage (#2255). `parse: false` stores a string as the text it is.
#[test]
fn set_values_can_store_strings_as_the_text_they_are() {
    let mut s = Session::new();
    s.new_workbook();
    let strings = ["05.04.2026", "02/11/2026", "2.500", "4.25 %", "=1+1", "'keep"];
    let row: Vec<Json> = strings.iter().map(|v| json!(v)).collect();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();

    // The default is unchanged: slash dates are month-first, the thousands separator is a decimal
    // point. A dot is not a date separator in en-US, so "05.04.2026" stays text.
    s.execute("range.setValues", json!({"range": "A1", "values": [row.clone()]})).unwrap();
    assert_eq!(get(&mut s, "A1")["value"], json!("05.04.2026"), "en-US reads no dot dates");
    assert_eq!(get(&mut s, "B1")["text"], "2/11/2026", "mm/dd/yyyy read month-first");
    assert_eq!(get(&mut s, "C1")["value"], json!(2.5), "\"2.500\" read as a decimal");
    assert_eq!(get(&mut s, "D1")["value"], json!(0.0425), "\"4.25 %\" read as a percentage");

    // With `parse: false` each string is the text it was given, and a formula is still a
    // formula.
    s.execute("range.setValues", json!({"range": "A3", "parse": false, "values": [row.clone()]})).unwrap();
    for (i, want) in strings.iter().enumerate() {
        let cell = format!("{}3", (b'A' + i as u8) as char);
        let got = get(&mut s, &cell);
        if *want == "=1+1" {
            assert_eq!(got["value"], json!(2.0), "{cell} is still a formula: {got}");
            assert_eq!(got["formula"], "=1+1", "{got}");
        } else {
            assert_eq!(got["value"], json!(*want), "{cell} is the text it was given: {got}");
            assert!(got["formula"].is_null(), "{cell} is not a formula: {got}");
        }
    }
    // Numbers and booleans are untouched either way.
    s.execute("range.setValues", json!({"range": "A5", "parse": false, "values": [[12.5, true, null]]})).unwrap();
    assert_eq!(get(&mut s, "A5")["value"], json!(12.5));
    assert_eq!(get(&mut s, "B5")["value"], json!(true));
    assert_eq!(get(&mut s, "C5")["text"], "");
    // `parse` is a flag, and anything else is a usage error rather than a quiet default.
    s.execute("range.setValues", json!({"range": "A7", "parse": true, "values": [["2.500"]]})).unwrap();
    assert_eq!(get(&mut s, "A7")["value"], json!(2.5));
    assert!(s.execute("range.setValues", json!({"range": "A8", "parse": "no", "values": [["x"]]})).is_err());
    assert!(s.execute("range.setValues", json!({"range": "A8", "parse": 0, "values": [["x"]]})).is_err());
    // A line break still turns on Wrap Text.
    s.execute("range.setValues", json!({"range": "A9", "parse": false, "values": [["one\ntwo"]]})).unwrap();
    // Text stored as given still stops at Excel's 32,767-character cell limit.
    let long = "x".repeat(40_000);
    s.execute("range.setValues", json!({"range": "A10", "parse": false, "values": [[long]]})).unwrap();
    let len = s.doc().unwrap().wb.active().unwrap().cell(CellRef::parse("A10").unwrap()).map(|c| c.value.as_text().map(|t| t.chars().count()));
    assert_eq!(len.flatten(), Some(32_767));
    s.execute("range.setValues", json!({"range": "B10", "parse": false, "values": [["😀".repeat(16_384)]]})).unwrap();
    let emoji_len =
        s.doc().unwrap().wb.active().unwrap().cell(CellRef::parse("B10").unwrap()).map(|c| c.value.as_text().map(|t| t.encode_utf16().count()));
    assert_eq!(emoji_len.flatten(), Some(32_766));
    assert_eq!(get(&mut s, "A9")["value"], json!("one\ntwo"));
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    assert!(d.wb.styles.get(sh.style_id(CellRef::parse("A9").unwrap())).align.wrap);
}

/// The result names the strings typed input read as something else, so a script notices without
/// reading the file back (#2255). A formula and a leading apostrophe are not conversions.
#[test]
fn set_values_reports_the_strings_typed_input_read() {
    let mut s = Session::new();
    s.new_workbook();
    let row = json!(["05.04.2026", "02/11/2026", "2.500", "4.25 %", "=1+1", "'keep"]);
    let r = s.execute("range.setValues", json!({"range": "A1", "values": [row.clone()]})).unwrap();
    assert_eq!(r["cells"], 6, "{r}");
    assert_eq!(r["convertedCount"], 3, "{r}");
    assert_eq!(r["converted"][0], json!({"cell": "B1", "input": "02/11/2026", "stored": "2/11/2026"}), "{r}");
    assert_eq!(r["converted"][1], json!({"cell": "C1", "input": "2.500", "stored": "2.5"}), "{r}");
    assert_eq!(r["converted"][2], json!({"cell": "D1", "input": "4.25 %", "stored": "4.25%"}), "{r}");
    // The report is a diagnostic, not a second copy of the data: a long input is cut.
    let long = s.execute("range.setValues", json!({"range": "J1", "values": [["9".repeat(100)]]})).unwrap();
    assert_eq!(long["convertedCount"], 1, "{long}");
    let input = long["converted"][0]["input"].as_str().unwrap_or_default();
    assert_eq!(input.chars().count(), 33, "32 characters and the ellipsis: {input}");
    assert!(input.ends_with('…'), "{input}");
    // Nothing is read with `parse: false`, so nothing is reported.
    let verbatim = s.execute("range.setValues", json!({"range": "A3", "parse": false, "values": [row]})).unwrap();
    assert_eq!(verbatim["convertedCount"], 0, "{verbatim}");
    assert_eq!(verbatim["converted"], json!([]), "{verbatim}");
}

/// An empty string clears the cell with `parse: false` too, as `null` and the default path do: a
/// script clearing cells with "" must not leave cells `COUNTA` counts.
#[test]
fn set_values_parse_false_clears_an_empty_string() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1:B1", "values": [["keep", "keep"]]})).unwrap();
    s.execute("home.bold", json!({"range": "A1"})).unwrap();
    s.execute("range.setValues", json!({"range": "A1", "parse": false, "values": [["", ""]]})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "A1")["type"], "empty");
    assert_eq!(get(&mut s, "B1")["type"], "empty");
    let d = s.doc().unwrap();
    let sh = d.wb.sheet(0).unwrap();
    assert!(d.wb.styles.get(sh.style_id(CellRef::parse("A1").unwrap())).font.bold, "clearing with \"\" keeps the formatting");
    assert_eq!(s.execute("formulas.evaluate", json!({"formula": "=COUNTA(A1:B1)"})).unwrap(), json!(0.0));
}

/// The text `parse: false` stores is still text after the workbook is saved and reopened, and the
/// default's reading of a date survives as a date (#2255).
#[test]
fn set_values_text_survives_an_xlsx_roundtrip() {
    let mut s = Session::new();
    s.new_workbook();
    let values = json!([["05.04.2026", "2.500", "4.25 %", "=1+1", 3, true]]);
    s.execute("range.setValues", json!({"range": "A1", "parse": false, "values": values})).unwrap();
    s.execute("range.setValues", json!({"range": "A3", "values": [["05/04/2026"]]})).unwrap();
    let bytes = crate::io::save_bytes(&s.doc().unwrap().wb, "book.xlsx").unwrap();
    let (wb, _) = crate::io::open_bytes("book.xlsx", &bytes).unwrap();
    let sh = wb.sheet(0).unwrap();
    for (col, want) in [(0, "05.04.2026"), (1, "2.500"), (2, "4.25 %")] {
        assert_eq!(sh.value(CellRef::new(0, col)), Value::text(want), "column {col} is the text it was given");
    }
    assert_eq!(sh.value(CellRef::new(0, 3)), Value::number(2.0), "=1+1 is still a formula");
    assert_eq!(sh.value(CellRef::new(0, 4)), Value::number(3.0));
    assert_eq!(sh.value(CellRef::new(0, 5)), Value::Bool(true));
    // The default read the date, and the file keeps it as one.
    let at = CellRef::new(2, 0);
    assert_eq!(crate::display::cell_text(&wb, sh, at), "5/4/2026");
    assert_eq!(wb.styles.get(sh.style_id(at)).num_fmt.as_str(), "m/d/yyyy");
}

#[test]
fn legacy_array_entry() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "B2", "values": [[1], [2]]})).unwrap();
    s.execute("cell.set", json!({"cell": "C4", "input": "old"})).unwrap();
    s.execute("selection.set", json!({"range": "C2:C4"})).unwrap();
    s.execute("cell.set", json!({"cell": "C2", "input": "=B2:B3*2", "array": true})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "C3")["value"], json!(4.0));
    // Past the result Excel shows #N/A; the old content of the range is replaced.
    assert_eq!(get(&mut s, "C4")["text"], "#N/A");
    let bar = s.doc().unwrap().wb.active().unwrap().cell(CellRef::parse("C2").unwrap()).map(|c| c.bar_text());
    assert_eq!(bar.as_deref(), Some("{=B2:B3*2}"));
}

#[test]
fn an_array_entered_outside_the_selection_covers_only_its_cell() {
    // Found by the command-sequence fuzzer: the array took the selection's range even with
    // `cell` elsewhere (or on another sheet), so its formula sat outside its own range and the
    // selected cells were wiped.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "K20", "input": "keep"})).unwrap();
    s.execute("selection.set", json!({"range": "K20:K22"})).unwrap();
    s.execute("cell.set", json!({"cell": "H5", "input": "=1+1", "array": true})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    let f = sh.cell(CellRef::parse("H5").unwrap()).and_then(|c| c.formula.clone()).unwrap();
    assert_eq!(f.array, Some(RangeRef::parse("H5").unwrap()));
    assert_eq!(sh.value(CellRef::parse("K20").unwrap()), Value::text("keep"));
}

/// The value a full recalculation from scratch gives `a1` on the active sheet.
fn fully_recalculated(s: &Session, a1: &str) -> Value {
    let mut fresh = (*s.doc().unwrap().wb).clone();
    gridcraft_calc::Calc::new().recalc_all(&mut fresh);
    fresh.active().unwrap().value(CellRef::parse(a1).unwrap())
}

#[test]
fn array_entering_a_constant_recalculates_readers_of_the_cells_it_fills() {
    // Found by the command-sequence fuzzer (seeds 4, 1213): only the array's first cell was
    // marked changed, so formulas reading the cells it cleared kept their old values.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [[5, 6, "=B1+1"]]})).unwrap();
    s.execute("selection.set", json!({"active": "A1", "range": "A1:B1"})).unwrap();
    s.execute("cell.set", json!({"cell": "A1", "input": "7", "array": true})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    // Excel fills both cells with the constant and forms no array.
    for a in ["A1", "B1"] {
        let c = sh.cell(CellRef::parse(a).unwrap()).unwrap();
        assert_eq!(c.value, Value::number(7.0));
        assert!(c.formula.is_none());
    }
    assert_eq!(sh.value(CellRef::parse("C1").unwrap()), Value::number(8.0));

    // The fuzzer's minimal repro on the budget sample.
    let mut s = Session::new();
    s.execute("file.new", json!({"sample": "budget"})).unwrap();
    s.execute("selection.set", json!({"active": "C5", "range": "C5:D5"})).unwrap();
    s.execute("cell.set", json!({"array": true, "cell": "C5", "input": "7"})).unwrap();
    let in_memory = s.doc().unwrap().wb.active().unwrap().value(CellRef::parse("D15").unwrap());
    assert_eq!(in_memory, fully_recalculated(&s, "D15"));
}

#[test]
fn array_entering_a_constant_grows_an_autofilter_below_it() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1:B3", "values": [["Name", "Qty"], ["a", 1], ["b", 2]]})).unwrap();
    s.execute("data.filter", json!({"range": "A1:B3"})).unwrap();
    s.execute("selection.set", json!({"range": "A4:A5"})).unwrap();
    s.execute("cell.set", json!({"cell": "A4", "input": "new", "array": true})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.autofilter.as_ref().map(|f| f.range.a1()), Some("A1:B5".to_string()));
}

#[test]
fn array_entering_a_formula_fills_every_cell_as_an_array() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A2", "input": "5"})).unwrap();
    for (input, want) in [("=1", 1.0), ("=A2", 5.0)] {
        s.execute("selection.set", json!({"active": "A1", "range": "A1:B1"})).unwrap();
        s.execute("cell.set", json!({"cell": "A1", "input": input, "array": true})).unwrap();
        let sh = s.doc().unwrap().wb.active().unwrap();
        for a in ["A1", "B1"] {
            assert_eq!(sh.value(CellRef::parse(a).unwrap()), Value::number(want), "{input} {a}");
        }
        let f = sh.cell(CellRef::parse("A1").unwrap()).and_then(|c| c.formula.clone()).unwrap();
        assert_eq!(f.array, Some(RangeRef::parse("A1:B1").unwrap()));
    }
}

#[test]
fn readers_of_an_empty_array_result_cell_see_its_result() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "D1", "input": "=B1+1"})).unwrap();
    s.execute("selection.set", json!({"active": "A1", "range": "A1:B1"})).unwrap();
    s.execute("cell.set", json!({"cell": "A1", "input": "=5", "array": true})).unwrap();
    assert_eq!(s.doc().unwrap().wb.active().unwrap().value(CellRef::parse("D1").unwrap()), Value::number(6.0));
    assert_eq!(fully_recalculated(&s, "D1"), Value::number(6.0));
}

#[test]
fn a_whole_column_constant_fills_its_whole_area() {
    // The loop stopped after a million addresses, so cells further down the column kept
    // their old content (and their readers weren't recalculated).
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "D1048000", "input": "41"})).unwrap();
    s.execute("cell.set", json!({"cell": "F1", "input": "=D1048000+1"})).unwrap();
    s.execute("selection.set", json!({"active": "D1", "range": "D:D"})).unwrap();
    s.execute("cell.set", json!({"cell": "D1", "input": "1", "array": true})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.value(CellRef::parse("D1048000").unwrap()), Value::number(1.0));
    assert_eq!(sh.value(CellRef::parse("F1").unwrap()), Value::number(2.0));
    assert_eq!(fully_recalculated(&s, "F1"), Value::number(2.0));
}

#[test]
fn clearing_more_than_a_million_cells_recalculates_readers_of_all_of_them() {
    // Clear marked only the first million addresses of the range as changed, so formulas
    // reading a cleared cell further down kept its old value.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "D1", "input": "1"})).unwrap();
    s.execute("cell.set", json!({"cell": "D1048000", "input": "41"})).unwrap();
    s.execute("cell.set", json!({"cell": "F1", "input": "=D1048000+1"})).unwrap();
    s.execute("edit.clearContents", json!({"range": "D:D"})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.value(CellRef::parse("D1048000").unwrap()), Value::Empty);
    assert_eq!(sh.value(CellRef::parse("F1").unwrap()), Value::number(1.0));
}

#[test]
fn clearing_a_spill_recalculates_readers_of_its_spilled_cells() {
    // Clear marks only the cells the sheet holds; a spill's other cells go with its anchor.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "=SEQUENCE(5)"})).unwrap();
    s.execute("cell.set", json!({"cell": "C1", "input": "=A3+1"})).unwrap();
    assert_eq!(s.doc().unwrap().wb.active().unwrap().value(CellRef::parse("C1").unwrap()), Value::number(4.0));
    s.execute("edit.clearContents", json!({"range": "A1:A5"})).unwrap();
    assert_eq!(s.doc().unwrap().wb.active().unwrap().value(CellRef::parse("C1").unwrap()), Value::number(1.0));
    assert_eq!(fully_recalculated(&s, "C1"), Value::number(1.0));
}

#[test]
fn readers_of_an_array_formulas_cells_see_its_results() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "B2", "values": [[1], [2]]})).unwrap();
    s.execute("cell.set", json!({"cell": "C3", "input": "100"})).unwrap();
    s.execute("cell.set", json!({"cell": "E1", "input": "=C3+C4+1"})).unwrap();
    s.execute("selection.set", json!({"range": "C2:C4"})).unwrap();
    s.execute("cell.set", json!({"cell": "C2", "input": "=B2:B3*2", "array": true})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.value(CellRef::parse("E1").unwrap()), fully_recalculated(&s, "E1"));
}

#[test]
fn wildcards() {
    assert!(wildcard("hello", "h*o"));
    assert!(wildcard("hello", "h?llo"));
    assert!(!wildcard("hello", "h?lo"));
    assert!(wildcard("a*b", "a~*b"));
    assert!(!wildcard("axb", "a~*b"));
    assert!(wildcard("", "*"));
}

/// The backtracking matcher `wildcard` replaced, as the reference for its results.
fn wildcard_backtracking(text: &str, pat: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    let mut p: Vec<(char, bool)> = Vec::new();
    let mut it = pat.chars();
    while let Some(c) = it.next() {
        if c == '~' {
            if let Some(n) = it.next() {
                p.push((n, true));
            }
        } else {
            p.push((c, false));
        }
    }
    let (mut ti, mut pi) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == ('?', false) || (p[pi].0 == t[ti] && p[pi] != ('*', false))) {
            ti += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == ('*', false) {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == ('*', false) {
        pi += 1;
    }
    pi == p.len()
}

#[test]
fn wildcard_agrees_with_backtracking() {
    // Every text up to 5 characters over a small alphabet against every pattern up to 4 items.
    let alphabet = ['a', 'b', '*', '?', '~'];
    let all = |n: usize, chars: &[char]| -> Vec<String> {
        let mut out = vec![String::new()];
        let mut level = vec![String::new()];
        for _ in 0..n {
            level = level.iter().flat_map(|s| chars.iter().map(move |c| format!("{s}{c}"))).collect();
            out.extend(level.iter().cloned());
        }
        out
    };
    let texts = all(5, &['a', 'b', '*']);
    for pat in all(4, &alphabet) {
        for text in &texts {
            assert_eq!(wildcard(text, &pat), wildcard_backtracking(text, &pat), "{text:?} ~ {pat:?}");
        }
    }
    // Patterns longer than one 64-bit word.
    let long = format!("*{}*b?", "a".repeat(70));
    for text in [format!("x{}yb1", "a".repeat(70)), format!("{}b", "a".repeat(71)), "a".repeat(200)] {
        assert_eq!(wildcard(&text, &long), wildcard_backtracking(&text, &long), "{text}");
    }
}

#[test]
fn wildcard_with_many_distinct_literals_agrees_with_backtracking() {
    // 600 distinct characters in the pattern: more than the masks kept, so the rest are rebuilt.
    let chars: Vec<char> = (0x4E00u32..0x4E00 + 600).filter_map(char::from_u32).collect();
    let word: String = chars.iter().collect();
    let pat = format!("*{word}?{}", chars[3]);
    for text in [format!("x{word}yq{}", chars[3]), word.clone(), format!("{word}{word}"), chars.iter().rev().collect::<String>()] {
        assert_eq!(wildcard(&text, &pat), wildcard_backtracking(&text, &pat), "{} chars", text.chars().count());
    }
    assert!(wildcard(&format!("{word}zz{}", chars[3]).replace("zz", "z"), &pat));
}

#[test]
fn wildcard_keeps_masks_of_frequent_literals_past_the_cache_limit() {
    // 300 distinct characters come before the repeated `a`: past the cached masks, `a` (5,000 positions)
    // still has to be read from a kept mask, or it is rebuilt for each of the 20,000 `a` in the text.
    let rare: String = (0x4E00u32..0x4E00 + 300).filter_map(char::from_u32).collect();
    let pat = format!("*{rare}{}b", "a".repeat(5_000));
    let text = "a".repeat(20_000);
    assert!(!wildcard(&text, &pat));
    assert!(wildcard(&format!("{rare}{}b", "a".repeat(5_000)), &pat));
    assert!(!wildcard(&format!("{rare}{}", "a".repeat(5_000)), &pat));
}

#[test]
fn wildcard_on_long_repetitive_text_is_linear() {
    // The backtracking matcher compared about text × pattern characters here (10^8).
    let text = "a".repeat(20_000);
    let pat = format!("*{}b", "a".repeat(5_000));
    assert!(!wildcard(&text, &pat));
    assert!(wildcard(&format!("{text}b"), &pat));
}

#[test]
fn tsv() {
    assert_eq!(parse_tsv("a\tb\n1\t2\n"), vec![vec!["a", "b"], vec!["1", "2"]]);
    assert_eq!(parse_tsv("\"x\ty\"\tz"), vec![vec!["x\ty", "z"]]);
    assert_eq!(parse_tsv("\"he said \"\"hi\"\"\""), vec![vec!["he said \"hi\""]]);
    // #2225: a quote that doesn't close the field leaves it as written, as Excel pastes it.
    assert_eq!(parse_tsv("\"hi\" there\tx\n"), vec![vec!["\"hi\" there", "x"]]);
    assert_eq!(parse_tsv("say \"hi\"\n"), vec![vec!["say \"hi\""]]);
}

#[test]
fn paste_special_operations_keep_text_errors_and_formulas() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [["'123", "Total", "=NA()", "=B3*2", 5], [1, null, null, null, null], [null, 4, null, null, null]]}),
    )
    .unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    assert_eq!(get(&mut s, "A1")["value"], "123");
    s.execute("edit.copy", json!({"range": "A2"})).unwrap();
    s.execute("selection.set", json!({"range": "A1:E1"})).unwrap();
    s.execute("edit.pasteSpecial", json!({"what": "values", "operation": "multiply"})).unwrap();
    assert_eq!(get(&mut s, "A1")["value"], json!(123.0));
    assert_eq!(get(&mut s, "B1")["value"], "Total");
    assert_eq!(get(&mut s, "C1")["value"]["error"], "#N/A");
    assert_eq!(get(&mut s, "D1")["formula"], "=(B3*2)*1");
    assert_eq!(get(&mut s, "D1")["value"], json!(8.0));
    assert_eq!(get(&mut s, "E1")["value"], json!(5.0));
}

#[test]
fn cut_paste_that_overflows_the_grid_moves_nothing() {
    // #997: the source was emptied first and the cells that fell off the grid were skipped.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [[1], [2]]})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    s.execute("edit.cut", json!({"range": "A1:A2"})).unwrap();
    // Transposed, the 2 rows become 2 columns and the second one is past XFD.
    assert!(s.execute("edit.pasteSpecial", json!({"what": "all", "transpose": true, "at": "XFD1"})).is_err());
    assert_eq!(get(&mut s, "A1")["value"], json!(1.0));
    assert_eq!(get(&mut s, "A2")["value"], json!(2.0));
    // Not transposed, the second row would be past the last row.
    assert!(s.execute("edit.pasteSpecial", json!({"what": "all", "at": "A1048576"})).is_err());
    assert_eq!(get(&mut s, "A1")["value"], json!(1.0));
    assert_eq!(get(&mut s, "A2")["value"], json!(2.0));
    // Not transposed it still fits in column XFD.
    s.execute("edit.pasteSpecial", json!({"what": "all", "at": "XFD1"})).unwrap();
    assert_eq!(get(&mut s, "XFD1")["value"], json!(1.0));
    assert_eq!(get(&mut s, "XFD2")["value"], json!(2.0));
}

#[test]
fn transposed_paste_turns_the_formula_with_the_cell_that_carries_it() {
    // #2450: the values moved but the formula kept the offset it had in the source column,
    // so it read the cell above instead of the cell to its left.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A3", "input": "2025-10-31"})).unwrap();
    s.execute("cell.set", json!({"cell": "A4", "input": "=A3+1"})).unwrap();
    s.execute("edit.copy", json!({"range": "A3:A4"})).unwrap();
    s.execute("edit.pasteSpecial", json!({"what": "all", "transpose": true, "at": "C3"})).unwrap();
    let get = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap();
    let date = get(&mut s, "C3")["value"].as_f64().expect("the date pastes as its serial");
    assert_eq!(date, get(&mut s, "A3")["value"].as_f64().unwrap());
    assert_eq!(get(&mut s, "D3")["formula"], "=C3+1", "the formula reads the cell to its left, as Excel's does");
    assert_eq!(get(&mut s, "D3")["value"].as_f64().unwrap(), date + 1.0, "and shows the day after it");
}

#[test]
fn transposed_paste_turns_every_kind_of_reference_the_way_excel_does() {
    // Observed from Excel 16: relative parts turn a quarter turn, a reference pinned with $
    // is left standing, and a whole column comes back as a range open to the sheet's edge.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["=B1+1"], ["=$B$1"], ["=SUM(B1:C3)"], ["=SUM(B:D)"]]})).unwrap();
    s.execute("edit.copy", json!({"range": "A1:A4"})).unwrap();
    s.execute("edit.pasteSpecial", json!({"what": "all", "transpose": true, "at": "C10"})).unwrap();
    let formula = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap()["formula"].clone();
    assert_eq!(formula(&mut s, "C10"), "=C11+1");
    assert_eq!(formula(&mut s, "D10"), "=$B$1");
    assert_eq!(formula(&mut s, "E10"), "=SUM(C11:E12)");
    assert_eq!(formula(&mut s, "F10"), "=SUM($C11:$XFD13)");
}

#[test]
fn drag_and_drop_asks_before_replacing_data() {
    // #3136: dragging column B's border onto column A replaced A without asking.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1:B3", "values": [["Apple", "Kiwi"], ["Pear", "Plum"], ["Fig", "Lime"]]})).unwrap();
    s.execute("edit.copy", json!({"range": "D9"})).unwrap();
    let text = |s: &mut Session, a: &str| s.execute("cell.get", json!({"cell": a})).unwrap()["input"].clone();
    let r = s.execute("range.move", json!({"range": "B:B", "to": "A1"}));
    let Err(EngineError::Confirm(q)) = r else { panic!("{r:?}") };
    assert_eq!(q, "There's already data here. Do you want to replace it?");
    // Nothing moved, and the copy made before is still on the clipboard.
    assert_eq!(text(&mut s, "A1"), json!("Apple"));
    assert_eq!(text(&mut s, "B1"), json!("Kiwi"));
    assert!(s.clipboard.as_ref().is_some_and(|c| !c.cut && c.range.a1() == "D9"));
    // Confirmed, column B replaces column A.
    s.execute("range.move", json!({"range": "B:B", "to": "A1", "overwrite": true})).unwrap();
    assert_eq!(text(&mut s, "A1"), json!("Kiwi"));
    assert_eq!(text(&mut s, "A3"), json!("Lime"));
    assert_eq!(text(&mut s, "B1"), json!(""));
    // Onto empty cells, or overlapping only the moved cells themselves, nothing is asked.
    s.execute("range.move", json!({"range": "A1:A3", "to": "A2"})).unwrap();
    assert_eq!(text(&mut s, "A4"), json!("Lime"));
    s.execute("range.move", json!({"range": "A2:A4", "to": "C2"})).unwrap();
    assert_eq!(text(&mut s, "C2"), json!("Kiwi"));
    assert!(s.execute("range.move", json!({"range": "C2"})).is_err(), "`to` is required");
}

#[test]
fn drag_and_drop_asks_before_replacing_spilled_values() {
    // Cells showing a dynamic array's spilled values hold no cell of their own, but they are data.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "=SEQUENCE(3)"})).unwrap();
    s.execute("range.setValues", json!({"range": "C2:C3", "values": [["Kiwi"], ["Plum"]]})).unwrap();
    let r = s.execute("range.move", json!({"range": "C2:C3", "to": "A2"}));
    let Err(EngineError::Confirm(q)) = r else { panic!("{r:?}") };
    assert_eq!(q, "There's already data here. Do you want to replace it?");
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.value(CellRef::new(2, 2)), Value::text("Plum"));
    s.execute("range.move", json!({"range": "C2:C3", "to": "A2", "overwrite": true})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.value(CellRef::new(1, 0)), Value::text("Kiwi"));
}

#[test]
fn drag_and_drop_on_another_sheet_stays_on_that_sheet() {
    // The move was checked on the range's sheet but pasted on the active one, replacing its data
    // without asking.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.insertSheet", json!({"name": "Two"})).unwrap();
    s.execute("range.setValues", json!({"range": "B1:B2", "values": [["Kiwi"], ["Plum"]]})).unwrap();
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    s.execute("cell.set", json!({"cell": "A1", "input": "Keep"})).unwrap();
    s.execute("selection.set", json!({"range": "C5"})).unwrap();
    s.execute("range.move", json!({"range": "Two!B1:B2", "to": "A1"})).unwrap();
    // Sheet1 stays active with its own selection; the moved cells are on Two.
    assert_eq!(s.doc().unwrap().wb.active_sheet(), 0);
    assert_eq!(s.doc().unwrap().selection.a1(), "C5");
    let wb = &s.doc().unwrap().wb;
    let two = wb.sheet_index("Two").unwrap();
    assert_eq!(wb.sheet(0).unwrap().value(CellRef::new(0, 0)), Value::text("Keep"));
    assert_eq!(wb.sheet(two).unwrap().value(CellRef::new(0, 0)), Value::text("Kiwi"));
    assert_eq!(wb.sheet(two).unwrap().value(CellRef::new(1, 0)), Value::text("Plum"));
    assert_eq!(wb.sheet(two).unwrap().value(CellRef::new(0, 1)), Value::Empty);
}

#[test]
fn replace_refuses_text_that_would_grow_past_a_cell() {
    // 10,000 matches × a 1,000-character replacement would make a 10 MB cell (and a few such
    // cells gigabytes); the replacement is refused before that text is built.
    let mut s = Session::new();
    s.new_workbook();
    let long = "a".repeat(10_000);
    s.execute("range.setValues", json!({"range": "A1", "values": [[long.clone()], ["abc"]]})).unwrap();
    for case in [false, true] {
        let err = s.execute("edit.replace", json!({"what": "a", "with": "x".repeat(1_000), "matchCase": case})).expect_err("too long");
        assert!(err.to_string().contains("too long"), "{err}");
        assert_eq!(s.execute("cell.get", json!({"cell": "A1"})).unwrap()["value"], json!(long));
        assert_eq!(s.execute("cell.get", json!({"cell": "A2"})).unwrap()["value"], json!("abc"));
    }
    // A replacement that stays within a cell's limit still happens.
    s.execute("edit.replace", json!({"what": "b", "with": "x".repeat(100)})).unwrap();
    assert_eq!(s.execute("cell.get", json!({"cell": "A2"})).unwrap()["value"], json!(format!("a{}c", "x".repeat(100))));
}

#[test]
fn replace_refuses_a_result_past_the_character_limit_though_it_fits_the_byte_limit() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["z"]]})).unwrap();
    for whole in [false, true] {
        let err = s.execute("edit.replace", json!({"what": "z", "with": "x".repeat(32_768), "wholeCell": whole})).expect_err("32,768 characters");
        assert!(err.to_string().contains("too long"), "{err}");
        assert_eq!(s.execute("cell.get", json!({"cell": "A1"})).unwrap()["value"], json!("z"));
    }
    s.execute("edit.replace", json!({"what": "z", "with": "x".repeat(32_767)})).unwrap();
    assert_eq!(s.execute("cell.get", json!({"cell": "A1"})).unwrap()["value"], json!("x".repeat(32_767)));
}

#[test]
fn bounded_replace_stops_at_its_limit() {
    use super::find::{replace_ci_within, replace_cs_within};
    assert_eq!(replace_cs_within("abab", "a", "xy", 6).as_deref(), Some("xybxyb"));
    assert_eq!(replace_cs_within("abab", "a", "xy", 5), None);
    assert_eq!(replace_ci_within("AbAb", "a", "xy", 6).as_deref(), Some("xybxyb"));
    assert_eq!(replace_ci_within("AbAb", "a", "xy", 5), None);
    assert_eq!(replace_cs_within("abc", "z", "", 3).as_deref(), Some("abc"));
    assert_eq!(replace_cs_within("abc", "z", "", 2), None);
}

#[test]
fn replace_case_insensitive() {
    assert_eq!(replace_ci("Apple apple APPLE", "apple", "pear"), "pear pear pear");
}

#[test]
fn replace_case_insensitive_keeps_text_when_folding_moves_boundaries() {
    // U+212A KELVIN SIGN folds to `k` (3→1 bytes) while U+0130 folds to `i` plus a
    // combining dot (2→3 bytes): the folded text is the same length but its byte positions
    // no longer line up with the original, and the old slicing dropped the tail.
    let mut s = Session::new();
    s.new_workbook();
    let text = "\u{212A}\u{0130}\u{0130}";
    s.execute("cell.set", json!({"cell": "A1", "input": text})).unwrap();
    s.execute("edit.replace", json!({"what": "k", "with": "x"})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.value(CellRef::new(0, 0)), Value::text(text));
}

#[test]
fn next_corner_of_selection_goes_clockwise_and_anchors_there() {
    // #1442, as Excel does it: B2 → D2 → D4 → B4 → B2, the area stays selected, and Shift+arrows
    // then move the corner opposite the new active cell.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("selection.set", json!({"range": "B2:D4", "active": "B2"})).unwrap();
    let mut seen = Vec::new();
    for _ in 0..4 {
        let r = s.execute("selection.nextCorner", json!({})).unwrap();
        assert_eq!(r["selection"], "B2:D4");
        seen.push(r["active"].as_str().unwrap().to_string());
    }
    assert_eq!(seen, ["D2", "D4", "B4", "B2"]);
    s.execute("selection.nextCorner", json!({})).unwrap();
    s.execute("selection.nextCorner", json!({})).unwrap();
    s.execute("selection.move", json!({"dr": 0, "dc": 1, "extend": true})).unwrap();
    assert_eq!(s.doc().unwrap().selection.current().a1(), "C2:D4");
    // One row goes end to end; a single cell stays.
    s.execute("selection.set", json!({"range": "B2:D2", "active": "B2"})).unwrap();
    assert_eq!(s.execute("selection.nextCorner", json!({})).unwrap()["active"], "D2");
    assert_eq!(s.execute("selection.nextCorner", json!({})).unwrap()["active"], "B2");
    s.execute("selection.set", json!({"range": "C5"})).unwrap();
    assert_eq!(s.execute("selection.nextCorner", json!({})).unwrap()["active"], "C5");
}

#[test]
fn next_corner_skips_corners_the_sheet_protection_does_not_let_you_select() {
    // With locked cells unselectable, Ctrl+. goes on to the next corner it may select.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.lockCell", json!({"range": "B2:C3", "on": false})).unwrap();
    s.execute("selection.set", json!({"range": "B2:D3", "active": "B2"})).unwrap();
    s.execute("review.protectSheet", json!({"selectLockedCells": false})).unwrap();
    let r = s.execute("selection.nextCorner", json!({})).unwrap();
    assert_eq!((r["active"].as_str(), r["selection"].as_str()), (Some("B3"), Some("B2:D3")), "D2 and D3 are locked");
    assert_eq!(s.execute("selection.nextCorner", json!({})).unwrap()["active"], "B2");
}

#[test]
fn next_corner_stops_once_on_a_merged_corner_at_its_top_left_cell() {
    // A corner inside a merged cell is that merged cell, whose active cell is its top-left one.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.mergeCells", json!({"range": "C2:D2"})).unwrap();
    s.execute("selection.set", json!({"range": "B2:D3", "active": "B2"})).unwrap();
    let seen: Vec<String> = (0..4).map(|_| s.execute("selection.nextCorner", json!({})).unwrap()["active"].as_str().unwrap().to_string()).collect();
    assert_eq!(seen, ["C2", "D3", "B3", "B2"]);
    // A selection that is one merged cell has no other corner.
    s.execute("selection.set", json!({"range": "C2:D2", "active": "C2"})).unwrap();
    assert_eq!(s.execute("selection.nextCorner", json!({})).unwrap()["active"], "C2");
}

#[test]
fn next_corner_skips_hidden_corners_and_stays_inside_the_selected_area() {
    // A corner in a hidden column is passed over, as keyboard moves pass over hidden cells.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.hideColumns", json!({"cols": "D:D"})).unwrap();
    s.execute("selection.set", json!({"range": "B2:D3", "active": "B2"})).unwrap();
    assert_eq!(s.execute("selection.nextCorner", json!({})).unwrap()["active"], "B3");
    // Column C selected with B1:C1 merged: its top corner's merged cell starts in column B,
    // outside the selection, so the active cell doesn't go there.
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.mergeCells", json!({"range": "B1:C1"})).unwrap();
    s.execute("selection.set", json!({"cell": "C5"})).unwrap();
    s.execute("selection.column", json!({})).unwrap();
    let r = s.execute("selection.nextCorner", json!({})).unwrap();
    assert_eq!((r["active"].as_str(), r["selection"].as_str()), (Some("C1048576"), Some("C:C")));
}

#[test]
fn copy_quotes_only_cells_with_tabs_or_line_breaks() {
    // #2225: a cell holding a quote was wrapped in quotes on copy; Excel quotes only text with a
    // tab or line break, and pastes the result back as the same cells.
    let mut s = Session::new();
    s.new_workbook();
    for (cell, input) in [("A1", "say \"hi\""), ("A2", "plain"), ("A3", "\"hi\" there"), ("A4", "x \"q\"\ny"), ("A5", "tab\tinside")] {
        s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    let text = s.execute("edit.copy", json!({"range": "A1:A5"})).unwrap()["text"].as_str().unwrap().to_string();
    assert_eq!(text, "say \"hi\"\nplain\n\"hi\" there\n\"x \"\"q\"\"\ny\"\n\"tab\tinside\"\n");
    let rows = parse_tsv(&text);
    let cells: Vec<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(cells, ["say \"hi\"", "plain", "\"hi\" there", "x \"q\"\ny", "tab\tinside"]);
}

#[test]
fn a_field_that_is_not_really_quoted_keeps_its_separators() {
    // A field opening with a quote is quoted only if a closing quote ends it; when it doesn't (or
    // never closes), the text is read as written, and the tabs and line breaks inside it still
    // separate cells, as they would have without the leading quote.
    assert_eq!(parse_tsv("\"a\tb\"x\tc"), vec![vec!["\"a", "b\"x", "c"]]);
    assert_eq!(parse_tsv("\"a\tb\nc"), vec![vec!["\"a", "b"], vec!["c"]]);
    assert_eq!(parse_tsv("\"a\tb\tc\n"), vec![vec!["\"a", "b", "c"]]);
    // Cells copied without quotes (they hold no tab or line break) read back as the same cells.
    let mut s = Session::new();
    s.new_workbook();
    for (cell, input) in [("A1", "'\"a"), ("B1", "b\"x"), ("C1", "c")] {
        s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap();
    }
    let text = s.execute("edit.copy", json!({"range": "A1:C1"})).unwrap()["text"].as_str().unwrap().to_string();
    assert_eq!(parse_tsv(&text), vec![vec!["\"a", "b\"x", "c"]], "{text:?}");
    // Many fields that only look quoted: each is replayed at most once (the replay budget is the
    // input's length), and every one is still its own cell.
    let hostile = "\"x\t".repeat(50_000);
    assert_eq!(parse_tsv(&hostile).first().map(Vec::len), Some(50_001));
}

/// `within: selection` searches only the selected cells, as Excel does with a range selected
/// (#3224): Find All lists them, Find Next moves the active cell through them and keeps the range
/// selected, and Replace changes only them.
#[test]
fn find_and_replace_within_the_selection() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1:B4", "values": [["pear", "pear"], ["plum", "pear"], ["pear", "fig"], ["pear", "pear"]]}))
        .unwrap();
    s.execute("selection.set", json!({"range": "B1:B4"})).unwrap();
    let all = s.execute("edit.find", json!({"what": "pear", "all": true, "within": "selection"})).unwrap();
    let cells: Vec<&str> = all["results"].as_array().unwrap().iter().filter_map(|r| r["cell"].as_str()).collect();
    assert_eq!(cells, ["B1", "B2", "B4"], "only column B");
    assert_eq!(s.execute("edit.find", json!({"what": "pear", "within": "selection"})).unwrap()["cell"], "B2");
    assert_eq!(s.execute("edit.find", json!({"what": "pear", "within": "selection"})).unwrap()["cell"], "B4");
    assert_eq!(s.execute("edit.find", json!({"what": "pear", "within": "selection"})).unwrap()["cell"], "B1", "wraps inside the range");
    let sel = &s.doc().unwrap().selection;
    assert_eq!((sel.a1(), sel.active.a1()), ("B1:B4".to_string(), "B1".to_string()), "the range stays selected");
    assert!(s.execute("edit.find", json!({"what": "plum", "within": "selection"})).is_err(), "A2 is outside the range");
    assert_eq!(s.execute("edit.replace", json!({"what": "pear", "with": "kiwi", "within": "selection"})).unwrap()["replaced"], 3);
    let sh = s.doc().unwrap().wb.active().unwrap();
    let at = |a: &str| sh.value(CellRef::parse(a).unwrap());
    assert_eq!((at("A1"), at("B1"), at("B4"), at("A4")), (Value::text("pear"), Value::text("kiwi"), Value::text("kiwi"), Value::text("pear")));
    // The sheet scope is unchanged.
    let all = s.execute("edit.find", json!({"what": "pear", "all": true})).unwrap();
    assert_eq!(all["count"], 3, "A1, A3 and A4 on the whole sheet");
}

fn pivot_source_book() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [["Region", "Product", "Sales"], ["East", "Apple", 4], ["East", "Pear", 6], ["West", "Pear", 3]]}),
    )
    .unwrap();
    s
}

fn add_pivot_report(s: &mut Session) {
    s.execute("insert.pivotTable", json!({"source": "A1:C4", "destination": "D4", "rows": ["Region"], "columns": ["Product"], "values": ["Sales"]}))
        .unwrap();
}

fn pivot_cell(s: &Session, addr: &str) -> Value {
    s.doc().unwrap().wb.sheet(0).unwrap().value(CellRef::parse(addr).unwrap())
}

fn assert_pivot_refusal(s: &mut Session, id: &str, params: Json) {
    let d = s.doc().unwrap();
    let before = d.wb.clone();
    let history = (d.undo.len(), d.redo.len());
    let selected = d.selection.a1();
    let error = s.execute(id, params).unwrap_err().to_string();
    assert!(error.contains("affect a PivotTable"), "{id}: {error}");
    let d = s.doc().unwrap();
    assert_eq!((d.undo.len(), d.redo.len()), history, "{id} must leave history alone");
    assert_eq!(d.selection.a1(), selected, "{id} must not move the selection");
    for (old, new) in before.sheets.iter().zip(&d.wb.sheets) {
        assert!(old.cells.diff(&new.cells).is_empty(), "{id} partially updated a sheet");
    }
}

#[test]
fn pivot_report_labels_values_and_totals_refuse_typing_but_refresh_and_undo_still_work() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    assert_eq!(pivot_cell(&s, "D6"), Value::text("East"));
    assert_eq!(pivot_cell(&s, "E6"), Value::number(4.0));
    assert_eq!(pivot_cell(&s, "G6"), Value::number(10.0));
    assert_eq!(pivot_cell(&s, "G8"), Value::number(13.0));
    s.execute("cell.set", json!({"cell": "C6", "input": "last edit"})).unwrap();
    for addr in ["D6", "E6", "G6", "G8"] {
        assert_pivot_refusal(&mut s, "cell.set", json!({"cell": addr, "input": "changed"}));
    }
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(pivot_cell(&s, "C6"), Value::Empty, "Undo reaches the last successful edit");
    assert_pivot_refusal(&mut s, "cell.set", json!({"cell": "D6", "input": "changed"}));
    s.execute("edit.redo", json!({})).unwrap();
    assert_eq!(pivot_cell(&s, "C6"), Value::text("last edit"));

    s.execute("cell.set", json!({"cell": "C2", "input": 14})).unwrap();
    s.execute("pivot.refresh", json!({})).unwrap();
    assert_eq!(pivot_cell(&s, "G6"), Value::number(20.0));
    assert_eq!(pivot_cell(&s, "G8"), Value::number(23.0));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(pivot_cell(&s, "G8"), Value::number(13.0), "Undo can restore an older pivot report");
}

#[test]
fn pivot_overlap_refuses_entire_clear_and_array_and_replace() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    s.execute("cell.set", json!({"cell": "C6", "input": "East"})).unwrap();
    for command in ["edit.clearContents", "edit.clearAll"] {
        assert_pivot_refusal(&mut s, command, json!({"range": "C6:D6"}));
    }
    s.execute("selection.set", json!({"range": "C6:D6"})).unwrap();
    assert_pivot_refusal(&mut s, "cell.set", json!({"input": "=1", "array": true}));
    assert_pivot_refusal(&mut s, "edit.replace", json!({"what": "East", "with": "North"}));

    // Clearing formats doesn't clear the label or its value.
    s.execute("edit.clearFormats", json!({"range": "D6:E6"})).unwrap();
    assert_eq!(pivot_cell(&s, "D6"), Value::text("East"));
    assert_eq!(pivot_cell(&s, "E6"), Value::number(4.0));
}

#[test]
fn pivot_report_cannot_be_shifted_or_overwritten_by_worksheet_data_tools() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    s.execute("cell.set", json!({"cell": "C6", "input": "outside,inside"})).unwrap();
    for (command, params) in [
        ("home.deleteCells", json!({"range": "C6", "shift": "left"})),
        ("home.insertCells", json!({"range": "E3", "shift": "down"})),
        ("data.sortAscending", json!({"range": "D6:E7"})),
        ("data.removeDuplicates", json!({"range": "C6:D7", "header": false})),
        ("data.textToColumns", json!({"range": "C6", "delimiters": [","]})),
    ] {
        assert_pivot_refusal(&mut s, command, params);
    }
    s.execute("home.deleteCells", json!({"range": "C6", "shift": "up"})).unwrap();
    assert_eq!(pivot_cell(&s, "G8"), Value::number(13.0));
}

#[test]
fn pivot_paste_checks_tsv_ragged_rows_rich_transpose_and_tiling() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    assert_pivot_refusal(&mut s, "edit.paste", json!({"at": "C6", "text": "outside\tinside"}));
    assert_pivot_refusal(
        &mut s,
        "edit.paste",
        json!({"at": "C6", "text": "outside\t5", "html": "<table><tr><td>outside</td><td>5</td></tr></table>"}),
    );
    assert_pivot_refusal(&mut s, "range.setValues", json!({"range": "C2", "values": [[1], [], [3, 4]]}));
    // A wide row entirely above the report doesn't make a narrower row intersect it.
    s.execute("edit.paste", json!({"at": "C3", "text": "outside\twide\nkeep"})).unwrap();
    assert_eq!(pivot_cell(&s, "C4"), Value::text("keep"));
    assert_eq!(pivot_cell(&s, "D4"), Value::text("Sum of Sales"));

    s.execute("edit.copy", json!({"range": "A2:B2"})).unwrap();
    assert_pivot_refusal(&mut s, "edit.paste", json!({"at": "C6"}));
    assert_pivot_refusal(&mut s, "edit.pasteSpecial", json!({"at": "D3", "what": "values", "transpose": true}));
    assert_pivot_refusal(&mut s, "edit.pasteSpecial", json!({"at": "C6", "what": "formats", "link": true}));
    s.execute("selection.set", json!({"range": "C3:D4"})).unwrap();
    assert_pivot_refusal(&mut s, "edit.pasteSpecial", json!({"what": "values"}));
    s.execute("edit.pasteSpecial", json!({"at": "D6", "what": "formats"})).unwrap();
    assert_eq!(pivot_cell(&s, "D6"), Value::text("East"));
    assert_eq!(pivot_cell(&s, "G8"), Value::number(13.0));
}

#[test]
fn pivot_fills_protect_written_cells_but_can_read_a_report_as_the_source() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    s.execute("cell.set", json!({"cell": "E3", "input": 1})).unwrap();
    assert_pivot_refusal(&mut s, "range.fill", json!({"range": "C6,E6", "input": 99}));
    assert_pivot_refusal(&mut s, "edit.fillDown", json!({"range": "E3:E5"}));
    assert_pivot_refusal(&mut s, "edit.autoFill", json!({"source": "E3", "target": "E3:E5"}));
    assert_pivot_refusal(&mut s, "edit.fillSeries", json!({"range": "E3:E5"}));

    s.execute("edit.fillLeft", json!({"range": "C6:D6"})).unwrap();
    assert_eq!(pivot_cell(&s, "C6"), Value::text("East"));
    s.execute("edit.autoFill", json!({"source": "E3", "target": "E3:E5", "mode": "formats"})).unwrap();
    assert_eq!(pivot_cell(&s, "E5"), Value::text("Apple"));
}

#[test]
fn pivot_cut_and_move_cannot_clear_a_report_or_paste_into_it() {
    let mut s = pivot_source_book();
    // A once-legal cut must also check the source again when pasted.
    s.execute("edit.cut", json!({"range": "D6"})).unwrap();
    add_pivot_report(&mut s);
    assert_pivot_refusal(&mut s, "edit.paste", json!({"at": "K6"}));
    assert!(s.clipboard.as_ref().is_some_and(|c| c.cut));
    assert_pivot_refusal(&mut s, "edit.cut", json!({"range": "C6:D6"}));
    assert_pivot_refusal(&mut s, "range.move", json!({"range": "D6", "to": "K6"}));

    s.execute("edit.copy", json!({"range": "D6:E6"})).unwrap();
    s.execute("edit.paste", json!({"at": "K6"})).unwrap();
    assert_eq!(pivot_cell(&s, "K6"), Value::text("East"), "Copy reads the report without moving it");
    assert_eq!(pivot_cell(&s, "D6"), Value::text("East"));
    s.execute("edit.cut", json!({"range": "K6:L6"})).unwrap();
    assert_pivot_refusal(&mut s, "edit.paste", json!({"at": "C6"}));
    assert_pivot_refusal(&mut s, "range.move", json!({"range": "K6:L6", "to": "C6"}));
    s.execute("edit.paste", json!({"at": "M6"})).unwrap();
    assert_eq!(pivot_cell(&s, "K6"), Value::Empty);
    assert_eq!(pivot_cell(&s, "M6"), Value::text("East"), "the refused commands leave the cut pending");
}

#[test]
fn pivot_blank_report_cells_are_protected_from_flash_fill() {
    let mut s = pivot_source_book();
    s.execute("insert.pivotTable", json!({"source": "A1:C4", "destination": "E4", "rows": ["Region"], "values": ["Sales"], "filters": ["Product"]}))
        .unwrap();
    s.execute("range.setValues", json!({"range": "D1", "values": [["prefix Kiwi"], ["prefix Product"], ["prefix Carrot"]]})).unwrap();
    assert_eq!(pivot_cell(&s, "E2"), Value::text("Product"));
    assert_eq!(pivot_cell(&s, "E3"), Value::Empty, "the filter's separator is inside the report");
    // E2 provides an example, so Flash Fill would write both E1 (outside) and E3 (inside).
    assert_pivot_refusal(&mut s, "edit.flashFill", json!({"range": "E1"}));
}

#[test]
fn pivot_rich_paste_checks_the_requested_sheet_not_the_active_sheet() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    s.execute("home.insertSheet", json!({"name": "Input"})).unwrap();
    s.execute("range.setValues", json!({"range": "D4", "values": [["outside", "inside"]]})).unwrap();
    s.execute("edit.copy", json!({"range": "D4:E4"})).unwrap();
    assert_pivot_refusal(&mut s, "edit.paste", json!({"sheet": "Sheet1", "at": "C6"}));
}

#[test]
fn pivot_report_refuses_data_import_links_merges_tables_and_column_moves() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    for (command, params) in [
        // With the first cell kept, and the second blank, only the merge would otherwise change.
        ("home.mergeCenter", json!({"range": "G8:H8"})),
        ("home.mergeAcross", json!({"range": "G8:H8"})),
        ("home.mergeCells", json!({"range": "G8:H8"})),
        ("data.fromTextCsv", json!({"at": "C6", "text": "outside,inside"})),
        ("data.dataTable", json!({"range": "C5:D6", "columnInput": "A9"})),
        ("insert.table", json!({"range": "D5:D6", "header": true})),
        ("home.formatAsTable", json!({"range": "D1:E2", "header": false})),
        ("insert.link", json!({"cell": "D6", "text": "changed label", "target": "#A1"})),
        ("sheet.moveColumns", json!({"cols": "D:D", "before": 9})),
        ("sheet.moveColumns", json!({"cols": "I:I", "before": 4})),
    ] {
        assert_pivot_refusal(&mut s, command, params);
    }
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert!(sh.merges.is_empty());
    assert!(sh.tables.is_empty());
    assert!(sh.hyperlinks.is_empty());
}

#[test]
fn formats_only_paste_skips_merges_over_a_pivot_but_pastes_the_number_format() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    s.execute("home.mergeCells", json!({"range": "J1:K1"})).unwrap();
    s.execute("home.numberFormat", json!({"range": "J1", "code": "0.000"})).unwrap();
    s.execute("edit.copy", json!({"range": "J1:K1"})).unwrap();
    s.execute("edit.pasteSpecial", json!({"at": "G8", "what": "formats"})).unwrap();
    s.execute("edit.pasteSpecial", json!({"at": "J3", "what": "formats"})).unwrap();
    let wb = &s.doc().unwrap().wb;
    let sh = wb.active().unwrap();
    assert_eq!(sh.merges.as_slice(), [RangeRef::parse("J1:K1").unwrap(), RangeRef::parse("J3:K3").unwrap()]);
    let total = CellRef::parse("G8").unwrap();
    assert_eq!(sh.value(total), Value::number(13.0));
    assert_eq!(wb.styles.get(sh.style_id(total)).num_fmt.as_str(), "0.000");
}

#[test]
fn whole_line_edits_relocate_reports_and_refresh_all_and_delete_can_rewrite_them() {
    let mut s = pivot_source_book();
    add_pivot_report(&mut s);
    s.execute("cell.set", json!({"cell": "C2", "input": 9})).unwrap();
    let out = s.execute("data.refreshAll", json!({})).unwrap();
    assert_eq!(out, json!({"refreshed": 1, "errors": []}));
    assert_eq!(pivot_cell(&s, "G8"), Value::number(18.0));

    s.execute("home.insertRows", json!({"rows": "4:4"})).unwrap();
    assert_eq!(pivot_cell(&s, "G9"), Value::number(18.0));
    assert_pivot_refusal(&mut s, "cell.set", json!({"cell": "G9", "input": 0}));
    s.execute("home.deleteRows", json!({"rows": "4:4"})).unwrap();
    s.execute("home.insertColumns", json!({"cols": "D:D"})).unwrap();
    assert_eq!(pivot_cell(&s, "H8"), Value::number(18.0));
    s.execute("home.deleteColumns", json!({"cols": "D:D"})).unwrap();
    assert_eq!(pivot_cell(&s, "G8"), Value::number(18.0));

    // The moved column is outside the report, and the report shifts together as one block.
    s.execute("sheet.moveColumns", json!({"cols": "H:H", "before": 3})).unwrap();
    assert_eq!(pivot_cell(&s, "H8"), Value::number(18.0));
    assert_pivot_refusal(&mut s, "cell.set", json!({"cell": "H8", "input": 0}));
    s.execute("pivot.delete", json!({})).unwrap();
    assert_eq!(pivot_cell(&s, "H8"), Value::Empty);
    s.execute("cell.set", json!({"cell": "H8", "input": 1})).unwrap();
}

#[test]
fn pivot_report_keeps_its_values_when_precision_as_displayed_is_enabled() {
    let mut s = pivot_source_book();
    s.execute("cell.set", json!({"cell": "C2", "input": 4.25})).unwrap();
    add_pivot_report(&mut s);
    s.execute("home.numberFormat", json!({"range": "C2,E6", "code": "0"})).unwrap();
    s.execute("formulas.calculationOptions", json!({"precisionAsDisplayed": true})).unwrap();
    assert_eq!(pivot_cell(&s, "C2"), Value::number(4.0));
    assert_eq!(pivot_cell(&s, "E6"), Value::number(4.25));
    s.execute("home.numberFormat", json!({"range": "G6", "code": "0"})).unwrap();
    assert_eq!(pivot_cell(&s, "G6"), Value::number(10.25));
}

#[test]
fn report_blocks_spills_and_table_growth_without_blocking_neighbouring_edits() {
    let mut s = pivot_source_book();
    s.execute("insert.pivotTable", json!({"source": "A1:C4", "destination": "E4", "rows": ["Region"], "values": ["Sales"], "filters": ["Product"]}))
        .unwrap();
    s.execute("cell.set", json!({"cell": "D3", "input": "=SEQUENCE(1,2)"})).unwrap();
    assert_eq!(pivot_cell(&s, "D3"), Value::Error(gridcraft_core::CellError::Spill));
    assert_eq!(pivot_cell(&s, "E3"), Value::Empty, "the report owns even its blank separator");

    s.execute("insert.table", json!({"range": "D1:D2", "header": true})).unwrap();
    s.execute("cell.set", json!({"cell": "E1", "input": "outside the report"})).unwrap();
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.tables[0].range.a1(), "D1:D2", "it would grow into the report one row below the entry");
    assert_eq!(pivot_cell(&s, "E1"), Value::text("outside the report"));

    s.execute("pivot.delete", json!({})).unwrap();
    assert_eq!(pivot_cell(&s, "E3"), Value::number(2.0), "deleting the report unblocks the spill");

    s.execute("cell.set", json!({"cell": "E1", "input": "new column"})).unwrap();
    assert_eq!(s.doc().unwrap().wb.active().unwrap().tables[0].range.a1(), "D1:E2", "deleting the report also unblocks growth");
}
