use super::{Json, Session, json, slicer_is_filtered, slicer_items};
use crate::io::{base64_encode, save_bytes};
use gridcraft_core::Value;

fn sales() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [
            ["Region", "Product", "Sales", "Date"],
            ["East", "Apples", 10, "1/15/2026"],
            ["West", "Apples", 7, "4/1/2026"],
            ["East", "Pears", 5, "1/20/2026"],
            ["West", "Pears", 4, "4/15/2026"]
        ]}),
    )
    .unwrap();
    s
}

fn pivot(s: &mut Session, rows: Json, filters: Json) -> Json {
    s.execute(
        "insert.pivotTable",
        json!({"name": "Report", "source": "Sheet1!A1:D5", "destination": "H5", "rows": rows, "values": ["Sales"], "filters": filters}),
    )
    .unwrap()["id"]
        .clone()
}

fn insert(s: &mut Session, params: Json) -> u64 {
    s.execute("insert.slicer", params).unwrap()["slicer"].as_u64().unwrap()
}

fn tiles(s: &Session, id: u64) -> Vec<(String, bool)> {
    let wb = &s.doc().unwrap().wb;
    let sl = wb.active().unwrap().slicers.iter().find(|sl| u64::from(sl.id) == id).unwrap();
    slicer_items(wb, wb.active_sheet(), sl).into_iter().map(|tile| (tile.label, tile.selected)).collect()
}

fn total(s: &Session) -> Value {
    let sh = s.doc().unwrap().wb.active().unwrap();
    sh.value(sh.pivots[0].last_range.unwrap().end)
}

fn toggle(s: &mut Session, id: u64, value: &str) {
    s.execute("slicer.toggle", json!({"slicer": id, "value": value})).unwrap();
}

#[test]
fn active_report_slicer_recomputes_totals_and_undo_restores_both_report_and_tiles() {
    let mut s = sales();
    pivot(&mut s, json!(["Region"]), json!([]));
    s.execute("selection.set", json!({"cell": "I6"})).unwrap();
    let id = insert(&mut s, json!({}));
    let initial = tiles(&s, id);
    assert_eq!(initial, [("East".into(), true), ("West".into(), true)]);
    assert_eq!(total(&s), Value::Number(26.0));

    toggle(&mut s, id, "East");
    assert_eq!(total(&s), Value::Number(15.0));
    let filtered = tiles(&s, id);
    assert_eq!(filtered, [("East".into(), true), ("West".into(), false)]);
    s.execute("slicer.clear", json!({"slicer": id})).unwrap();
    assert_eq!(total(&s), Value::Number(26.0));
    assert_eq!(tiles(&s, id), initial);

    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(total(&s), Value::Number(15.0));
    assert_eq!(tiles(&s, id), filtered);
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(total(&s), Value::Number(26.0));
    assert_eq!(tiles(&s, id), initial);

    toggle(&mut s, id, "West");
    assert_eq!(total(&s), Value::Number(11.0));
    s.execute("slicer.selectAll", json!({"slicer": id, "replace": false})).unwrap();
    assert_eq!(total(&s), Value::Number(26.0));
    assert_eq!(tiles(&s, id), initial);
}

#[test]
fn changing_an_off_axis_slicer_refuses_to_overwrite_an_adjacent_formula_unless_requested() {
    let mut s = sales();
    s.execute("cell.set", json!({"cell": "B5", "input": "Plums"})).unwrap();
    s.execute("cell.set", json!({"cell": "B4", "input": "Apples"})).unwrap();
    pivot(&mut s, json!(["Product"]), json!([]));
    // The active cell is outside the report, but the selection intersects its top left.
    s.execute("selection.set", json!({"range": "G4:H5"})).unwrap();
    let id = insert(&mut s, json!({"field": "Region"}));
    let cell = s.doc().unwrap().wb.active().unwrap().pivots[0].last_range.unwrap().end;
    toggle(&mut s, id, "East");
    s.execute("cell.set", json!({"cell": cell.a1(), "input": "=1+2"})).unwrap();
    let report = s.doc().unwrap().wb.active().unwrap().pivots[0].last_range;

    let err = s.execute("slicer.toggle", json!({"slicer": id, "value": "West", "replace": false})).unwrap_err().to_string();
    assert!(err.contains(&cell.a1()), "{err}");
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert!(sh.cell(cell).unwrap().formula.is_some(), "the adjacent formula remains");
    assert_eq!(sh.value(cell), Value::Number(3.0));
    assert_eq!(sh.pivots[0].last_range, report);
    assert_eq!(total(&s), Value::Number(15.0));
    assert_eq!(tiles(&s, id), [("East".into(), true), ("West".into(), false)]);

    s.execute("slicer.toggle", json!({"slicer": id, "value": "West", "replace": true})).unwrap();
    assert_eq!(s.doc().unwrap().wb.active().unwrap().value(cell), Value::Number(11.0));
    assert_eq!(total(&s), Value::Number(11.0));
}

#[test]
fn clearing_a_slicer_requires_consent_to_replace_cells_in_the_restored_report() {
    let mut s = sales();
    pivot(&mut s, json!(["Region"]), json!([]));
    let sh = s.doc().unwrap().wb.active().unwrap();
    let end = sh.pivots[0].last_range.unwrap().end;
    let id = insert(&mut s, json!({"field": "Region"}));
    toggle(&mut s, id, "East");
    s.execute("cell.set", json!({"cell": end.a1(), "input": "Notes"})).unwrap();
    for command in ["slicer.clear", "slicer.selectAll"] {
        let err = s.execute(command, json!({"slicer": id})).unwrap_err().to_string();
        assert!(err.contains(&end.a1()), "{err}");
        assert_eq!(s.doc().unwrap().wb.active().unwrap().value(end), Value::text("Notes"));
        assert_eq!(total(&s), Value::Number(15.0));
        assert_eq!(tiles(&s, id), [("East".into(), true), ("West".into(), false)]);
    }

    s.execute("slicer.clear", json!({"slicer": id, "replace": true})).unwrap();
    assert_eq!(s.doc().unwrap().wb.active().unwrap().value(end), Value::Number(26.0));
    assert_eq!(tiles(&s, id), [("East".into(), true), ("West".into(), true)]);
}

#[test]
fn unicode_case_variants_share_one_tile_and_all_matching_source_rows() {
    let mut s = sales();
    s.execute("range.setValues", json!({"range": "A2", "values": [["Éclair"], ["éclair"], ["ÉCLAIR "], ["West"]]})).unwrap();
    pivot(&mut s, json!(["Region"]), json!([]));
    let id = insert(&mut s, json!({}));
    assert_eq!(tiles(&s, id), [("West".into(), true), ("Éclair".into(), true), ("ÉCLAIR ".into(), true)]);

    toggle(&mut s, id, "éCLAIR");
    assert_eq!(total(&s), Value::Number(17.0));
    assert_eq!(tiles(&s, id), [("West".into(), false), ("Éclair".into(), true), ("ÉCLAIR ".into(), false)]);

    s.execute("slicer.toggle", json!({"slicer": id, "value": "ÉCLAIR ", "multi": true})).unwrap();
    assert_eq!(total(&s), Value::Number(22.0));
    s.execute("slicer.toggle", json!({"slicer": id, "value": "Éclair", "multi": true})).unwrap();
    assert_eq!(total(&s), Value::Number(5.0));
    assert_eq!(tiles(&s, id), [("West".into(), false), ("Éclair".into(), false), ("ÉCLAIR ".into(), true)]);
}

#[test]
fn scientific_slicer_key_filters_formatted_source_values() {
    let mut s = sales();
    s.execute("range.setValues", json!({"range": "A2", "values": [[1e15], [2e15], [1e15], [2e15]]})).unwrap();
    s.execute("home.numberFormat", json!({"range": "A2:A5", "code": "#,##0"})).unwrap();
    pivot(&mut s, json!(["Region"]), json!([]));
    let id = insert(&mut s, json!({}));
    toggle(&mut s, id, "1E+15");
    assert_eq!(total(&s), Value::Number(15.0));
    assert_eq!(tiles(&s, id).into_iter().map(|(_, selected)| selected).collect::<Vec<_>>(), [true, false]);
}

#[test]
fn inserted_slicer_keeps_tile_order_through_xlsx() {
    let mut s = sales();
    s.execute("range.setValues", json!({"range": "A2", "values": [["Zulu"], ["Alpha"], ["Zulu"], ["Alpha"]]})).unwrap();
    pivot(&mut s, json!(["Region"]), json!([]));
    let id = insert(&mut s, json!({}));
    let before = tiles(&s, id);
    let path = "report.xlsx";
    let bytes = save_bytes(&s.doc().unwrap().wb, path).unwrap();
    let mut reopened = Session::new();
    reopened.execute("file.open", json!({"name": path, "base64": base64_encode(&bytes)})).unwrap();
    let reopened_id = reopened.doc().unwrap().wb.active().unwrap().slicers[0].id;
    assert_eq!(tiles(&reopened, u64::from(reopened_id)), before);
}

#[test]
fn outside_a_table_or_pivot_slicer_does_not_fall_back_to_the_last_report() {
    let mut s = sales();
    let pt = pivot(&mut s, json!(["Region"]), json!([]));
    s.execute("selection.set", json!({"cell": "A2"})).unwrap();
    let err = s.execute("insert.slicer", json!({})).unwrap_err().to_string();
    assert!(err.contains("Select a cell inside a Table or PivotTable to insert a slicer."), "{err}");
    assert!(!err.contains("pass"), "{err}");
    assert!(s.execute("insert.slicer", json!({"pivot": pt, "field": "missing"})).is_err());
    assert!(s.doc().unwrap().wb.active().unwrap().slicers.is_empty());
}

#[test]
fn slicers_share_report_filters_across_widgets_and_refresh_without_erasing_other_fields() {
    let mut s = sales();
    let pt = pivot(&mut s, json!(["Product"]), json!(["Region"]));
    // Explicit bindings work even with the cursor outside the report, by name or ID.
    s.execute("selection.set", json!({"cell": "A2"})).unwrap();
    let region = insert(&mut s, json!({"pivot": "report", "field": "region"}));
    let product = insert(&mut s, json!({"pivot": pt, "field": "Product"}));
    toggle(&mut s, region, "East");
    toggle(&mut s, product, "Apples");
    let same_product = insert(&mut s, json!({"pivot": "Report", "field": "Product"}));
    assert_eq!(tiles(&s, same_product), tiles(&s, product));
    assert_eq!(total(&s), Value::Number(10.0));

    s.execute("slicer.delete", json!({"slicer": product})).unwrap();
    assert_eq!(total(&s), Value::Number(10.0));
    s.execute("cell.set", json!({"cell": "C2", "input": "20"})).unwrap();
    s.execute("pivot.refresh", json!({"pivot": "Report"})).unwrap();
    assert_eq!(total(&s), Value::Number(20.0));
    assert_eq!(tiles(&s, same_product), [("Apples".into(), true), ("Pears".into(), false)]);

    s.execute("slicer.clear", json!({"slicer": region})).unwrap();
    assert_eq!(total(&s), Value::Number(27.0));
    let sh = s.doc().unwrap().wb.active().unwrap();
    let top = sh.pivots[0].last_range.unwrap().start;
    assert_eq!(sh.value(top), Value::text("Region"), "the pre-existing report filter row remains");
}

#[test]
fn grouped_field_tiles_use_the_report_group_labels() {
    let mut s = sales();
    pivot(&mut s, json!([{"field": "Date", "group": "months"}]), json!([]));
    let id = insert(&mut s, json!({"field": "Date"}));
    assert_eq!(tiles(&s, id), [("Jan".into(), true), ("Apr".into(), true)]);
    toggle(&mut s, id, "Apr");
    assert_eq!(total(&s), Value::Number(11.0));
}

#[test]
fn native_round_trip_preserves_an_off_axis_slicer_without_adding_a_report_filter_row() {
    let mut s = sales();
    pivot(&mut s, json!(["Product"]), json!([]));
    let original_range = s.doc().unwrap().wb.active().unwrap().pivots[0].last_range;
    let first = insert(&mut s, json!({"field": "Region"}));
    toggle(&mut s, first, "East");
    // An independently created slicer sees the same selection and can still clear after deletion.
    let surviving = insert(&mut s, json!({"pivot": "Report", "field": "Region"}));
    s.execute("slicer.delete", json!({"slicer": first})).unwrap();
    assert_eq!(total(&s), Value::Number(15.0));
    let sh = s.doc().unwrap().wb.active().unwrap();
    assert_eq!(sh.pivots[0].last_range.unwrap().start, original_range.unwrap().start);

    let path = "report.scjson";
    let bytes = save_bytes(&s.doc().unwrap().wb, path).unwrap();
    let mut reopened = Session::new();
    reopened.execute("file.open", json!({"name": path, "base64": base64_encode(&bytes)})).unwrap();
    assert_eq!(tiles(&reopened, surviving), [("East".into(), true), ("West".into(), false)]);
    assert_eq!(total(&reopened), Value::Number(15.0));
    reopened.execute("slicer.clear", json!({"slicer": surviving})).unwrap();
    assert_eq!(total(&reopened), Value::Number(26.0));
    assert_eq!(reopened.doc().unwrap().wb.active().unwrap().pivots[0].last_range, original_range);
}

#[test]
fn renaming_a_report_sheet_keeps_a_slicer_on_another_sheet_connected() {
    let mut s = sales();
    pivot(&mut s, json!(["Region"]), json!([]));
    let id = insert(&mut s, json!({}));
    s.execute("home.insertSheet", json!({"name": "Dashboard"})).unwrap();
    // Native workbooks can hold a report's slicer on a separate dashboard sheet.
    let wb = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb);
    let slicer = wb.sheet_mut(0).unwrap().slicers.remove(0);
    wb.sheet_mut(1).unwrap().slicers.push(slicer);

    s.execute("sheet.rename", json!({"sheet": "Sheet1", "name": "West Sales"})).unwrap();
    toggle(&mut s, id, "West");
    assert_eq!(tiles(&s, id), [("East".into(), false), ("West".into(), true)]);
    s.execute("sheet.activate", json!({"sheet": "West Sales"})).unwrap();
    assert_eq!(total(&s), Value::Number(11.0));
}

#[test]
fn a_copied_slicers_filter_does_not_leak_to_the_original_report() {
    let mut s = sales();
    pivot(&mut s, json!(["Product"]), json!([]));
    let original = insert(&mut s, json!({"field": "Region"}));
    toggle(&mut s, original, "East");
    s.execute("sheet.move", json!({"sheet": "Sheet1", "to": 1, "copy": true})).unwrap();
    let copy = u64::from(s.doc().unwrap().wb.active().unwrap().slicers[0].id);
    assert_ne!(copy, original);
    assert_eq!(tiles(&s, copy), [("East".into(), true), ("West".into(), false)]);
    s.execute("slicer.clear", json!({"slicer": copy})).unwrap();
    assert_eq!(total(&s), Value::Number(26.0));

    s.execute("sheet.activate", json!({"sheet": "Sheet1"})).unwrap();
    assert_eq!(tiles(&s, original), [("East".into(), true), ("West".into(), false)]);
    assert_eq!(total(&s), Value::Number(15.0));
}

#[test]
fn legacy_native_table_slicer_with_flat_keys_still_filters_its_table() {
    let mut s = sales();
    s.execute("insert.table", json!({"range": "A1:D5", "name": "SalesTable"})).unwrap();
    let path = "legacy.json";
    let bytes = save_bytes(&s.doc().unwrap().wb, path).unwrap();
    let mut book: Json = serde_json::from_slice(&bytes).unwrap();
    // The exact slicer object shape emitted by native workbooks before PivotTable binding.
    book["sheets"][0]["slicers"] = json!([{
        "id": 42, "table": "SalesTable", "column": "Region", "caption": "Region",
        "anchor": {"cell": {"row": 1, "col": 5}, "dx": 4.0, "dy": 4.0, "width": 168.0, "height": 200.0, "mode": "MoveOnly"},
        "selected": ["East"], "columns": 1
    }]);
    let mut reopened = Session::new();
    reopened.execute("file.open", json!({"name": path, "base64": base64_encode(&serde_json::to_vec(&book).unwrap())})).unwrap();
    assert_eq!(tiles(&reopened, 42), [("East".into(), true), ("West".into(), false)]);
    toggle(&mut reopened, 42, " West ");
    let wb = &reopened.doc().unwrap().wb;
    let sh = wb.active().unwrap();
    assert!(slicer_is_filtered(wb, &sh.slicers[0]));
    assert!(sh.is_row_filtered(1));
    assert!(!sh.is_row_filtered(2));
    assert!(matches!(&sh.slicers[0].source, gridcraft_model::SlicerSource::Table { selected: Some(values), .. } if values == &["West"]));
    assert!(matches!(&sh.tables[0].filter[0].1,
        gridcraft_model::FilterCriterion::Values { values, .. } if values == &["West"]));
}
