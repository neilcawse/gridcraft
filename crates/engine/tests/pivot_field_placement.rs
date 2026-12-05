use gridcraft_core::{CellRef, Value};
use gridcraft_engine::Session;
use serde_json::{Value as Json, json};

fn pivot(layout: Json) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [
            ["Region", "Team", "Quarter", "Channel", "Market", "Sales"],
            ["East", "Oak", "Q1", "Web", "Local", 10],
            ["East", "Ash", "Q2", "Store", "Local", 20],
            ["West", "Pine", "Q1", "Web", "Export", 40],
            ["East", "Pine", "Q1", "Web", "Export", 10]
        ]}),
    )
    .unwrap();
    s.execute("selection.set", json!({"cell":"A1"})).unwrap();
    s.execute("insert.pivotTable", layout).unwrap();
    s
}

fn cell(s: &Session, a1: &str) -> Value {
    s.active().unwrap().wb.active().unwrap().value(CellRef::parse(a1).unwrap())
}

fn move_field(s: &mut Session, from: &str, index: usize, to: &str, pane_position: usize) {
    s.execute("pivot.moveField", json!({"from": from, "index": index, "to": to, "panePosition": pane_position})).unwrap();
}

#[test]
fn moving_row_and_column_fields_reorders_sheet_headers_and_is_undoable() {
    let mut s = pivot(json!({"rows":["Region", "Team"], "columns":["Channel", "Quarter"], "values":["Sales"]}));
    s.execute("pivot.layout", json!({"layout":"tabular", "subtotals":false})).unwrap();
    assert_eq!(cell(&s, "A5"), "Region".into());
    assert_eq!(cell(&s, "C4"), "Store".into());
    move_field(&mut s, "rows", 1, "rows", 0);
    assert_eq!(cell(&s, "A5"), "Team".into());
    assert_eq!(cell(&s, "B5"), "Region".into());
    move_field(&mut s, "columns", 0, "columns", 1);
    assert_eq!(cell(&s, "C4"), "Q1".into());
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(cell(&s, "C4"), "Store".into());
    assert_eq!(cell(&s, "A5"), "Team".into());
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(cell(&s, "A5"), "Region".into());
}

#[test]
fn report_filter_positions_skip_hidden_axis_filters_and_keep_selections() {
    let mut s = pivot(json!({"rows":["Region"], "values":["Sales"], "filters":["Channel"], "destination":"Sheet1!H8"}));
    s.execute("pivot.filter", json!({"field":"Region", "selected":["East"]})).unwrap();
    s.execute("pivot.addField", json!({"field":"Market", "area":"filters", "panePosition":1})).unwrap();
    s.execute("pivot.filter", json!({"field":"Market", "selected":["Local"]})).unwrap();
    move_field(&mut s, "filters", 1, "filters", 0);
    assert_eq!(cell(&s, "H5"), "Market".into());
    assert_eq!(cell(&s, "I5"), "Local".into());
    assert_eq!(cell(&s, "H6"), "Channel".into());
    assert_eq!(cell(&s, "I10"), Value::Number(30.0));
    move_field(&mut s, "rows", 0, "filters", 1);
    let f = s.execute("pivot.fields", json!({})).unwrap();
    let filters: Vec<_> = f["filters"].as_array().unwrap().iter().map(|f| (&f["field"], &f["selected"])).collect();
    assert_eq!(filters, vec![(&json!("Market"), &json!(["Local"])), (&json!("Region"), &json!(["East"])), (&json!("Channel"), &Json::Null)]);
}

#[test]
fn repeated_values_edit_reorder_move_and_remove_by_index() {
    let mut s = pivot(json!({"rows":["Sales"], "values":["Sales"]}));
    s.execute("cell.set", json!({"cell":"C4", "input":"Notes"})).unwrap();
    let err = s.execute("pivot.addField", json!({"field":"Sales", "area":"values", "replace":false})).unwrap_err().to_string();
    assert!(err.contains("C4"), "{err}");
    assert_eq!(cell(&s, "C4"), "Notes".into());
    assert_eq!(s.execute("pivot.fields", json!({})).unwrap()["values"].as_array().unwrap().len(), 1);
    s.execute("cell.set", json!({"cell":"C4", "input":""})).unwrap();
    s.execute("pivot.addField", json!({"field":"Sales", "area":"values", "panePosition":1})).unwrap();
    assert_eq!(cell(&s, "B3"), "Sum of Sales".into());
    assert_eq!(cell(&s, "C3"), "Sum of Sales2".into());
    s.execute("pivot.valueSettings", json!({"index":1, "func":"count"})).unwrap();
    assert_eq!(cell(&s, "C3"), "Count of Sales".into());
    s.execute("pivot.valueSettings", json!({"index":1, "name":"Share of records", "showAs":"percentOfGrandTotal"})).unwrap();
    assert_eq!(cell(&s, "B4"), Value::Number(20.0));
    assert_eq!(cell(&s, "C4"), Value::Number(0.5));
    move_field(&mut s, "values", 1, "values", 0);
    assert_eq!(cell(&s, "B3"), "Share of records".into());
    assert_eq!(cell(&s, "B4"), Value::Number(0.5));
    assert_eq!(cell(&s, "C4"), Value::Number(20.0));
    assert!(s.execute("cell.set", json!({"cell":"C4", "input":"999"})).is_err());
    assert_eq!(cell(&s, "C4"), Value::Number(20.0));
    assert!(s.execute("pivot.removeField", json!({"area":"values", "index":2})).is_err());
    s.execute("pivot.removeField", json!({"area":"values", "index":0})).unwrap();
    assert_eq!(cell(&s, "A4").display(), "10");
    assert_eq!(cell(&s, "B3"), "Sum of Sales".into());
    assert_eq!(cell(&s, "C4"), Value::Empty);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(cell(&s, "B3"), "Share of records".into());
    move_field(&mut s, "values", 0, "filters", 0);
    let f = s.execute("pivot.fields", json!({})).unwrap();
    assert_eq!(f["filters"][0]["field"], "Sales");
    assert_eq!(f["values"].as_array().unwrap().len(), 1);
    assert_eq!(f["values"][0]["name"], "Sum of Sales");
    s.execute("pivot.addField", json!({"field":"Sales", "area":"values"})).unwrap();
    s.execute("pivot.removeField", json!({"field":"Sales"})).unwrap();
    let f = s.execute("pivot.fields", json!({})).unwrap();
    assert_eq!(f["values"], json!([]));
    assert_eq!(f["filters"], json!([]));
}

#[test]
fn row_placement_can_cross_the_values_axis_without_an_extra_edit() {
    let mut s = pivot(json!({"rows":["Region"], "values":["Sales", "Sales"]}));
    s.execute("pivot.moveField", json!({"field":"Σ Values", "from":"columns", "to":"rows", "panePosition":1})).unwrap();
    assert_eq!(cell(&s, "A4"), "East".into());
    move_field(&mut s, "rows", 0, "rows", 1);
    assert_eq!(cell(&s, "A4"), "Sum of Sales".into());
    assert_eq!(cell(&s, "A5"), "East".into());
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(cell(&s, "A4"), "East".into());
}

#[test]
fn null_index_falls_back_to_the_field_name() {
    let mut s = pivot(json!({"rows":["Region", "Team"], "values":["Sales"]}));
    s.execute("pivot.moveField", json!({"field":"Team", "index":null, "from":"rows", "to":"rows", "panePosition":0})).unwrap();
    let layout = s.execute("pivot.fields", json!({})).unwrap();
    assert_eq!(layout["rows"][0]["field"], "Team");
    assert!(s.execute("pivot.removeField", json!({"field":"Sales", "index":-1, "area":"values"})).is_err());
    assert_eq!(cell(&s, "B3"), "Sum of Sales".into());
    s.execute("pivot.removeField", json!({"field":"Sales", "index":null, "area":"values"})).unwrap();
    let layout = s.execute("pivot.fields", json!({})).unwrap();
    assert_eq!(layout["values"], json!([]));
}
