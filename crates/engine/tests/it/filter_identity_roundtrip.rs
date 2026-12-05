//! Checklist and slicer identities (`w:`, `f:`, `s:`) select the same rows after a Show Formulas
//! toggle and an XLSX round trip, and leave the other filter on the sheet alone.

use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_engine::cmd::data::{filter_choices, filter_choices_params};
use gridcraft_engine::{DocState, Session, Trust};
use gridcraft_model::{Anchor, AnchorMode, AutoFilter, CfRule, CondFormat, FilterCriterion, NumFmt, Sheet, Slicer, SlicerSource, Style};
use serde_json::json;

/// Checks only the choice whose identity is `id` and applies the checklist to column `col`.
fn check_only(s: &mut Session, sheet: usize, col: u32, letters: &str, id: &str) {
    let choices = filter_choices(&s.doc().unwrap().wb, sheet, col);
    assert!(choices.iter().any(|c| c.identity.as_deref() == Some(id)), "{id} in {:?}", choices.iter().map(|c| &c.identity).collect::<Vec<_>>());
    let checks: Vec<_> = choices.iter().map(|c| (c, c.identity.as_deref() == Some(id))).collect();
    s.execute("data.filterBy", filter_choices_params(letters, &checks)).unwrap();
}

/// Saves the active document as XLSX, opens it as a new document and reapplies the active sheet's filters.
fn reopen(s: &mut Session) {
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (wb, _) = gridcraft_engine::io::open_bytes("book.xlsx", &bytes).unwrap();
    s.add_document(DocState::from_saved(wb, None, "Book".into(), Trust::FromFile));
    s.execute("data.reapply", json!({})).unwrap();
}

fn hidden(s: &Session, sheet: usize, rows: std::ops::RangeInclusive<u32>) -> Vec<u32> {
    let sh = s.doc().unwrap().wb.sheet(sheet).unwrap();
    rows.filter(|r| sh.is_row_hidden(*r)).collect()
}

#[test]
fn whitespace_identity_follows_a_conditional_whitespace_format_through_xlsx() {
    let mut s = Session::with_display_region(gridcraft_core::region::lookup("en-CA"));
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Number"], [42], [42], [7]]})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap().cond_formats.push(CondFormat {
        ranges: vec![RangeRef::parse("A3").unwrap()],
        priority: 1,
        stop_if_true: false,
        rule: CfRule::Expression { formula: "TRUE".into(), style: Box::new(Style { num_fmt: NumFmt::new("\" \""), ..Style::default() }) },
    });
    check_only(&mut s, 0, 0, "A", "w:n:42:42:%20");
    assert_eq!(hidden(&s, 0, 1..=3), [1, 3], "only the conditionally blank-looking 42 stays");
    reopen(&mut s);
    assert_eq!(hidden(&s, 0, 1..=3), [1, 3]);
}

/// A saved whitespace-only value (migrated to a `fmtws:` identity on open) matches a cell whose
/// conditional number format shows that whitespace, as a `w:` identity does.
#[test]
fn migrated_whitespace_value_follows_a_conditional_whitespace_format() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Number"], [42], [42], [7]]})).unwrap();
    let sh = Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
    sh.cond_formats.push(CondFormat {
        ranges: vec![RangeRef::parse("A3").unwrap()],
        priority: 1,
        stop_if_true: false,
        rule: CfRule::Expression { formula: "TRUE".into(), style: Box::new(Style { num_fmt: NumFmt::new("\" \""), ..Style::default() }) },
    });
    let criteria = vec![(0, FilterCriterion::Values { values: vec![" ".into()], blanks: false, identities: vec![] })];
    sh.autofilter = Some(AutoFilter { range: RangeRef::parse("A1:A4").unwrap(), criteria });
    reopen(&mut s);
    assert_eq!(hidden(&s, 0, 1..=3), [1, 3], "only the 42 shown as a space stays");
}

#[test]
fn formula_identity_survives_show_formulas_toggles_and_xlsx() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["=\"Card\""], ["Card"], ["Other"]]})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();
    s.execute("formulas.showFormulas", json!({"on": true})).unwrap();
    check_only(&mut s, 0, 0, "A", "f:t:card:card:%22card%22");
    assert_eq!(hidden(&s, 0, 1..=3), [2, 3], "the formula row only");
    s.execute("formulas.showFormulas", json!({"on": false})).unwrap();
    s.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden(&s, 0, 1..=3), [2, 3], "same rows with Show Formulas off");
    reopen(&mut s);
    assert_eq!(hidden(&s, 0, 1..=3), [2, 3], "same rows after an XLSX round trip");
    s.execute("formulas.showFormulas", json!({"on": true})).unwrap();
    s.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden(&s, 0, 1..=3), [2, 3], "and with Show Formulas back on");
}

#[test]
fn slicer_identity_on_another_sheets_table_survives_xlsx_and_spares_the_worksheet_filter() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [["Name", "Region", "", "Kind"], ["Ann", "West", "", "x"], ["Ben", "East", "", "x"], ["Cat", "West", "", "y"]]}),
    )
    .unwrap();
    s.execute("insert.table", json!({"range": "A1:B4", "header": true, "name": "Sales"})).unwrap();
    // A worksheet AutoFilter beside the table, as an imported file can have one: Cat's `y` row is hidden by it.
    let range = RangeRef::parse("D1:D4").unwrap();
    let criteria = vec![(0, FilterCriterion::Values { values: vec!["x".into()], blanks: false, identities: vec![] })];
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap().autofilter = Some(AutoFilter { range, criteria });
    s.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden(&s, 0, 1..=3), [3]);
    let worksheet = s.doc().unwrap().wb.sheet(0).unwrap().autofilter.clone();
    let wb = Arc::make_mut(&mut s.doc_mut().unwrap().wb);
    let mut dash = Sheet::new("Dash");
    dash.slicers.push(Slicer {
        id: 90,
        source: SlicerSource::Table { table: "Sales".into(), column: "Region".into(), selected: None },
        caption: "Region".into(),
        anchor: Anchor { cell: CellRef::new(1, 1), dx: 0.0, dy: 0.0, width: 150.0, height: 200.0, mode: AnchorMode::MoveOnly },
        columns: 1,
        name: String::new(),
        style: String::new(),
        row_height: None,
        imported_cache: Default::default(),
    });
    wb.sheets.push(Arc::new(dash));
    s.execute("sheet.activate", json!({"sheet": "Dash"})).unwrap();
    s.execute("slicer.toggle", json!({"slicer": 90, "value": "West"})).unwrap();
    let sh = s.doc().unwrap().wb.sheet(0).unwrap();
    assert_eq!(sh.tables[0].filter, [(1, FilterCriterion::Values { values: vec!["West".into()], blanks: false, identities: vec!["s:west".into()] })]);
    assert_eq!(sh.autofilter, worksheet, "the worksheet filter keeps its criteria");
    assert_eq!(hidden(&s, 0, 1..=3), [2, 3], "the table hides East, the worksheet filter still hides y");

    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (wb, _) = gridcraft_engine::io::open_bytes("book.xlsx", &bytes).unwrap();
    s.add_document(DocState::from_saved(wb, None, "Book".into(), Trust::FromFile));
    s.execute("sheet.activate", json!({"sheet": 0})).unwrap();
    s.execute("data.reapply", json!({})).unwrap();
    let sh = s.doc().unwrap().wb.sheet(0).unwrap();
    assert_eq!(sh.tables[0].filter, [(1, FilterCriterion::Values { values: vec!["West".into()], blanks: false, identities: vec!["s:west".into()] })]);
    assert_eq!(sh.autofilter, worksheet, "the worksheet filter still keeps its criteria");
    assert_eq!(hidden(&s, 0, 1..=3), [2, 3]);
    let dash = s.doc().unwrap().wb.sheet(1).unwrap();
    let Some(SlicerSource::Table { selected, .. }) = dash.slicers.first().map(|sl| &sl.source) else { panic!("slicer kept") };
    assert_eq!(selected.as_deref(), Some(&["West".to_string()][..]));
}

/// A checklist identity saved for a built-in short date in one display region selects the same
/// row when the file is opened in another region.
#[test]
fn date_identity_selects_the_same_row_in_another_display_region() {
    use gridcraft_core::region::lookup;
    let mut s = Session::with_display_region(lookup("en-CA"));
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["When"], ["=DATE(2001,2,10)"], ["=DATE(2001,2,11)"]]})).unwrap();
    s.execute("data.filter", json!({"range": "A1:A3"})).unwrap();
    let id = filter_choices(&s.doc().unwrap().wb, 0, 0).into_iter().find_map(|c| c.identity.filter(|i| i.contains("36932"))).unwrap();
    check_only(&mut s, 0, 0, "A", &id);
    assert_eq!(hidden(&s, 0, 1..=2), [2]);
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let mut us = Session::with_display_region(lookup("en-US"));
    let (wb, _) = gridcraft_engine::io::open_bytes("book.xlsx", &bytes).unwrap();
    us.add_document(DocState::from_saved(wb, None, "Book".into(), Trust::FromFile));
    us.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden(&us, 0, 1..=2), [2], "{id} still selects 10 Feb 2001");
}

/// A table slicer shows dates in the display region but names its selection region-independently,
/// so a tile picked in one region selects the same rows (and tile) in another.
#[test]
fn slicer_date_tile_selects_the_same_row_in_another_display_region() {
    use gridcraft_core::region::lookup;
    let tiles = |s: &Session| -> Vec<(String, bool)> {
        let sh = s.doc().unwrap().wb.sheet(0).unwrap();
        gridcraft_engine::cmd::slicer::slicer_items(&s.doc().unwrap().wb, 0, &sh.slicers[0]).into_iter().map(|t| (t.label, t.selected)).collect()
    };
    let mut s = Session::with_display_region(lookup("en-CA"));
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["When"], ["=DATE(2001,2,10)"], ["=DATE(2001,2,11)"]]})).unwrap();
    s.execute("insert.table", json!({"range": "A1:A3", "header": true, "name": "Days"})).unwrap();
    let id = s.execute("insert.slicer", json!({"table": "Days", "column": "When"})).unwrap()["slicer"].as_u64().unwrap();
    s.execute("slicer.toggle", json!({"slicer": id, "value": "2001-02-10"})).unwrap();
    assert_eq!(tiles(&s), [("2001-02-10".into(), true), ("2001-02-11".into(), false)]);
    assert_eq!(hidden(&s, 0, 1..=2), [2]);
    let mut switched = s.doc().unwrap().wb.as_ref().clone();
    switched.region = lookup("en-US");
    let sh = switched.active().unwrap();
    let switched_tiles = gridcraft_engine::cmd::slicer::slicer_items(&switched, 0, &sh.slicers[0]);
    assert_eq!((&*switched_tiles[0].label, switched_tiles[0].selected), ("2/10/2001", true));
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let mut us = Session::with_display_region(lookup("en-US"));
    let (wb, _) = gridcraft_engine::io::open_bytes("book.xlsx", &bytes).unwrap();
    assert_eq!(
        wb.active().unwrap().tables[0].filter,
        [(0, FilterCriterion::Values { values: vec!["2/10/2001".into()], blanks: false, identities: vec!["s:2%2F10%2F2001".into()] })]
    );
    us.add_document(DocState::from_saved(wb, None, "Book".into(), Trust::FromFile));
    us.execute("data.reapply", json!({})).unwrap();
    assert_eq!(tiles(&us), [("2/10/2001".into(), true), ("2/11/2001".into(), false)]);
    assert_eq!(hidden(&us, 0, 1..=2), [2], "the 10 Feb 2001 tile still selects its row");
}

#[test]
fn conditional_builtin_date_slicer_keeps_its_selection_across_regions() {
    let mut s = Session::with_display_region(gridcraft_core::region::lookup("en-CA"));
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["When"], [36932], [36933]]})).unwrap();
    s.execute("insert.table", json!({"range": "A1:A3", "header": true, "name": "Days"})).unwrap();
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap().cond_formats.push(CondFormat {
        ranges: vec![RangeRef::parse("A2:A3").unwrap()],
        priority: 1,
        stop_if_true: false,
        rule: CfRule::Expression {
            formula: "TRUE".into(),
            style: Box::new(Style { num_fmt: NumFmt::from_builtin_id(14).unwrap(), ..Style::default() }),
        },
    });
    s.execute("insert.slicer", json!({"table": "Days", "column": "When"})).unwrap();
    s.execute("slicer.toggle", json!({"value": "2001-02-10"})).unwrap();
    assert_eq!(hidden(&s, 0, 1..=2), [2]);
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).region = gridcraft_core::region::lookup("en-US");
    s.execute("data.reapply", json!({})).unwrap();
    let wb = &s.doc().unwrap().wb;
    let tiles = gridcraft_engine::cmd::slicer::slicer_items(wb, 0, &wb.active().unwrap().slicers[0]);
    assert_eq!((&*tiles[0].label, tiles[0].selected), ("2/10/2001", true));
    assert_eq!((&*tiles[1].label, tiles[1].selected), ("2/11/2001", false));
    assert_eq!(hidden(&s, 0, 1..=2), [2]);
}

#[test]
fn regional_slicer_key_beats_an_earlier_label() {
    let mut s = Session::with_display_region(gridcraft_core::region::lookup("en-CA"));
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["When"], ["=DATE(2001,2,10)"], ["=DATE(2001,2,10)"], ["Other"]]})).unwrap();
    s.execute("home.numberFormat", json!({"range": "A3", "format": "yyyy-mm-dd"})).unwrap();
    s.execute("insert.table", json!({"range": "A1:A4", "header": true, "name": "Days"})).unwrap();
    s.execute("insert.slicer", json!({"table": "Days", "column": "When"})).unwrap();
    s.execute("slicer.toggle", json!({"value": "2001-02-10"})).unwrap();
    assert_eq!(hidden(&s, 0, 1..=3), [1, 3], "the second tile owns this key, even when the first shares its label");
}

#[test]
fn legacy_plain_dates_use_default_region_only_when_regional_value_is_absent() {
    use gridcraft_core::region::lookup;
    for table in [false, true] {
        for collision in [false, true] {
            let mut old = Session::new();
            old.new_workbook();
            old.execute("range.setValues", json!({"range": "A1", "values": [["When"], ["=DATE(2001,2,10)"], ["=DATE(2001,2,11)"]]})).unwrap();
            if collision {
                old.execute("home.numberFormat", json!({"range": "A3", "format": "\"2/10/2001\""})).unwrap();
            }
            if table {
                old.execute("insert.table", json!({"range": "A1:A3", "header": true, "name": "Days"})).unwrap();
                old.execute("insert.slicer", json!({"table": "Days", "column": "When"})).unwrap();
            } else {
                old.execute("data.filter", json!({"range": "A1:A3"})).unwrap();
            }
            let mut params = json!({"column": "A", "values": ["2/10/2001"]});
            if table {
                params["table"] = json!("Days");
            }
            old.execute("data.filterBy", params).unwrap();
            let bytes = gridcraft_xlsx::write_xlsx(&old.doc().unwrap().wb).unwrap();
            for region in ["en-US", "en-CA"] {
                let mut s = Session::with_display_region(lookup(region));
                let (wb, _) = gridcraft_engine::io::open_bytes("legacy.xlsx", &bytes).unwrap();
                s.add_document(DocState::from_saved(wb, None, "Legacy".into(), Trust::FromFile));
                let d = s.doc().unwrap();
                if table {
                    let sh = d.wb.active().unwrap();
                    assert_eq!(sh.slicers.len(), 1, "the legacy fixture must include a saved table slicer");
                    assert!(!gridcraft_engine::cmd::slicer::slicer_items(&d.wb, 0, &sh.slicers[0]).is_empty());
                } else {
                    assert!(!filter_choices(&d.wb, 0, 0).is_empty());
                }
                assert!(!d.is_dirty() && d.undo.is_empty());
                s.execute("data.reapply", json!({})).unwrap();
                let expected: &[u32] = match (region, collision) {
                    ("en-CA", true) => &[1],
                    (_, true) => &[],
                    (_, false) => &[2],
                };
                assert_eq!(hidden(&s, 0, 1..=2), expected, "{region}, table={table}, collision={collision}");
            }
        }
    }
}

/// Sets `criteria` on the active sheet's worksheet AutoFilter over `range` as plain legacy values
/// (no identities) and reapplies them.
fn reapply_legacy(s: &mut Session, range: &str, criteria: &[(u32, &[&str])]) {
    let criteria = criteria
        .iter()
        .map(|(col, vals)| {
            (*col, FilterCriterion::Values { values: vals.iter().map(|v| v.to_string()).collect(), blanks: false, identities: vec![] })
        })
        .collect();
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap().autofilter =
        Some(AutoFilter { range: RangeRef::parse(range).unwrap(), criteria });
    s.execute("data.reapply", json!({})).unwrap();
}

/// One legacy criterion mixes values that match regionally with one that only an en-US date
/// spelling names; each value is resolved on its own, and an en-US spelling found only outside the
/// criterion's own range doesn't stop the fallback.
#[test]
fn legacy_values_fall_back_one_by_one_within_their_own_range() {
    let mut s = Session::with_display_region(gridcraft_core::region::lookup("en-CA"));
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [["When"], ["=DATE(2001,2,10)"], ["=DATE(2001,2,11)"], ["=DATE(2001,2,12)"], ["Other"], ["Rest"]]}),
    )
    .unwrap();
    s.execute("range.setValues", json!({"range": "C1", "values": [["2/11/2001"]], "parse": false})).unwrap();
    reapply_legacy(&mut s, "A1:A6", &[(0, &["2/11/2001", "2001-02-12", "other"])]);
    assert_eq!(hidden(&s, 0, 1..=5), [1, 5], "11 Feb by its en-US spelling, 12 Feb and Other regionally");
}

/// Whether a legacy value has a regional match is decided over every row of its criterion's
/// range, hidden or not, so another criterion hiding the regional match doesn't flip the value
/// to its en-US meaning.
#[test]
fn legacy_value_resolution_ignores_rows_hidden_by_other_criteria() {
    let mut s = Session::with_display_region(gridcraft_core::region::lookup("en-CA"));
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["When", "Tag"], ["=DATE(2001,2,11)", "x"], ["2/11/2001", "y"]], "parse": false}))
        .unwrap();
    s.execute("range.setValues", json!({"range": "A2", "values": [["=DATE(2001,2,11)"]]})).unwrap();
    reapply_legacy(&mut s, "A1:B3", &[(0, &["2/11/2001"]), (1, &["x"])]);
    assert_eq!(hidden(&s, 0, 1..=2), [1, 2], "the text row keeps the regional meaning while column B hides it");
    s.execute("data.reapply", json!({})).unwrap();
    assert_eq!(hidden(&s, 0, 1..=2), [1, 2], "reapplying with rows already hidden resolves the same way");
    reapply_legacy(&mut s, "A1:B3", &[(0, &["2/11/2001"]), (1, &["x", "y"])]);
    assert_eq!(hidden(&s, 0, 1..=2), [1]);
}
