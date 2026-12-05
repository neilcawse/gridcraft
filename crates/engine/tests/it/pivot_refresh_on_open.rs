//! GEOAPP-1850: PivotTables whose file asks for a refresh on open (`refreshOnLoad`) are rebuilt
//! from their source when the workbook opens, as Excel does, and label filters are applied on
//! refresh and kept on save.

use std::io::{Read, Write};

use gridcraft_core::{CellRef, Value};
use gridcraft_engine::{Session, io};
use gridcraft_model::{Cell, PivotLabelFilter, PivotLabelOp, Workbook};
use serde_json::json;

/// (Name, Score, Amount): each Amount a distinct power of two, so a total names its records.
const RECORDS: [(&str, f64, f64); 6] =
    [("alpha", 1.0, 10.0), ("Alpine", 2.0, 20.0), ("beta", 3.0, 40.0), ("gamma", 9.0, 80.0), ("al*x", 10.0, 160.0), ("alpha", 11.0, 320.0)];

/// A workbook with [`RECORDS`] in `Sheet1!A1:C7`, the name `AllData` for them, and a PivotTable at
/// F1 on `source` with `row` in Rows and the sum of Amount.
fn workbook(source: &str, row: &str) -> Workbook {
    let mut s = Session::new();
    s.new_workbook();
    let mut values = vec![json!(["Name", "Score", "Amount"])];
    values.extend(RECORDS.iter().map(|(n, sc, a)| json!([n, sc.to_string(), a.to_string()])));
    s.execute("range.setValues", json!({"range": "A1", "values": values})).unwrap();
    s.execute("formulas.defineName", json!({"name": "AllData", "refersTo": "=Sheet1!$A$1:$C$7"})).unwrap();
    s.execute(
        "insert.pivotTable",
        json!({"source": source, "destination": "Sheet1!F1", "rows": [row], "values": [{"field": "Amount", "func": "sum"}]}),
    )
    .unwrap();
    Workbook::clone(&s.doc().unwrap().wb)
}

fn filter(source_col: &str, op: PivotLabelOp, value: &str, value2: Option<&str>) -> PivotLabelFilter {
    PivotLabelFilter { source_col: source_col.into(), op, value: value.into(), value2: value2.map(str::to_string), ..Default::default() }
}

fn label(v: &Value) -> String {
    match v {
        Value::Text(t) => t.to_string(),
        Value::Number(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

/// The PivotTable's report: its item labels (sorted) and its grand total.
fn report(wb: &Workbook) -> (Vec<String>, f64) {
    let sh = wb.sheet(0).unwrap();
    let area = sh.pivots[0].last_range.expect("a report");
    let mut items = Vec::new();
    let mut total = f64::NAN;
    for row in area.start.row + 1..=area.end.row {
        let first = label(&sh.value(CellRef::new(row, area.start.col)));
        let value = sh.value(CellRef::new(row, area.start.col + 1));
        if first == "Grand Total" {
            total = value.as_f64().unwrap_or(f64::NAN);
        } else {
            items.push(first);
        }
    }
    items.sort();
    (items, total)
}

/// The report `records` give for those passing `pass` on the row field (Name, or Score).
fn expected(records: &[(&str, f64, f64)], by_score: bool, pass: impl Fn(&str, f64) -> bool) -> (Vec<String>, f64) {
    let mut items: Vec<String> = Vec::new();
    let mut total = 0.0;
    for &(name, score, amount) in records {
        if pass(name, score) {
            let item = if by_score { score.to_string() } else { name.to_string() };
            if !items.contains(&item) {
                items.push(item);
            }
            total += amount;
        }
    }
    items.sort();
    (items, total)
}

#[test]
fn label_filters_keep_matching_items_and_their_records_only() {
    type Case = (&'static str, PivotLabelOp, &'static str, Option<&'static str>, fn(&str, f64) -> bool);
    let cases: [Case; 10] = [
        ("Name", PivotLabelOp::Equal, "ALPHA", None, |n, _| n.eq_ignore_ascii_case("alpha")),
        ("Name", PivotLabelOp::NotEqual, "alpha", None, |n, _| !n.eq_ignore_ascii_case("alpha")),
        ("Name", PivotLabelOp::BeginsWith, "al", None, |n, _| n.to_lowercase().starts_with("al")),
        ("Name", PivotLabelOp::NotBeginsWith, "al", None, |n, _| !n.to_lowercase().starts_with("al")),
        ("Name", PivotLabelOp::Contains, "?m", None, |n, _| n.chars().skip(1).any(|c| c == 'm')),
        // `~*` is a literal star.
        ("Name", PivotLabelOp::EndsWith, "~*x", None, |n, _| n.ends_with("*x")),
        // Numbers compare as numbers: as text, "10" sorts before "2" and "9".
        ("Score", PivotLabelOp::Between, "2", Some("10"), |_, s| (2.0..=10.0).contains(&s)),
        ("Score", PivotLabelOp::NotBetween, "2", Some("10"), |_, s| !(2.0..=10.0).contains(&s)),
        ("Score", PivotLabelOp::GreaterThan, "9", None, |_, s| s > 9.0),
        ("Score", PivotLabelOp::LessThanOrEqual, "3", None, |_, s| s <= 3.0),
    ];
    for (field, op, v1, v2, pass) in cases {
        let mut wb = workbook("Sheet1!$A$1:$C$7", field);
        let unfiltered = report(&wb);
        wb.sheet_mut(0).unwrap().pivots[0].label_filters = vec![filter(field, op, v1, v2)];
        gridcraft_engine::pivot::refresh(&mut wb, 0, 0, true).unwrap();
        let got = report(&wb);
        assert_eq!(got, expected(&RECORDS, field == "Score", pass), "{field} {op:?} {v1} {v2:?}");
        assert!(got.1 < unfiltered.1, "{field} {op:?}: the filter hid nothing");
    }
}

/// The package with `edit` applied to each part whose name starts with `prefix`.
fn edit_parts(bytes: &[u8], prefix: &str, edit: impl Fn(String) -> String) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut edited = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        if name.starts_with(prefix) && name.ends_with(".xml") {
            data = edit(String::from_utf8(data).unwrap()).into_bytes();
            edited += 1;
        }
        out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(&data).unwrap();
    }
    assert_eq!(edited, 1, "parts named {prefix}…");
    out.finish().unwrap().into_inner()
}

/// The one part of the package whose name starts with `prefix`.
fn part(bytes: &[u8], prefix: &str) -> String {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut found = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        if name.starts_with(prefix) && name.ends_with(".xml") {
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            found.push(s);
        }
    }
    assert_eq!(found.len(), 1, "parts named {prefix}…");
    found.pop().unwrap()
}

/// Opens `bytes` as `file.open` does: the workbook, whether it is dirty, and the open warnings.
fn open(bytes: &[u8]) -> (Workbook, bool, Vec<String>) {
    let mut s = Session::new();
    let r = s.execute("file.open", json!({"name": "r.xlsx", "base64": io::base64_encode(bytes)})).unwrap();
    let warnings = r["warnings"].as_array().map(|w| w.iter().filter_map(|w| w.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let doc = s.doc().unwrap();
    (Workbook::clone(&doc.wb), doc.is_dirty(), warnings)
}

/// A saved workbook whose PivotTable (label-filtered to names beginning "al") shows a report the
/// source no longer gives: a record was renamed after the last refresh.
fn stale_file(source: &str) -> (Vec<u8>, (Vec<String>, f64)) {
    let mut wb = workbook(source, "Name");
    wb.sheet_mut(0).unwrap().pivots[0].label_filters = vec![filter("Name", PivotLabelOp::BeginsWith, "al", None)];
    gridcraft_engine::pivot::refresh(&mut wb, 0, 0, true).unwrap();
    let saved = report(&wb);
    wb.sheet_mut(0).unwrap().set_cell(CellRef::parse("A2").unwrap(), Cell::value(Value::text("alpaca")));
    (io::save_bytes(&wb, "r.xlsx").unwrap(), saved)
}

/// The report of [`stale_file`]'s source as it is now: record 1 renamed, still passing the filter.
fn renamed_report() -> (Vec<String>, f64) {
    let mut records = RECORDS;
    records[0].0 = "alpaca";
    expected(&records, false, |name, _| name.to_lowercase().starts_with("al"))
}

#[test]
fn refresh_on_open_rebuilds_a_stale_report_without_dirtying_the_workbook() {
    for source in ["AllData", "Sheet1!$A$1:$C$7"] {
        let (bytes, saved) = stale_file(source);
        assert!(!saved.0.contains(&"alpaca".to_string()));
        let (wb, dirty, warnings) = open(&bytes);
        assert_eq!(report(&wb), renamed_report(), "{source}");
        assert!(!dirty, "{source}");
        assert!(warnings.is_empty(), "{source}: {warnings:?}");

        // A file that doesn't ask for a refresh shows the report it saved.
        let (wb, _, _) = open(&edit_parts(&bytes, "xl/pivotCache/pivotCacheDefinition", |x| x.replace(" refreshOnLoad=\"1\"", "")));
        assert_eq!(report(&wb), saved, "{source}");
    }
}

/// [`stale_file`] on `source` with a date filter, which GridCraft doesn't apply, added to its
/// PivotTable.
fn lossy_file(source: &str) -> (Vec<u8>, (Vec<String>, f64)) {
    let (bytes, saved) = stale_file(source);
    let date = r#"<filter fld="0" type="dateNewerThan" evalOrder="-1" id="9"><autoFilter ref="A1"><filterColumn colId="0"><customFilters><customFilter operator="greaterThan" val="45000"/></customFilters></filterColumn></autoFilter></filter>"#;
    (edit_parts(&bytes, "xl/pivotTables/pivotTable", |x| x.replace("</filters>", &format!("{date}</filters>"))), saved)
}

/// The open warning that the PivotTable shows what Excel last saved.
fn says_not_refreshed(wb: &Workbook, warnings: &[String]) -> bool {
    let name = &wb.sheet(0).unwrap().pivots[0].name;
    warnings.iter().any(|w| w.contains(&format!("PivotTable \"{name}\"")) && w.contains("Excel last saved"))
}

#[test]
fn refresh_on_open_skips_a_pivot_read_with_losses_and_says_so() {
    for source in ["AllData", "Sheet1!$A$1:$C$7"] {
        let (bytes, saved) = lossy_file(source);
        let (wb, dirty, warnings) = open(&bytes);
        assert_eq!(report(&wb), saved, "{source}");
        assert!(!dirty, "{source}");
        assert!(says_not_refreshed(&wb, &warnings), "{source}: {warnings:?}");
    }
}

#[test]
fn saving_a_pivot_read_with_losses_keeps_what_excel_wrote() {
    for source in ["AllData", "Sheet1!$A$1:$C$7"] {
        let (bytes, saved) = lossy_file(source);
        let (opened, _, _) = open(&bytes);
        let resaved = io::save_bytes(&opened, "r.xlsx").unwrap();
        let table = part(&resaved, "xl/pivotTables/pivotTable");
        assert!(table.contains(r#"type="dateNewerThan""#), "{source}: the date filter was dropped: {table}");
        let (again, _, warnings) = open(&resaved);
        assert_eq!(report(&again), saved, "{source}: reopening replaced Excel's report");
        assert!(says_not_refreshed(&again, &warnings), "{source}: {warnings:?}");
    }
}

#[test]
fn an_edited_pivot_read_with_losses_is_saved_without_a_refresh_on_open() {
    let (bytes, _) = lossy_file("Sheet1!$A$1:$C$7");
    let (mut opened, _, _) = open(&bytes);
    opened.sheet_mut(0).unwrap().pivots[0].label_filters.clear();
    let resaved = io::save_bytes(&opened, "r.xlsx").unwrap();
    let cache = part(&resaved, "xl/pivotCache/pivotCacheDefinition");
    assert!(!cache.contains("refreshOnLoad=\"1\""), "{cache}");
}

#[test]
fn saving_keeps_label_filters_and_the_refresh_on_open() {
    for source in ["AllData", "Sheet1!$A$1:$C$7"] {
        let (bytes, _) = stale_file(source);
        let (opened, _, _) = open(&bytes);
        let (again, dirty, warnings) = open(&io::save_bytes(&opened, "r.xlsx").unwrap());
        assert!(!dirty && warnings.is_empty(), "{source}: {warnings:?}");
        let (a, b) = (&opened.sheet(0).unwrap().pivots[0], &again.sheet(0).unwrap().pivots[0]);
        assert_eq!(b.label_filters.iter().map(|f| (f.op, f.value.as_str())).collect::<Vec<_>>(), [(PivotLabelOp::BeginsWith, "al")], "{source}");
        assert_eq!(a.label_filters, b.label_filters, "{source}");
        assert!(b.import.refresh_on_load, "{source}");
        assert_eq!(report(&again), report(&opened), "{source}");
    }
}
