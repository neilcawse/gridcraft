//! PivotTables made from consolidation ranges or scenarios: refresh and reference following.

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{
    PivotCacheField, PivotCacheKind, PivotCachedSource, PivotConsolidation, PivotField, PivotFilter, PivotRangeSet, PivotTable, PivotValue,
};
use serde_json::json;

use crate::Session;

fn sheet_index(s: &Session, name: &str) -> usize {
    s.doc().unwrap().wb.sheets.iter().position(|sh| sh.name == name).unwrap()
}

/// Sheet "Data" with two cross-tabs (A1:B3, D1:E2) and sheet "Report" (active) holding a
/// PivotTable with `cached` as its source, Row on rows, Column on columns, Sum of Value, and one
/// report filter per page field.
fn with_pivot(cached: PivotCachedSource) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("sheet.rename", json!({"name": "Data"})).unwrap();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Name", "Value"], ["Cake", 25], ["Muffin", 17]]})).unwrap();
    s.execute("range.setValues", json!({"range": "D1", "values": [["Name", "Tax"], ["Cake", 1.21]]})).unwrap();
    s.execute("home.insertSheet", json!({"name": "Report"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": "Report"})).unwrap();
    let pages = cached.fields.iter().filter(|f| f.name.starts_with("Page")).map(|f| PivotFilter { source_col: f.name.clone(), ..Default::default() });
    let pt = PivotTable {
        name: "PT".into(),
        anchor: CellRef::parse("A4").unwrap(),
        rows: vec![PivotField { source_col: "Row".into(), ..Default::default() }],
        columns: vec![PivotField { source_col: "Column".into(), ..Default::default() }],
        values: vec![PivotValue { source_col: "Value".into(), name: "Sum of Value".into(), ..Default::default() }],
        filters: pages.collect(),
        cached: Some(cached),
        ..Default::default()
    };
    let d = s.doc_mut().unwrap();
    let wb = std::sync::Arc::make_mut(&mut d.wb);
    let si = wb.active_sheet();
    wb.sheet_mut(si).unwrap().pivots.push(pt);
    s
}

fn fields(names: &[&str]) -> Vec<PivotCacheField> {
    names.iter().map(|n| PivotCacheField { name: (*n).into(), ..Default::default() }).collect()
}

fn consolidation(auto_page: bool) -> PivotCachedSource {
    PivotCachedSource {
        kind: PivotCacheKind::Consolidation(PivotConsolidation {
            auto_page,
            pages: vec![vec!["Cakes".into(), "Taxes".into()]],
            ranges: vec![
                PivotRangeSet { source: "Data!$A$1:$B$3".into(), items: vec![Some(0)] },
                PivotRangeSet { source: "Data!$D$1:$E$2".into(), items: vec![Some(1)] },
            ],
        }),
        fields: fields(&["Row", "Column", "Value", "Page1"]),
        records: None,
        options: Default::default(),
        record_dates: Default::default(),
    }
}

fn pt(s: &Session) -> PivotTable {
    let wb = &s.doc().unwrap().wb;
    wb.sheet(sheet_index(s, "Report")).unwrap().pivots[0].clone()
}

fn ranges(s: &Session) -> Vec<String> {
    pt(s).consolidation_ranges().iter().map(|r| r.source.clone()).collect()
}

/// The largest number in the report (its grand total).
fn grand_total(s: &Session) -> f64 {
    let p = pt(s);
    let r = p.last_range.expect("a report");
    let wb = &s.doc().unwrap().wb;
    let sh = wb.sheet(sheet_index(s, "Report")).unwrap();
    let mut best = f64::MIN;
    for row in r.start.row..=r.end.row {
        for col in r.start.col..=r.end.col {
            if let Value::Number(n) = sh.value(CellRef::new(row, col)) {
                best = best.max(n);
            }
        }
    }
    best
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn consolidation_refresh_reads_its_ranges_and_caches_the_records() {
    let mut s = with_pivot(consolidation(false));
    let r = s.execute("pivot.refresh", json!({})).unwrap();
    assert_eq!(r["records"], 3, "{r}");
    assert!(close(grand_total(&s), 43.21), "{}", grand_total(&s));
    let cached = pt(&s).cached.unwrap();
    let t = Value::text;
    assert_eq!(
        cached.records.as_deref().unwrap(),
        &vec![
            vec![t("Cake"), t("Value"), Value::number(25.0), t("Cakes")],
            vec![t("Muffin"), t("Value"), Value::number(17.0), t("Cakes")],
            vec![t("Cake"), t("Tax"), Value::number(1.21), t("Taxes")],
        ]
    );
    assert_eq!(cached.fields[0].items, vec![t("Cake"), t("Muffin")]);
    assert_eq!(cached.fields[3].items, vec![t("Cakes"), t("Taxes")]);
    // A changed range cell shows on the next refresh.
    s.execute("range.setValues", json!({"range": "Data!B2", "values": [[30]]})).unwrap();
    s.execute("pivot.refresh", json!({})).unwrap();
    assert!(close(grand_total(&s), 48.21), "{}", grand_total(&s));
}

#[test]
fn consolidation_the_documentation_does_not_settle_keeps_its_records() {
    let mut s = with_pivot(consolidation(false));
    s.execute("pivot.refresh", json!({})).unwrap();
    let before = pt(&s).cached;
    // A text value cell: the documented rule covers number cells only.
    s.execute("range.setValues", json!({"range": "Data!B3", "values": [["n/a"]]})).unwrap();
    let e = s.execute("pivot.refresh", json!({})).unwrap_err().to_string();
    assert!(e.contains("Data!B3") && e.contains("isn't documented"), "{e}");
    assert_eq!(pt(&s).cached, before, "the cached records stay");
    assert!(close(grand_total(&s), 43.21));
    let all = s.execute("data.refreshAll", json!({})).unwrap();
    assert_eq!(all["refreshed"], 0, "{all}");
    assert!(all["errors"][0]["error"].as_str().unwrap().contains("isn't documented"), "{all}");
    // A blank value cell too.
    s.execute("range.setValues", json!({"range": "Data!B3", "values": [[null]]})).unwrap();
    assert!(s.execute("pivot.refresh", json!({})).unwrap_err().to_string().contains("a blank value"));
}

#[test]
fn consolidation_with_an_automatic_page_field_is_not_refreshed() {
    let mut s = with_pivot(consolidation(true));
    let e = s.execute("pivot.refresh", json!({})).unwrap_err().to_string();
    assert!(e.contains("page field created for the consolidation ranges"), "{e}");
}

#[test]
fn scenario_report_is_not_refreshed() {
    let records = vec![
        vec![Value::text("Original"), Value::text("Someone"), Value::number(30.25)],
        vec![Value::text("Expensive"), Value::text("Someone"), Value::number(151.25)],
    ];
    let mut cached = PivotCachedSource {
        kind: PivotCacheKind::Scenario,
        fields: fields(&["$B$2:$B$3", "$B$2:$B$3 by", "res $B$5"]),
        records: None,
        options: Default::default(),
        record_dates: Default::default(),
    };
    cached.set_records(records.clone());
    let mut s = with_pivot(cached);
    {
        let d = s.doc_mut().unwrap();
        let wb = std::sync::Arc::make_mut(&mut d.wb);
        let si = wb.active_sheet();
        let p = &mut wb.sheet_mut(si).unwrap().pivots[0];
        p.rows[0].source_col = "$B$2:$B$3".into();
        p.columns.clear();
        p.values[0].source_col = "res $B$5".into();
        p.filters = vec![PivotFilter { source_col: "$B$2:$B$3 by".into(), ..Default::default() }];
    }
    let e = s.execute("pivot.refresh", json!({})).unwrap_err().to_string();
    assert_eq!(e, crate::pivot::SCENARIO_REFRESH);
    let all = s.execute("data.refreshAll", json!({})).unwrap();
    assert_eq!(all["errors"][0]["error"], crate::pivot::SCENARIO_REFRESH, "{all}");
    assert_eq!(pt(&s).cached.unwrap().records.as_deref(), Some(&records));
    // Layout changes still recompute the report from the cached records.
    s.execute("pivot.addField", json!({"field": "$B$2:$B$3 by", "area": "columns"})).unwrap();
    assert!(close(grand_total(&s), 181.5), "{}", grand_total(&s));
    s.execute("edit.undo", json!({})).unwrap();
    assert!(pt(&s).columns.is_empty());
    assert_eq!(pt(&s).cached.unwrap().records.as_deref(), Some(&records));
    // Its source can't be changed to a range.
    assert!(s.execute("pivot.changeSource", json!({"source": "Data!$A$1:$B$3"})).is_err());
}

#[test]
fn consolidation_ranges_follow_sheet_and_line_edits() {
    let mut s = with_pivot(consolidation(false));
    s.execute("pivot.refresh", json!({})).unwrap();
    s.execute("sheet.rename", json!({"sheet": sheet_index(&s, "Data"), "name": "Src Data"})).unwrap();
    assert_eq!(ranges(&s), ["'Src Data'!$A$1:$B$3", "'Src Data'!$D$1:$E$2"]);
    s.execute("sheet.activate", json!({"sheet": "Src Data"})).unwrap();
    s.execute("home.insertRows", json!({"rows": "1:1"})).unwrap();
    assert_eq!(ranges(&s), ["'Src Data'!$A$2:$B$4", "'Src Data'!$D$2:$E$3"]);
    s.execute("home.deleteColumns", json!({"cols": "C"})).unwrap();
    assert_eq!(ranges(&s), ["'Src Data'!$A$2:$B$4", "'Src Data'!$C$2:$D$3"]);
    s.execute("home.insertColumns", json!({"cols": "A"})).unwrap();
    assert_eq!(ranges(&s), ["'Src Data'!$B$2:$C$4", "'Src Data'!$D$2:$E$3"]);
    s.execute("sheet.move", json!({"sheet": sheet_index(&s, "Src Data"), "to": 0})).unwrap();
    assert_eq!(ranges(&s), ["'Src Data'!$B$2:$C$4", "'Src Data'!$D$2:$E$3"]);
    // The moved ranges still read the same cells.
    s.execute("sheet.activate", json!({"sheet": "Report"})).unwrap();
    s.execute("pivot.refresh", json!({})).unwrap();
    assert!(close(grand_total(&s), 43.21), "{}", grand_total(&s));
}

#[test]
fn only_explicit_consolidation_refresh_reads_source_edits_and_undo_restores_cache() {
    let mut s = with_pivot(consolidation(false));
    s.execute("pivot.refresh", json!({})).unwrap();
    let before = pt(&s).cached;
    s.execute("range.setValues", json!({"range":"Data!B2","values":[[30]]})).unwrap();
    s.execute("pivot.layout", json!({"layout":"tabular"})).unwrap();
    assert_eq!(pt(&s).cached, before);
    assert!(close(grand_total(&s), 43.21));
    let result = s.execute("data.refreshAll", json!({})).unwrap();
    assert_eq!(result["refreshed"], 1);
    assert!(close(grand_total(&s), 48.21));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(pt(&s).cached, before);
    assert!(close(grand_total(&s), 43.21));
}

#[test]
fn consolidation_refuses_to_overwrite_its_second_source_range() {
    let mut cached = consolidation(false);
    if let PivotCacheKind::Consolidation(c) = &mut cached.kind {
        c.ranges[1].source = "Report!$A$4:$B$5".into();
    }
    let mut s = with_pivot(cached);
    s.execute("range.setValues", json!({"range":"A4","values":[["Name","Tax"],["Cake",1.21]]})).unwrap();
    let before = pt(&s).cached;
    let e = s.execute("pivot.refresh", json!({"replace":true})).unwrap_err().to_string();
    assert!(e.contains("can't overlap its source data"), "{e}");
    let wb = &s.doc().unwrap().wb;
    assert_eq!(wb.sheet(wb.active_sheet()).unwrap().value(CellRef::parse("B5").unwrap()), Value::number(1.21));
    assert_eq!(pt(&s).cached, before);
}

#[test]
fn scenario_without_records_refuses_refresh_and_layout_and_keeps_stored_appearance() {
    let mut cached = consolidation(false);
    cached.kind = PivotCacheKind::Scenario;
    cached.options.save_data = Some(false);
    cached.options.refresh_on_load = Some(true);
    let mut s = with_pivot(cached);
    s.execute("range.setValues", json!({"range":"A4","values":[["Stored report"]]})).unwrap();
    let w = &mut s.doc_mut().unwrap().wb;
    let wb = std::sync::Arc::make_mut(w);
    let si = wb.active_sheet();
    let pt = &mut wb.sheet_mut(si).unwrap().pivots[0];
    pt.last_range = gridcraft_core::RangeRef::parse("A4:C8");
    pt.style = "PivotStyleMedium9".into();
    let (back, _) = gridcraft_xlsx::read_xlsx(&gridcraft_xlsx::write_xlsx(wb).unwrap()).unwrap();
    let si = back.sheet_index("Report").unwrap();
    let sh = back.sheet(si).unwrap();
    let c = CellRef::parse("A4").unwrap();
    assert_eq!(sh.value(c), Value::text("Stored report"));
    assert_eq!(crate::display::cell_look(&back, si, sh, c, &mut crate::cf::CfCache::default()).style, *back.styles.get(sh.style_id(c)));
    for (cmd, params) in [("pivot.refresh", json!({})), ("pivot.layout", json!({"layout":"tabular"}))] {
        let e = s.execute(cmd, params).unwrap_err().to_string();
        assert!(e.contains("didn't save this PivotTable's source data"), "{e}");
    }
}

#[test]
fn consolidation_source_sheet_deletion_marks_its_ranges_broken_without_losing_the_report() {
    let mut s = with_pivot(consolidation(false));
    s.execute("pivot.refresh", json!({})).unwrap();
    s.execute("home.deleteSheet", json!({"sheet": sheet_index(&s, "Data")})).unwrap();
    assert_eq!(ranges(&s), ["#REF!", "#REF!"]);
    assert!(s.execute("pivot.refresh", json!({})).is_err());
    assert!(close(grand_total(&s), 43.21));
    let (bytes, report) =
        gridcraft_xlsx::write_xlsx_named_with(&s.doc().unwrap().wb, gridcraft_xlsx::XlsxKind::Workbook, "book.xlsx", Default::default()).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("source \"#REF!\" can't be found")), "{:?}", report.warnings);
    assert!(gridcraft_xlsx::read_xlsx(&bytes).unwrap().0.sheet(0).unwrap().pivots.is_empty());
}

#[test]
fn refresh_clears_an_imported_invalid_cache_flag() {
    let mut cached = consolidation(false);
    cached.options.invalid = Some(true);
    let mut s = with_pivot(cached);
    s.execute("pivot.refresh", json!({})).unwrap();
    assert_eq!(pt(&s).cached.unwrap().options.invalid, None);
    let bytes = gridcraft_xlsx::write_xlsx(&s.doc().unwrap().wb).unwrap();
    let (back, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
    let si = back.sheet_index("Report").unwrap();
    assert_eq!(back.sheet(si).unwrap().pivots[0].cached.as_ref().unwrap().options.invalid, None);
}
