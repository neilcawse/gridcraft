//! PivotTables: write → read round trips, package structure, hostile pivot parts.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::Arc;

use gridcraft_core::date::serial_from_ymd;
use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::*;

use super::minimal;
use crate::xml;
use crate::{read_xlsx, write_xlsx};

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}
fn rr(a: &str) -> RangeRef {
    RangeRef::parse(a).unwrap()
}

fn date(y: i64, m: i64, d: i64) -> f64 {
    serial_from_ymd(gridcraft_core::DateSystem::D1900, y, m, d).unwrap()
}

fn field(name: &str) -> PivotField {
    PivotField { source_col: name.into(), ..PivotField::default() }
}

/// Source data on "Data" (A1:F9, also table "SalesTbl" and defined name "SalesData"), three
/// PivotTables on "Report" with a few hand-written report cells.
fn workbook() -> Workbook {
    let mut wb = Workbook::new();
    let date_style = wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new("m/d/yyyy"));
    let data = wb.sheet_mut(0).unwrap();
    data.name = "Data".into();
    let headers = ["Region", "Product", "Date", "Units", "Sales", "Channel"];
    for (c, h) in headers.iter().enumerate() {
        data.cells.set(CellRef::new(0, c as u32), Cell::value(Value::text(*h)));
    }
    let rows: [(&str, &str, f64, f64, f64, &str); 8] = [
        ("East", "A", date(2024, 1, 5), 3.0, 30.5, "Online"),
        ("West", "B", date(2024, 2, 9), 5.0, 50.0, "Store"),
        ("East", "B", date(2024, 3, 1), 2.0, 20.0, "Online"),
        ("North", "C", date(2025, 4, 12), 7.0, 70.25, "Store"),
        ("west", "A", date(2025, 5, 30), 1.0, 10.0, "Online"),
        ("East", "C", date(2025, 6, 2), 4.0, 40.0, "Phone"),
        ("North", "A", date(2024, 7, 7), 6.0, 60.0, "Online"),
        ("West", "C", date(2025, 12, 31), 8.0, 80.0, "Store"),
    ];
    for (r, (a, b, d, u, s, ch)) in rows.iter().enumerate() {
        let r = r as u32 + 1;
        data.cells.set(CellRef::new(r, 0), Cell::value(Value::text(*a)));
        data.cells.set(CellRef::new(r, 1), Cell::value(Value::text(*b)));
        data.cells.set(CellRef::new(r, 2), Cell { value: Value::number(*d), formula: None, style: date_style, rich: Default::default(), py: None });
        data.cells.set(CellRef::new(r, 3), Cell::value(Value::number(*u)));
        data.cells.set(CellRef::new(r, 4), Cell::value(Value::number(*s)));
        data.cells.set(CellRef::new(r, 5), Cell::value(Value::text(*ch)));
    }
    data.tables.push(Table {
        id: 1,
        name: "SalesTbl".into(),
        xlsx_name: None,
        range: rr("A1:F9"),
        header_row: true,
        totals_row: false,
        columns: headers
            .iter()
            .map(|h| TableColumn {
                name: (*h).into(),
                totals: TotalsFn::None,
                totals_label: None,
                formula: None,
                unique_name: None,
                query_field_id: None,
                xml: None,
            })
            .collect(),
        style: "TableStyleMedium2".into(),
        banded_rows: true,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: true,
        filter: vec![],
        table_type: None,
        connection_id: None,
        query_table: None,
        uid: Default::default(),
    });
    wb.names.push(DefinedName {
        name: "SalesData".into(),
        scope: None,
        formula: "Data!$A$1:$F$9".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });

    let mut report = Sheet::new("Report");
    // Pivot 1: tabular, page filter, custom and built-in value formats, collapsed item, Enable
    // show details off.
    let p1 = PivotTable {
        id: 1,
        name: "Sales by Region".into(),
        source: "Data!$A$1:$F$9".into(),
        anchor: at("A4"),
        rows: vec![PivotField {
            source_col: "Region".into(),
            sort: PivotSort::Desc,
            collapsed_items: vec!["East".into()],
            caption: Some("Area".into()),
            sort_by: Some("Sum of Sales".into()),
            sort_scope: vec![PivotScopeItem { source_col: "Product".into(), item: "B".into(), ..PivotScopeItem::default() }],
            item_captions: vec![("West".into(), "**West".into())],
            subtotal: Some(true),
            repeat_labels: true,
            number_format: Some("0.0".into()),
            ..PivotField::default()
        }],
        columns: vec![PivotField { sort: PivotSort::None, item_order: vec!["C".into(), "A".into(), "B".into()], ..field("Product") }],
        values: vec![
            PivotValue {
                source_col: "Sales".into(),
                func: PivotFunc::Sum,
                name: "Sum of Sales".into(),
                number_format: Some("#,##0.00".into()),
                ..PivotValue::default()
            },
            PivotValue {
                source_col: "Units".into(),
                func: PivotFunc::Count,
                name: "Count of Units".into(),
                number_format: Some("0.0\" u\"".into()),
                ..PivotValue::default()
            },
        ],
        filters: vec![PivotFilter { source_col: "Channel".into(), selected: Some(vec!["Online".into()]), ..PivotFilter::default() }],
        layout: PivotLayout::Tabular,
        enable_show_details: false,
        grand_totals_rows: false,
        grand_totals_cols: true,
        subtotals: false,
        subtotals_top: false,
        style: "PivotStyleMedium9".into(),
        show_headers: false,
        last_range: Some(rr("A2:H12")),
        row_header_caption: Some("Vehicle".into()),
        col_header_caption: Some("Type".into()),
        data_caption: Some("Data".into()),
        grand_total_caption: Some("Days".into()),
        empty_caption: Some("0".into()),
        show_values_row: false,
        classic_layout: true,
        calculated_fields: vec![],
        data_index: Default::default(),
        values_on_rows: false,
        values_position: None,
        ..PivotTable::default()
    };
    // Pivot 2: table source, date grouping on two levels, show-values-as, multi-select page
    // filter and a hidden-items filter on a column field.
    let p2 = PivotTable {
        id: 2,
        name: "Trend".into(),
        source: "SalesTbl".into(),
        anchor: at("K4"),
        rows: vec![
            PivotField {
                source_col: "Date".into(),
                date_group: PivotDateGroup::Years,
                sort: PivotSort::None,
                collapsed_items: vec!["2024".into()],
                ..PivotField::default()
            },
            PivotField { source_col: "Date".into(), date_group: PivotDateGroup::Months, sort: PivotSort::Asc, ..PivotField::default() },
        ],
        columns: vec![PivotField { sort: PivotSort::Desc, ..field("Product") }],
        values: vec![
            PivotValue {
                source_col: "Sales".into(),
                func: PivotFunc::Sum,
                name: "Share".into(),
                show_as: PivotShowAs::PercentOfGrandTotal,
                number_format: None,
            },
            PivotValue { source_col: "Sales".into(), func: PivotFunc::Max, name: "Rank".into(), show_as: PivotShowAs::Rank, number_format: None },
            PivotValue {
                source_col: "Sales".into(),
                func: PivotFunc::Average,
                name: "Running".into(),
                show_as: PivotShowAs::RunningTotal,
                number_format: None,
            },
            PivotValue {
                source_col: "Units".into(),
                func: PivotFunc::StdDevP,
                name: "Spread".into(),
                show_as: PivotShowAs::PercentOfColumnTotal,
                number_format: None,
            },
            PivotValue {
                source_col: "Units".into(),
                func: PivotFunc::VarP,
                name: "RowPct".into(),
                show_as: PivotShowAs::PercentOfRowTotal,
                number_format: None,
            },
        ],
        filters: vec![
            PivotFilter { source_col: "Region".into(), selected: Some(vec!["East".into(), "North".into()]), ..PivotFilter::default() },
            PivotFilter { source_col: "Product".into(), selected: Some(vec!["A".into(), "B".into()]), ..PivotFilter::default() },
        ],
        layout: PivotLayout::Outline,
        enable_show_details: true,
        grand_totals_rows: true,
        grand_totals_cols: false,
        subtotals: true,
        subtotals_top: true,
        style: "PivotStyleDark3".into(),
        show_headers: true,
        last_range: Some(rr("K2:Z30")),
        ..PivotTable::default()
    };
    // Pivot 3: defaults, defined-name source, compact.
    let p3 = PivotTable {
        id: 3,
        name: "PivotTable3".into(),
        source: "SalesData".into(),
        anchor: at("AB1"),
        rows: vec![field("Product")],
        values: vec![PivotValue { source_col: "Units".into(), func: PivotFunc::Product, name: "Product of Units".into(), ..PivotValue::default() }],
        filters: vec![PivotFilter { source_col: "Channel".into(), ..PivotFilter::default() }],
        last_range: Some(rr("AB1:AC6")),
        ..PivotTable::default()
    };
    report.pivots = vec![p1, p2, p3];
    // Hand-written report cells (the engine's output stays plain cells).
    report.cells.set(at("A2"), Cell::value(Value::text("Channel")));
    report.cells.set(at("B2"), Cell::value(Value::text("Online")));
    report.cells.set(at("A5"), Cell::value(Value::text("East")));
    report.cells.set(at("B5"), Cell::value(Value::number(50.5)));
    wb.sheets.push(Arc::new(report));
    wb
}

fn unzip(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut m = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        m.insert(f.name().unwrap().to_string(), b);
    }
    m
}

#[test]
fn pivots_round_trip() {
    let wb = workbook();
    let bytes = write_xlsx(&wb).unwrap();
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.iter().all(|w| !w.to_lowercase().contains("pivot")), "{:?}", report.warnings);
    let orig = &wb.sheet(1).unwrap().pivots;
    let read = &back.sheet(1).unwrap().pivots;
    assert_eq!(read.len(), 3);
    for (a, b) in orig.iter().zip(read.iter()) {
        assert_eq!(a, b, "pivot {} differs", a.name);
    }
    // Report cells stay as written.
    let s = back.sheet(1).unwrap();
    assert_eq!(s.value(at("B5")), Value::number(50.5));
    assert_eq!(s.value(at("A5")), Value::text("East"));
    // A second trip is stable.
    let (again, _) = read_xlsx(&write_xlsx(&back).unwrap()).unwrap();
    assert_eq!(&again.sheet(1).unwrap().pivots, read);
}

#[test]
fn pivot_fields_keep_built_in_date_ids() {
    let mut wb = workbook();
    let pivot = &mut wb.sheet_mut(1).unwrap().pivots[0];
    pivot.rows[0].number_format = NumFmt::from_builtin_id(14);
    pivot.values[0].number_format = NumFmt::from_builtin_id(22);
    let bytes = write_xlsx(&wb).unwrap();
    let (back, _) = read_xlsx(&bytes).unwrap();
    let pivot = &back.sheet(1).unwrap().pivots[0];
    assert_eq!(pivot.rows[0].number_format.as_ref().and_then(NumFmt::builtin_id), Some(14));
    assert_eq!(pivot.values[0].number_format.as_ref().and_then(NumFmt::builtin_id), Some(22));
}

#[test]
fn pivot_package_structure() {
    let parts = unzip(&write_xlsx(&workbook()).unwrap());
    assert_pivot_content_types(&parts);
    assert_relationship_targets_exist(&parts);
    let cache_ids = assert_workbook_cache_relationships(&parts);
    assert_pivot_tables_reference_caches(&parts, &cache_ids);
    assert_sheet_pivot_relationships(&parts);
}

fn assert_pivot_content_types(parts: &HashMap<String, Vec<u8>>) {
    let ct = xml::parse(parts.get("[Content_Types].xml").unwrap()).unwrap();
    let overrides: HashMap<String, String> = ct
        .kids("Override")
        .map(|o| (o.attr("PartName").unwrap().trim_start_matches('/').to_string(), o.attr("ContentType").unwrap().to_string()))
        .collect();
    let defaults: HashSet<String> = ct.kids("Default").map(|d| d.attr("Extension").unwrap().to_string()).collect();
    for part in overrides.keys() {
        assert!(parts.contains_key(part), "override for missing part {part}");
    }
    for part in parts.keys().filter(|p| p.as_str() != "[Content_Types].xml") {
        let ext = part.rsplit('.').next().unwrap();
        assert!(overrides.contains_key(part) || defaults.contains(ext), "no content type for {part}");
    }
    let count = |content_type: &str| overrides.values().filter(|value| value.as_str() == content_type).count();
    assert_eq!(count(crate::pivot::CT_PIVOT_TABLE), 3);
    assert_eq!(count(crate::pivot::CT_PIVOT_CACHE_DEF), 3);
    assert_eq!(count(crate::pivot::CT_PIVOT_CACHE_REC), 3);
}

fn assert_relationship_targets_exist(parts: &HashMap<String, Vec<u8>>) {
    let mut kinds: Vec<String> = Vec::new();
    for (name, data) in parts.iter().filter(|(name, _)| name.ends_with(".rels")) {
        let dir = name.trim_end_matches(".rels").rsplit_once("/_rels/").map(|(d, _)| d).unwrap_or("");
        for relation in xml::parse(data).unwrap().kids("Relationship") {
            if relation.attr("TargetMode") == Some("External") {
                continue;
            }
            let target = crate::package::resolve(dir, relation.attr("Target").unwrap());
            assert!(parts.contains_key(&target), "{name} points at missing {target}");
            kinds.push(relation.attr("Type").unwrap().rsplit('/').next().unwrap().to_string());
        }
    }
    for kind in ["pivotTable", "pivotCacheDefinition", "pivotCacheRecords"] {
        assert!(kinds.iter().any(|found| found == kind), "no {kind} relationship");
    }
}

fn assert_workbook_cache_relationships(parts: &HashMap<String, Vec<u8>>) -> HashSet<String> {
    let workbook = xml::parse(parts.get("xl/workbook.xml").unwrap()).unwrap();
    let relationships = xml::parse(parts.get("xl/_rels/workbook.xml.rels").unwrap()).unwrap();
    let caches: Vec<&xml::El> = workbook.child("pivotCaches").unwrap().kids("pivotCache").collect();
    assert_eq!(caches.len(), 3);
    let mut ids = HashSet::new();
    for cache in &caches {
        assert!(ids.insert(cache.attr("cacheId").unwrap().to_string()));
        let rid = cache.attr("id").unwrap();
        let relation = relationships.kids("Relationship").find(|r| r.attr("Id") == Some(rid)).unwrap();
        assert!(relation.attr("Type").unwrap().ends_with("/pivotCacheDefinition"));
    }
    ids
}

fn assert_pivot_tables_reference_caches(parts: &HashMap<String, Vec<u8>>, ids: &HashSet<String>) {
    for table_number in 1..=3 {
        let table = xml::parse(parts.get(&format!("xl/pivotTables/pivotTable{table_number}.xml")).unwrap()).unwrap();
        assert!(ids.contains(table.attr("cacheId").unwrap()));
        let table_rels = xml::parse(parts.get(&format!("xl/pivotTables/_rels/pivotTable{table_number}.xml.rels")).unwrap()).unwrap();
        let cache_path = crate::package::resolve("xl/pivotTables", table_rels.kids("Relationship").next().unwrap().attr("Target").unwrap());
        let cache = xml::parse(parts.get(&cache_path).unwrap()).unwrap();
        assert_pivot_table_fields_match_cache(&table, &cache);
        assert_pivot_cache_records_match_fields(parts, &cache, &cache_path);
    }
}

fn assert_pivot_table_fields_match_cache(table: &xml::El, cache: &xml::El) {
    let cache_fields = cache.child("cacheFields").unwrap();
    let field_count = cache_fields.kids("cacheField").count();
    assert_eq!(table.child("pivotFields").unwrap().kids("pivotField").count(), field_count);
    assert_eq!(cache_fields.attr_u32("count"), Some(field_count as u32));
    for (field_index, pivot_field) in table.child("pivotFields").unwrap().kids("pivotField").enumerate() {
        let cache_field = cache_fields.kids("cacheField").nth(field_index).unwrap();
        let item_count = cache_field
            .path(&["fieldGroup", "groupItems"])
            .map(|items| items.children.len())
            .unwrap_or_else(|| cache_field.child("sharedItems").map(|items| items.children.len()).unwrap_or(0));
        if let Some(items) = pivot_field.child("items") {
            assert_eq!(items.attr_u32("count"), Some(items.children.len() as u32));
            for item in items.kids("item") {
                if let Some(item_index) = item.attr_u32("x") {
                    assert!((item_index as usize) < item_count, "item x={item_index} out of {item_count} in field {field_index}");
                }
            }
        }
    }
}

fn assert_pivot_cache_records_match_fields(parts: &HashMap<String, Vec<u8>>, cache: &xml::El, cache_path: &str) {
    let Some(rid) = cache.attr("id") else { return };
    let rels_path = cache_path.replace("pivotCache/", "pivotCache/_rels/") + ".rels";
    let cache_rels = xml::parse(parts.get(&rels_path).unwrap()).unwrap();
    let relation = cache_rels.kids("Relationship").find(|r| r.attr("Id") == Some(rid)).unwrap();
    let records_path = crate::package::resolve("xl/pivotCache", relation.attr("Target").unwrap());
    let records = xml::parse(parts.get(&records_path).unwrap()).unwrap();
    let database_fields = cache.child("cacheFields").unwrap().kids("cacheField").filter(|f| f.attr("databaseField") != Some("0")).count();
    assert_eq!(records.attr_u32("count"), cache.attr_u32("recordCount"));
    assert_eq!(records.kids("r").count(), 8);
    for record in records.kids("r") {
        assert_eq!(record.children.len(), database_fields);
    }
}

fn assert_sheet_pivot_relationships(parts: &HashMap<String, Vec<u8>>) {
    let sheet_rels = xml::parse(parts.get("xl/worksheets/_rels/sheet2.xml.rels").unwrap()).unwrap();
    assert_eq!(sheet_rels.kids("Relationship").filter(|r| r.attr("Type").unwrap().ends_with("/pivotTable")).count(), 3);
}

#[test]
fn pivot_xml_details() {
    let parts = unzip(&write_xlsx(&workbook()).unwrap());
    let t1 = String::from_utf8(parts.get("xl/pivotTables/pivotTable1.xml").unwrap().clone()).unwrap();
    assert!(
        t1.contains("<location ref=\"A4:H12\" firstHeaderRow=\"1\" firstDataRow=\"3\" firstDataCol=\"1\" rowPageCount=\"1\" colPageCount=\"1\"/>"),
        "{t1}"
    );
    assert!(t1.contains("<field x=\"-2\"/>"));
    // Sort by the values in the "B" column: Product's item B sits third in its `<items>`.
    assert!(
        t1.contains("<references count=\"2\"><reference field=\"4294967294\" count=\"1\" selected=\"0\"><x v=\"0\"/></reference><reference field=\"1\" count=\"1\" selected=\"0\"><x v=\"2\"/></reference></references>"),
        "{t1}"
    );
    assert!(t1.contains("subtotal=\"count\""));
    assert!(t1.contains("numFmtId=\"4\""));
    assert!(t1.contains("axis=\"axisPage\""));
    assert!(t1.contains("<pivotTableStyleInfo name=\"PivotStyleMedium9\""));
    let c1 = String::from_utf8(parts.get("xl/pivotCache/pivotCacheDefinition1.xml").unwrap().clone()).unwrap();
    assert!(c1.contains("<worksheetSource ref=\"A1:F9\" sheet=\"Data\"/>"), "{c1}");
    assert!(c1.contains("refreshOnLoad=\"1\""));
    let c2 = String::from_utf8(parts.get("xl/pivotCache/pivotCacheDefinition2.xml").unwrap().clone()).unwrap();
    let cache = cache_part(&parts, 2);
    let fields = &cache.child("cacheFields").unwrap().children;
    let shared = fields[2].child("sharedItems").unwrap();
    assert_eq!(shared.attr("containsSemiMixedTypes"), Some("0"));
    assert_eq!(shared.attr("containsBlank"), None);
    assert_eq!(shared.children.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["d"; 8]);
    assert_eq!(shared.attr("containsDate"), Some("1"));
    assert_eq!(shared.attr("containsNonDate"), Some("0"));
    for (i, count) in [(2, 14), (6, 4)] {
        let items = fields[i].path(&["fieldGroup", "groupItems"]).unwrap();
        assert_eq!(items.attr_u32("count"), Some(count));
        assert_eq!(items.children[0].attr("v"), Some("<1/5/2024"));
        assert_eq!(items.children[count as usize - 1].attr("v"), Some(">1/1/2026"));
    }
    let records = xml::parse(&parts["xl/pivotCache/pivotCacheRecords2.xml"]).unwrap();
    for (i, record) in records.kids("r").enumerate() {
        assert_eq!(record.children[2].name, "x");
        assert_eq!(record.children[2].attr_u32("v"), Some(i as u32));
    }
    assert!(c2.contains("<worksheetSource name=\"SalesTbl\"/>"));
    assert!(c2.contains("groupBy=\"years\"") && c2.contains("groupBy=\"months\""));
    let t2 = String::from_utf8(parts.get("xl/pivotTables/pivotTable2.xml").unwrap().clone()).unwrap();
    assert!(t2.contains("pivotShowAs=\"rankDescending\""));
    assert!(t2.contains("showDataAs=\"runTotal\""));
    // Pivot 1 has no Grand Total column (`colGrandTotals`), pivot 2 no Grand Total row
    // (`rowGrandTotals`).
    assert!(t1.contains(" colGrandTotals=\"0\"") && !t1.contains("rowGrandTotals"), "{t1}");
    assert!(t2.contains(" rowGrandTotals=\"0\"") && !t2.contains("colGrandTotals"), "{t2}");
    // The custom value format is registered in the styles part.
    let styles = String::from_utf8(parts.get("xl/styles.xml").unwrap().clone()).unwrap();
    assert!(styles.contains("formatCode=\"0.0&quot; u&quot;\""));
}

fn pivot_part(parts: &HashMap<String, Vec<u8>>, index: usize) -> xml::El {
    xml::parse(&parts[&format!("xl/pivotTables/pivotTable{index}.xml")]).unwrap()
}

fn cache_part(parts: &HashMap<String, Vec<u8>>, index: usize) -> xml::El {
    xml::parse(&parts[&format!("xl/pivotCache/pivotCacheDefinition{index}.xml")]).unwrap()
}

#[test]
fn data_field_names_avoid_cache_and_axis_captions() {
    let mut wb = workbook();
    wb.sheet_mut(0).unwrap().cells.set(at("G1"), Cell::value(Value::text("SUM OF UNITS")));
    let p = &mut wb.sheet_mut(1).unwrap().pivots[0];
    p.source = "Data!$A$1:$G$9".into();
    p.calculated_fields.push(PivotCalcField { name: "Price".into(), formula: "=Sales/Units".into() });
    p.rows[0].sort_by = Some("sAlEs".into());
    p.values = [
        ("Sales", "sAlEs"),
        ("Units", "SALES"),
        ("Units", ""),
        ("Price", "price"),
        ("Sales", "area"),
        ("Sales", "data"),
        ("Sales", "Sales2"),
        ("Units", "Sum of Units2"),
    ]
    .into_iter()
    .map(|(source_col, name)| PivotValue { source_col: source_col.into(), name: name.into(), ..PivotValue::default() })
    .collect();

    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let t = pivot_part(&parts, 1);
    let fields = t.child("dataFields").unwrap();
    assert_eq!(fields.attr("count"), Some("8"));
    let expected = [
        ("sAlEs3", "4"),
        ("SALES4", "3"),
        ("Sum of Units3", "3"),
        ("price2", "7"),
        ("area2", "4"),
        ("data2", "4"),
        ("Sales2", "4"),
        ("Sum of Units2", "3"),
    ];
    assert_eq!(fields.kids("dataField").map(|f| (f.attr("name").unwrap(), f.attr("fld").unwrap())).collect::<Vec<_>>(), expected);

    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let read = &back.sheet(1).unwrap().pivots[0];
    let mut expected_pivot = wb.sheet(1).unwrap().pivots[0].clone();
    for (v, (name, _)) in expected_pivot.values.iter_mut().zip(expected) {
        v.name = name.into();
    }
    expected_pivot.rows[0].sort_by = Some("sAlEs3".into());
    assert_eq!(read, &expected_pivot);
}

#[test]
fn duplicate_axis_fields_keep_first_placement_and_sort_scope() {
    let mut wb = workbook();
    let p = &mut wb.sheet_mut(1).unwrap().pivots[0];
    p.rows.insert(1, field("rEgIoN"));
    p.rows.push(PivotField { sort: PivotSort::Asc, ..field("Units") });
    p.columns.insert(0, field("REGION"));
    p.columns.push(field("pRoDuCt"));
    p.values_on_rows = true;
    p.values_position = Some(2);

    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let t = pivot_part(&parts, 1);
    for (tag, expected) in [("rowFields", &["0", "-2", "3"][..]), ("colFields", &["1"][..])] {
        let axis = t.child(tag).unwrap();
        assert_eq!(axis.attr_u32("count"), Some(expected.len() as u32));
        assert_eq!(axis.kids("field").map(|f| f.attr("x").unwrap()).collect::<Vec<_>>(), expected);
    }
    assert_eq!(t.path(&["pivotFields", "pivotField"]).unwrap().attr("axis"), Some("axisRow"));
    assert_pivot_table_fields_match_cache(&t, &cache_part(&parts, 1));

    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let mut expected = wb.sheet(1).unwrap().pivots[0].clone();
    expected.rows.remove(1);
    expected.columns.remove(0);
    expected.columns.pop();
    expected.values_position = Some(1);
    assert_eq!(back.sheet(1).unwrap().pivots[0], expected);
    // Distinct date groups on the same source column still have their own cache indices.
    assert_eq!(back.sheet(1).unwrap().pivots[1].rows, wb.sheet(1).unwrap().pivots[1].rows);
}

#[test]
fn header_only_pivot_omits_empty_items_without_subtotals() {
    let mut wb = workbook();
    let p = &mut wb.sheet_mut(1).unwrap().pivots[0];
    p.source = "Data!$A$1:$F$1".into();
    p.rows[0].sort_scope.clear();
    p.rows[0].collapsed_items.clear();
    p.rows[0].item_captions.clear();
    p.columns[0].item_order.clear();
    p.filters[0].selected = None;

    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let t = pivot_part(&parts, 1);
    let fields = &t.child("pivotFields").unwrap().children;
    // The row field overrides the table's disabled subtotals. The column and page fields don't.
    let row_items = fields[0].child("items").unwrap();
    assert_eq!(row_items.attr("count"), Some("1"));
    assert_eq!(row_items.children[0].attr("t"), Some("default"));
    for (i, axis) in [(1, "axisCol"), (5, "axisPage")] {
        assert_eq!(fields[i].attr("axis"), Some(axis));
        assert_eq!(fields[i].attr("defaultSubtotal"), Some("0"));
        assert!(fields[i].child("items").is_none());
    }
    let cache = cache_part(&parts, 1);
    assert_eq!(cache.attr("recordCount"), Some("0"));
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(back.sheet(1).unwrap().pivots[0], wb.sheet(1).unwrap().pivots[0]);
}

#[test]
fn pivot_names_are_unique_across_the_workbook() {
    let mut wb = workbook();
    let report = wb.sheet_mut(1).unwrap();
    report.pivots[0].name = "Summary".into();
    report.pivots[1].name = "summary".into();
    report.pivots[2].name.clear();
    let mut other = Sheet::new("Other");
    other.pivots = ["SUMMARY2", "SUMMARY", "PivotTable1", " "]
        .into_iter()
        .enumerate()
        .map(|(i, name)| PivotTable {
            name: name.into(),
            source: "Data!$A$1:$F$9".into(),
            anchor: CellRef::new(i as u32 * 5, 0),
            rows: vec![field("Region")],
            ..PivotTable::default()
        })
        .collect();
    wb.sheets.push(Arc::new(other));

    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let expected = ["Summary", "summary3", "PivotTable2", "SUMMARY2", "SUMMARY4", "PivotTable1", "PivotTable3"];
    for (i, name) in expected.iter().enumerate() {
        assert_eq!(pivot_part(&parts, i + 1).attr("name"), Some(*name));
    }
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    for (si, names) in [(1, &expected[..3]), (2, &expected[3..])] {
        let pivots = &back.sheet(si).unwrap().pivots;
        assert_eq!(pivots.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), names);
        assert!(pivots.iter().zip(&wb.sheet(si).unwrap().pivots).all(|(a, b)| a.source == b.source && a.anchor == b.anchor));
    }
}

#[test]
fn date_source_with_blank_exports_ungrouped_with_missing_item() {
    let mut wb = workbook();
    // Keep the record even though its Date is blank; another record repeats a date.
    wb.sheet_mut(0).unwrap().cells.set(at("C3"), Cell::value(Value::Empty));
    wb.sheet_mut(0).unwrap().cells.set(at("C4"), Cell::value(Value::number(date(2024, 1, 5))));
    let p = &mut wb.sheet_mut(1).unwrap().pivots[1];
    p.rows[0].item_captions.push(("(blank)".into(), "Undated".into()));

    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let cache = cache_part(&parts, 2);
    let fields = &cache.child("cacheFields").unwrap().children;
    assert_eq!(fields.len(), 6);
    assert!(fields[2].child("fieldGroup").is_none());
    let shared = fields[2].child("sharedItems").unwrap();
    assert_eq!(shared.attr("count"), Some("7"));
    for flag in ["containsBlank", "containsNumber", "containsInteger"] {
        assert_eq!(shared.attr(flag), Some("1"), "{flag}");
    }
    for flag in ["containsSemiMixedTypes", "containsDate", "containsNonDate", "containsMixedTypes", "minDate", "maxDate"] {
        assert_eq!(shared.attr(flag), None, "{flag}");
    }
    assert_eq!(shared.attr("containsString"), Some("0"));
    assert_eq!(shared.children.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["n", "m", "n", "n", "n", "n", "n"]);

    let records = xml::parse(&parts["xl/pivotCache/pivotCacheRecords2.xml"]).unwrap();
    let indices: Vec<u32> = records
        .kids("r")
        .map(|row| {
            assert_eq!(row.children.len(), 6);
            let d = &row.children[2];
            assert_eq!(d.name, "x");
            d.attr_u32("v").unwrap()
        })
        .collect();
    assert_eq!(indices, [0, 1, 0, 2, 3, 4, 5, 6]);
    let table = pivot_part(&parts, 2);
    assert_pivot_table_fields_match_cache(&table, &cache);
    let axis = table.child("rowFields").unwrap();
    assert_eq!(axis.attr("count"), Some("1"));
    assert_eq!(axis.children[0].attr("x"), Some("2"));
    let items = table.child("pivotFields").unwrap().children[2].child("items").unwrap();
    let blank = items.kids("item").find(|item| item.attr("x") == Some("1")).unwrap();
    assert_eq!(blank.attr("n"), Some("Undated"));
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(back.sheet(0).unwrap().value(at("C3")), Value::Empty);
    assert_eq!(back.sheet(0).unwrap().value(at("C4")), Value::number(date(2024, 1, 5)));
    let p = &back.sheet(1).unwrap().pivots[1];
    assert_eq!(p.rows.len(), 1);
    assert_eq!((&*p.rows[0].source_col, p.rows[0].date_group), ("Date", PivotDateGroup::None));
    assert_eq!(p.rows[0].item_captions, [("(blank)".into(), "Undated".into())]);
    assert_eq!(p.values, wb.sheet(1).unwrap().pivots[1].values);
}

#[test]
fn mixed_date_source_retains_non_date_values_without_grouping() {
    let mut wb = workbook();
    let data = wb.sheet_mut(0).unwrap();
    for (cell, value) in
        [("C3", Value::Empty), ("C4", Value::text("not a date")), ("C5", Value::Bool(true)), ("C6", Value::Error(gridcraft_core::CellError::Div0))]
    {
        data.cells.set(at(cell), Cell::value(value));
    }
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let cache = cache_part(&parts, 2);
    let fields = &cache.child("cacheFields").unwrap().children;
    assert_eq!(fields.len(), 6);
    assert!(fields[2].child("fieldGroup").is_none());
    let shared = fields[2].child("sharedItems").unwrap();
    for attr in ["containsMixedTypes", "containsNumber", "containsBlank", "containsInteger"] {
        assert_eq!(shared.attr(attr), Some("1"), "{attr}");
    }
    for attr in ["containsDate", "containsSemiMixedTypes", "containsNonDate", "containsString", "minDate", "maxDate"] {
        assert_eq!(shared.attr(attr), None, "{attr}");
    }
    assert_eq!(shared.children.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["n", "m", "s", "b", "e", "n", "n", "n"]);
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let p = &back.sheet(1).unwrap().pivots[1];
    assert_eq!(p.rows.len(), 1);
    assert_eq!((&*p.rows[0].source_col, p.rows[0].date_group), ("Date", PivotDateGroup::None));
    for cell in ["C2", "C3", "C4", "C5", "C6"] {
        assert_eq!(back.sheet(0).unwrap().value(at(cell)), wb.sheet(0).unwrap().value(at(cell)));
    }
}

#[test]
fn unresolvable_pivot_source_is_skipped() {
    let mut wb = workbook();
    let s = wb.sheet_mut(1).unwrap();
    s.pivots[0].source = "Nowhere!A1:B2".into();
    s.pivots.truncate(1);
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert!(back.sheet(1).unwrap().pivots.is_empty());
}

#[test]
fn large_cache_is_written_without_records() {
    let mut wb = Workbook::new();
    let s = wb.sheet_mut(0).unwrap();
    s.cells.set(at("A1"), Cell::value(Value::text("K")));
    s.cells.set(at("B1"), Cell::value(Value::text("V")));
    s.cells.set(at("C1"), Cell::value(Value::text("W")));
    // 700,000 records x 3 fields is over the records limit.
    for r in 1..=700_000u32 {
        s.cells.set(CellRef::new(r, 1), Cell::value(Value::number(r as f64)));
        s.cells.set(CellRef::new(r, 2), Cell::value(Value::number(0.5)));
        s.cells.set(CellRef::new(r, 0), Cell::value(Value::number((r % 3) as f64)));
    }
    s.pivots.push(PivotTable {
        id: 1,
        source: "Sheet1!$A$1:$C$700001".into(),
        anchor: at("E1"),
        rows: vec![field("K")],
        values: vec![PivotValue { source_col: "V".into(), name: "Sum of V".into(), ..PivotValue::default() }],
        last_range: Some(rr("E1:F5")),
        ..PivotTable::default()
    });
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    assert!(!parts.keys().any(|k| k.contains("pivotCacheRecords")));
    let c = String::from_utf8(parts.get("xl/pivotCache/pivotCacheDefinition1.xml").unwrap().clone()).unwrap();
    assert!(c.contains("saveData=\"0\""));
    assert!(c.contains("<sharedItems containsSemiMixedTypes=\"0\" containsString=\"0\" containsNumber=\"1\" containsInteger=\"1\" minValue=\"0\" maxValue=\"2\" count=\"3\">"), "{}", &c[..c.len().min(2000)]);
    let (back, _) = read_xlsx(&bytes).unwrap();
    assert_eq!(back.sheet(0).unwrap().pivots.len(), 1);
}

/// #1447 item 1: Excel counts booleans and errors as strings in `<sharedItems>`; writing
/// `containsString="0"` for them makes a file Excel can't open.
#[test]
fn boolean_and_error_cache_flags_match_excel() {
    let mut wb = Workbook::new();
    let s = wb.sheet_mut(0).unwrap();
    let na = || Value::Error(gridcraft_core::CellError::NA);
    let cols: [(&str, [Value; 3]); 7] = [
        ("K", [Value::text("a"), Value::text("b"), Value::text("a")]),
        ("BoolOnly", [Value::Bool(true), Value::Bool(false), Value::Bool(true)]),
        ("NumBool", [Value::number(1.0), Value::Bool(true), Value::number(2.5)]),
        ("ErrOnly", [na(), na(), na()]),
        ("NumErr", [Value::number(1.0), na(), Value::number(3.0)]),
        ("TextBool", [Value::text("x"), Value::Bool(true), Value::text("y")]),
        ("BoolBlank", [Value::Bool(true), Value::Empty, Value::Bool(false)]),
    ];
    for (c, (h, vals)) in cols.iter().enumerate() {
        s.cells.set(CellRef::new(0, c as u32), Cell::value(Value::text(*h)));
        for (r, v) in vals.iter().enumerate() {
            if !matches!(v, Value::Empty) {
                s.cells.set(CellRef::new(r as u32 + 1, c as u32), Cell::value(v.clone()));
            }
        }
    }
    s.pivots.push(PivotTable {
        id: 1,
        source: "Sheet1!$A$1:$G$4".into(),
        anchor: at("J1"),
        rows: vec![field("K")],
        values: vec![PivotValue { source_col: "NumBool".into(), name: "Sum of NumBool".into(), ..PivotValue::default() }],
        last_range: Some(rr("J1:K4")),
        ..PivotTable::default()
    });
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let c = String::from_utf8(parts.get("xl/pivotCache/pivotCacheDefinition1.xml").unwrap().clone()).unwrap();
    let start = |name: &str| -> String {
        let i = c.find(&format!("<cacheField name=\"{name}\"")).unwrap();
        let j = i + c[i..].find("<sharedItems").unwrap();
        let k = j + c[j..].find('>').unwrap();
        c[j..=k].trim_end_matches('>').trim_end_matches('/').to_string()
    };
    let flags = |name: &str| -> String {
        let t = start(name);
        // Drop the trailing count attribute, which depends on itemization.
        match t.find(" count=") {
            Some(i) => t[..i].to_string(),
            None => t,
        }
    };
    assert_eq!(flags("BoolOnly"), "<sharedItems");
    assert_eq!(flags("NumBool"), "<sharedItems containsMixedTypes=\"1\" containsNumber=\"1\" minValue=\"1\" maxValue=\"2.5\"");
    assert_eq!(flags("ErrOnly"), "<sharedItems");
    assert_eq!(flags("NumErr"), "<sharedItems containsMixedTypes=\"1\" containsNumber=\"1\" containsInteger=\"1\" minValue=\"1\" maxValue=\"3\"");
    assert_eq!(flags("TextBool"), "<sharedItems");
    assert_eq!(flags("BoolBlank"), "<sharedItems containsBlank=\"1\"");
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert_eq!(back.sheet(0).unwrap().pivots.len(), 1);
    assert!(!report.warnings.iter().any(|w| w.to_lowercase().contains("pivot")), "{:?}", report.warnings);
}

const PT_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable1.xml"/></Relationships>"#;
const PT_CACHE_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="../pivotCache/pivotCacheDefinition1.xml"/></Relationships>"#;

fn with_pivot(table: &str, cache: Option<&str>) -> Vec<u8> {
    let mut extra: Vec<(&str, &str)> = vec![
        ("xl/worksheets/_rels/sheet1.xml.rels", PT_RELS),
        ("xl/pivotTables/pivotTable1.xml", table),
        ("xl/pivotTables/_rels/pivotTable1.xml.rels", PT_CACHE_RELS),
    ];
    if let Some(c) = cache {
        extra.push(("xl/pivotCache/pivotCacheDefinition1.xml", c));
    }
    minimal("<sheetData/>", &extra, "", "")
}

const GOOD_CACHE: &str = r#"<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cacheSource type="worksheet"><worksheetSource ref="A1:B3"/></cacheSource><cacheFields count="2"><cacheField name="K"><sharedItems><s v="x"/><n v="2"/><m/><b v="1"/><d v="2024-01-01T00:00:00"/></sharedItems></cacheField><cacheField name="V"><sharedItems/><fieldGroup base="0"><rangePr startNum="0" endNum="10" groupInterval="5"/><groupItems><s v="0-4"/></groupItems></fieldGroup></cacheField></cacheFields></pivotCacheDefinition>"#;

#[test]
fn hostile_pivot_parts_warn_not_panic() {
    let tables = [
        "garbage <<<",
        r#"<notAPivot/>"#,
        r#"<pivotTableDefinition name="P" cacheId="1"/>"#,
        r#"<pivotTableDefinition name="P" cacheId="1"><location ref="nonsense"/></pivotTableDefinition>"#,
        r#"<pivotTableDefinition name="" cacheId="9"><location ref="$D$3:$F$9"/><pivotFields count="1"><pivotField axis="axisRow" sortType="descending"><items><item x="99" h="1" sd="0"/><item x="-4"/><item t="default"/></items></pivotField></pivotFields><rowFields><field x="0"/><field x="4294967295"/><field x="-2"/><field x="77"/></rowFields><colFields><field x="1"/></colFields><pageFields><pageField fld="0" item="9999"/><pageField fld="-1"/><pageField fld="55"/></pageFields><dataFields><dataField fld="1" subtotal="bogus" showDataAs="index" numFmtId="99999"/><dataField fld="12"/><dataField name="E" fld="0"><extLst><ext><dataField pivotShowAs="percentOfParent"/></ext></extLst></dataField></dataFields></pivotTableDefinition>"#,
    ];
    let caches = [
        None,
        Some("garbage"),
        Some(r#"<pivotCacheDefinition><cacheSource type="external"/></pivotCacheDefinition>"#),
        Some(r#"<pivotCacheDefinition><cacheSource type="worksheet"><worksheetSource ref="zz"/></cacheSource></pivotCacheDefinition>"#),
        Some(r#"<pivotCacheDefinition><cacheSource type="worksheet"><worksheetSource ref="A1:B2"/></cacheSource></pivotCacheDefinition>"#),
        Some(r#"<somethingElse/>"#),
        Some(GOOD_CACHE),
    ];
    for t in &tables {
        for c in &caches {
            let bytes = with_pivot(t, *c);
            let (wb, report) = read_xlsx(&bytes).unwrap();
            let pivots = &wb.sheet(0).unwrap().pivots;
            if pivots.is_empty() {
                assert!(!report.warnings.is_empty(), "no warning for table {t} / cache {c:?}");
            }
        }
    }
    // The fully hostile table against a good cache still yields a pivot, with warnings.
    let (wb, report) = read_xlsx(&with_pivot(tables[4], Some(GOOD_CACHE))).unwrap();
    let pt = &wb.sheet(0).unwrap().pivots[0];
    assert_eq!(pt.anchor, at("D3"));
    assert_eq!(pt.source, "Data!$A$1:$B$3");
    assert_eq!(pt.rows.len(), 1);
    assert_eq!(pt.rows[0].sort, PivotSort::Desc);
    assert!(pt.values.iter().any(|v| v.func == PivotFunc::Sum && v.source_col == "V"));
    assert!(report.warnings.iter().any(|w| w.contains("bogus")), "{:?}", report.warnings);
    assert!(report.warnings.iter().any(|w| w.contains("grouping")), "{:?}", report.warnings);
    assert!(report.warnings.iter().any(|w| w.contains("index")), "{:?}", report.warnings);
}

/// #2159: a field repeated on the axes or as a page field is used once (each use walks the
/// field's items and copied its labels), and the lists are capped.
#[test]
fn repeated_pivot_fields_are_used_once() {
    let items: String = (0..2_000).map(|_| r#"<item x="0" sd="0"/>"#).collect();
    let rows = r#"<field x="0"/>"#.repeat(20_000);
    let pages = r#"<pageField fld="0"/>"#.repeat(20_000);
    let table = format!(
        r#"<pivotTableDefinition name="P" cacheId="1"><location ref="D5:F9"/><pivotFields count="1"><pivotField axis="axisRow"><items>{items}</items></pivotField></pivotFields><rowFields>{rows}<field x="-2"/></rowFields><colFields>{rows}</colFields><pageFields>{pages}</pageFields></pivotTableDefinition>"#
    );
    let (wb, report) = read_xlsx(&with_pivot(&table, Some(GOOD_CACHE))).unwrap();
    let pt = &wb.sheet(0).unwrap().pivots[0];
    assert_eq!(pt.rows.len(), 1, "{:?}", report.warnings);
    assert!(pt.columns.is_empty());
    assert_eq!(pt.rows[0].collapsed_items.len(), 2_000);
    assert_eq!(pt.filters.iter().filter(|f| f.source_col == "K").count(), 1);
    // One page field: the table's range starts two rows above its location.
    assert_eq!(pt.last_range, Some(rr("D3:F9")));
}

/// #2159: a field list cut at the 16,384-entry cap is reported, so an incomplete PivotTable can be
/// told apart from a complete one.
#[test]
fn capped_pivot_field_lists_warn() {
    let fields = r#"<pivotField/>"#.repeat(16_385);
    let table = format!(
        r#"<pivotTableDefinition name="P" cacheId="1"><location ref="D5:F9"/><pivotFields count="16385">{fields}</pivotFields></pivotTableDefinition>"#
    );
    let (_, report) = read_xlsx(&with_pivot(&table, Some(GOOD_CACHE))).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("field lists past 16384 entries")), "{:?}", report.warnings);
    let table = r#"<pivotTableDefinition name="P" cacheId="1"><location ref="D5:F9"/><pivotFields count="1"><pivotField/></pivotFields></pivotTableDefinition>"#;
    let (_, report) = read_xlsx(&with_pivot(table, Some(GOOD_CACHE))).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("field lists past")), "{:?}", report.warnings);
}

/// #2159: a cache cut at 16,384 fields is reported too, as the table field lists are.
#[test]
fn capped_cache_fields_warn() {
    let fields = r#"<cacheField name="F"><sharedItems/></cacheField>"#.repeat(16_385);
    let cache = format!(
        r#"<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cacheSource type="worksheet"><worksheetSource ref="A1:B3"/></cacheSource><cacheFields count="16385">{fields}</cacheFields></pivotCacheDefinition>"#
    );
    let table = r#"<pivotTableDefinition name="P" cacheId="1"><location ref="D5:F9"/><pivotFields count="1"><pivotField/></pivotFields></pivotTableDefinition>"#;
    let (_, report) = read_xlsx(&with_pivot(table, Some(&cache))).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("cache fields past 16384")), "{:?}", report.warnings);
    let (_, report) = read_xlsx(&with_pivot(table, Some(GOOD_CACHE))).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("cache fields past")), "{:?}", report.warnings);
}

/// #2159: axis filters and calculated fields are deduplicated through a set of lower-cased names;
/// the first of names equal but for case still wins, as with the scan it replaced.
#[test]
fn axis_filters_and_calculated_fields_dedupe_ignoring_case() {
    let cache = r#"<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cacheSource type="worksheet"><worksheetSource ref="A1:B3"/></cacheSource><cacheFields count="4"><cacheField name="K"><sharedItems><s v="a"/><s v="b"/></sharedItems></cacheField><cacheField name="k"><sharedItems><s v="a"/><s v="b"/></sharedItems></cacheField><cacheField name="Price" formula="1" databaseField="0"/><cacheField name="PRICE" formula="2" databaseField="0"/></cacheFields></pivotCacheDefinition>"#;
    let table = r#"<pivotTableDefinition name="P" cacheId="1"><location ref="D5:F9"/><pivotFields count="2"><pivotField axis="axisRow"><items><item x="0"/><item x="1" h="1"/></items></pivotField><pivotField axis="axisCol"><items><item x="0" h="1"/><item x="1"/></items></pivotField></pivotFields><rowFields><field x="0"/></rowFields><colFields><field x="1"/></colFields></pivotTableDefinition>"#;
    let (wb, report) = read_xlsx(&with_pivot(table, Some(cache))).unwrap();
    let pt = &wb.sheet(0).unwrap().pivots[0];
    assert_eq!((pt.rows.len(), pt.columns.len()), (1, 1), "{:?}", report.warnings);
    assert_eq!(
        pt.filters,
        vec![PivotFilter { source_col: "K".into(), selected: Some(vec!["a".into()]), hidden: false, date_group: Default::default() }]
    );
    assert_eq!(pt.calculated_fields, vec![PivotCalcField { name: "Price".into(), formula: "=1".into() }]);
}

#[test]
fn cache_found_by_workbook_cache_id() {
    let rels_extra = r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition1.xml"/>"#;
    let table = r#"<pivotTableDefinition name="ById" cacheId="7"><location ref="C1:D4"/><pivotFields><pivotField axis="axisRow"><items><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField dataField="1"/></pivotFields><rowFields><field x="0"/></rowFields><dataFields><dataField name="Total" fld="1" subtotal="average"/></dataFields></pivotTableDefinition>"#;
    let bytes = minimal(
        "<sheetData/>",
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", PT_RELS),
            ("xl/pivotTables/pivotTable1.xml", table),
            ("xl/pivotCache/pivotCacheDefinition1.xml", GOOD_CACHE),
        ],
        rels_extra,
        "",
    );
    // `minimal` puts wb_extra before <sheets>; pivotCaches belongs after, but readers locate it by name.
    let bytes2 = {
        let mut parts = unzip(&bytes);
        let wbx = String::from_utf8(parts.remove("xl/workbook.xml").unwrap()).unwrap();
        let wbx = wbx.replace("</workbook>", r#"<pivotCaches><pivotCache cacheId="7" r:id="rId9"/></pivotCaches></workbook>"#);
        let mut list: Vec<(String, Vec<u8>)> = parts.into_iter().collect();
        list.push(("xl/workbook.xml".into(), wbx.into_bytes()));
        let refs: Vec<(&str, &[u8])> = list.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        super::make_zip(&refs)
    };
    let (wb, report) = read_xlsx(&bytes2).unwrap();
    let pts = &wb.sheet(0).unwrap().pivots;
    assert_eq!(pts.len(), 1, "{:?}", report.warnings);
    assert_eq!(pts[0].name, "ById");
    assert_eq!(pts[0].values[0].func, PivotFunc::Average);
    assert_eq!(pts[0].rows[0].source_col, "K");
}

#[test]
fn calculated_fields_round_trip() {
    let mut wb = workbook();
    {
        let p = wb.sheet_mut(1).unwrap().pivots.get_mut(0).unwrap();
        p.calculated_fields.push(PivotCalcField { name: "Price".into(), formula: "=Sales/Units".into() });
        p.calculated_fields.push(PivotCalcField { name: "Unit Bonus".into(), formula: "='Price'*0.1".into() });
        p.values.push(PivotValue { source_col: "Price".into(), name: "Sum of Price".into(), ..PivotValue::default() });
    }
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let c1 = String::from_utf8(parts.get("xl/pivotCache/pivotCacheDefinition1.xml").unwrap().clone()).unwrap();
    assert!(c1.contains("<cacheField name=\"Price\" numFmtId=\"0\" formula=\"Sales/Units\" databaseField=\"0\">"), "{c1}");
    assert!(c1.contains("formula=\"&apos;Price&apos;*0.1\"") || c1.contains("formula=\"'Price'*0.1\""), "{c1}");
    let t1 = String::from_utf8(parts.get("xl/pivotTables/pivotTable1.xml").unwrap().clone()).unwrap();
    assert!(t1.contains("<dataField name=\"Sum of Price\" fld=\"6\""), "{t1}");
    assert!(t1.contains("dataField=\"1\" dragToRow=\"0\""), "{t1}");
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.iter().all(|w| !w.to_lowercase().contains("pivot")), "{:?}", report.warnings);
    let orig = &wb.sheet(1).unwrap().pivots;
    let read = &back.sheet(1).unwrap().pivots;
    for (a, b) in orig.iter().zip(read.iter()) {
        assert_eq!(a, b, "pivot {} differs", a.name);
    }
}

/// The `x` attributes of an axis list (`rowFields`/`colFields`) in a pivotTable part.
fn axis_xs(table: &str, tag: &str) -> Vec<i64> {
    let Some(start) = table.find(&format!("<{tag} ")) else { return vec![] };
    let end = table[start..].find(&format!("</{tag}>")).map_or(table.len(), |e| start + e);
    table[start..end].split("<field x=\"").skip(1).filter_map(|s| s.split('"').next()?.parse().ok()).collect()
}

#[test]
fn values_on_rows_round_trip() {
    let mut wb = workbook();
    {
        let p = wb.sheet_mut(1).unwrap().pivots.get_mut(1).unwrap();
        p.values_on_rows = true;
        p.values_position = Some(1);
    }
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let t2 = String::from_utf8(parts.get("xl/pivotTables/pivotTable2.xml").unwrap().clone()).unwrap();
    assert!(t2.contains(" dataOnRows=\"1\""), "{t2}");
    // Σ Values (-2) between the two row fields; Columns keep only Product.
    let rows = axis_xs(&t2, "rowFields");
    assert_eq!(rows.len(), 3, "{t2}");
    assert_eq!(rows[1], -2, "{t2}");
    assert!(!axis_xs(&t2, "colFields").contains(&-2), "{t2}");
    assert!(t2.contains("firstDataRow=\"2\" firstDataCol=\"3\""), "{t2}");
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.iter().all(|w| !w.to_lowercase().contains("pivot")), "{:?}", report.warnings);
    assert_eq!(back.sheet(1).unwrap().pivots, wb.sheet(1).unwrap().pivots);

    // After the last row field.
    wb.sheet_mut(1).unwrap().pivots[1].values_position = None;
    let bytes = write_xlsx(&wb).unwrap();
    let t2 = String::from_utf8(unzip(&bytes).get("xl/pivotTables/pivotTable2.xml").unwrap().clone()).unwrap();
    assert_eq!(axis_xs(&t2, "rowFields").last(), Some(&-2), "{t2}");
    let (back, _) = read_xlsx(&bytes).unwrap();
    assert_eq!(back.sheet(1).unwrap().pivots, wb.sheet(1).unwrap().pivots);

    // Σ Values in Columns is written after the last column field, its only place in the layout.
    {
        let p = wb.sheet_mut(1).unwrap().pivots.get_mut(1).unwrap();
        p.values_on_rows = false;
        p.values_position = Some(0);
    }
    let bytes = write_xlsx(&wb).unwrap();
    let t2 = String::from_utf8(unzip(&bytes).get("xl/pivotTables/pivotTable2.xml").unwrap().clone()).unwrap();
    assert!(!t2.contains("dataOnRows"), "{t2}");
    assert_eq!(axis_xs(&t2, "colFields").last(), Some(&-2), "{t2}");
    let (back, _) = read_xlsx(&bytes).unwrap();
    assert_eq!(back.sheet(1).unwrap().pivots[1].values_position, None);
}

#[test]
fn values_ahead_of_column_fields_read_last() {
    let table = r#"<pivotTableDefinition name="ValuesFirst" cacheId="1"><location ref="C1:F4"/><pivotFields><pivotField axis="axisCol"><items><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField dataField="1"/></pivotFields><colFields count="2"><field x="-2"/><field x="0"/></colFields><dataFields><dataField name="Sum of V" fld="1"/><dataField name="Count of V" fld="1" subtotal="count"/></dataFields></pivotTableDefinition>"#;
    let (wb, _) = read_xlsx(&with_pivot(table, Some(GOOD_CACHE))).unwrap();
    let pt = &wb.sheet(0).unwrap().pivots[0];
    assert_eq!((pt.columns.len(), pt.values.len()), (1, 2));
    assert!(!pt.values_on_rows);
    assert_eq!(pt.values_position, None);
}

// As Excel saves them: `rowGrandTotals="0"` drops the Grand Total row under the report (leaving
// Excel's "On for Rows Only"), `colGrandTotals="0"` the Grand Total column at its right ("On for
// Columns Only"). LibreOffice's Pivot2_Row_Subtotals.xlsx (`rowGrandTotals="0"`) shows no Grand
// Total row; ClosedXML's TemplateWithTableSourcePivotTables.xlsx pivotTable5 (`colGrandTotals="0"`,
// row and column fields) shows a Grand Total row and no Grand Total column.
#[test]
fn grand_totals_read_in_excel_direction() {
    let table = |attr: &str| {
        format!(
            r#"<pivotTableDefinition name="GT" cacheId="1" {attr}><location ref="C1:F4"/><pivotFields><pivotField axis="axisRow"><items><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField dataField="1"/></pivotFields><rowFields><field x="0"/></rowFields><dataFields><dataField name="Sum of V" fld="1"/></dataFields></pivotTableDefinition>"#
        )
    };
    for (attr, rows, cols) in [("rowGrandTotals=\"0\"", true, false), ("colGrandTotals=\"0\"", false, true), ("", true, true)] {
        let (wb, _) = read_xlsx(&with_pivot(&table(attr), Some(GOOD_CACHE))).unwrap();
        let pt = &wb.sheet(0).unwrap().pivots[0];
        assert_eq!((pt.grand_totals_rows, pt.grand_totals_cols), (rows, cols), "{attr}");
    }
}

// `enableDrill="0"` is PivotTable Options › Data › Enable show details turned off; without the
// attribute the option is on.
#[test]
fn enable_show_details_reads_and_writes_enable_drill() {
    let table = |attr: &str| {
        format!(
            r#"<pivotTableDefinition name="Drill" cacheId="1" {attr}><location ref="C1:F4"/><pivotFields><pivotField axis="axisRow"><items><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField dataField="1"/></pivotFields><rowFields><field x="0"/></rowFields><dataFields><dataField name="Sum of V" fld="1"/></dataFields></pivotTableDefinition>"#
        )
    };
    for (attr, on) in [("enableDrill=\"0\"", false), ("enableDrill=\"1\"", true), ("", true)] {
        let (wb, _) = read_xlsx(&with_pivot(&table(attr), Some(GOOD_CACHE))).unwrap();
        assert_eq!(wb.sheet(0).unwrap().pivots[0].enable_show_details, on, "{attr}");
        let parts = unzip(&write_xlsx(&wb).unwrap());
        let written = String::from_utf8(parts.get("xl/pivotTables/pivotTable1.xml").unwrap().clone()).unwrap();
        assert_eq!(written.contains(" enableDrill=\"0\""), !on, "{attr}: {written}");
    }
}

#[test]
fn data_on_rows_with_one_value_field_reads_without_warning() {
    let table = r#"<pivotTableDefinition name="OneValue" cacheId="1" dataOnRows="1"><location ref="C1:D4"/><pivotFields><pivotField axis="axisRow"><items><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField dataField="1"/></pivotFields><rowFields><field x="0"/></rowFields><dataFields><dataField name="Total" fld="1"/></dataFields></pivotTableDefinition>"#;
    let (wb, report) = read_xlsx(&with_pivot(table, Some(GOOD_CACHE))).unwrap();
    assert!(report.warnings.iter().all(|w| !w.contains("values on rows")), "{:?}", report.warnings);
    let pt = &wb.sheet(0).unwrap().pivots[0];
    assert!(pt.values_on_rows);
    assert_eq!(pt.values_position, None);
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert!(back.sheet(0).unwrap().pivots[0].values_on_rows);
}

/// `workbook()` plus a slicer on "Report" over the Product field of "Sales by Region", with
/// "A" and "C" selected (Product is a column field, so the selection is its hidden items).
fn slicer_workbook() -> Workbook {
    let mut wb = workbook();
    let report = wb.sheet_mut(1).unwrap();
    let pi = report.pivots.iter().position(|p| p.name == "Sales by Region").unwrap();
    report.pivots[pi].filters.push(PivotFilter {
        source_col: "Product".into(),
        selected: Some(vec!["C".into(), "A".into()]),
        ..PivotFilter::default()
    });
    report.slicers.push(Slicer {
        id: 1,
        source: SlicerSource::Pivot {
            pivots: vec![SlicerPivot { sheet: "Report".into(), name: "Sales by Region".into(), id: None }],
            field: "Product".into(),
            sort: PivotSort::Desc,
            cross_filter: SlicerCrossFilter::ShowItemsWithNoData,
            show_missing: false,
        },
        caption: "Pick a product".into(),
        anchor: Anchor { cell: at("M3"), dx: 4.0, dy: 2.0, width: 180.0, height: 240.0, mode: AnchorMode::default() },
        columns: 2,
        name: "Product".into(),
        style: "SlicerStyleDark1".into(),
        row_height: Some(30.0),
        imported_cache: Default::default(),
    });
    wb
}

#[test]
fn pivot_slicer_round_trips() {
    let wb = slicer_workbook();
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let text = |k: &str| String::from_utf8(parts.get(k).unwrap_or_else(|| panic!("missing {k}")).clone()).unwrap();
    let cache = text("xl/slicerCaches/slicerCache1.xml");
    assert!(cache.contains("sourceName=\"Product\""), "{cache}");
    assert!(cache.contains("name=\"Sales by Region\""), "{cache}");
    assert!(cache.contains("<tabular pivotCacheId="), "{cache}");
    assert!(cache.contains(" s=\"1\"") && cache.contains("sortOrder=\"descending\""), "{cache}");
    let slicer = text("xl/slicers/slicer1.xml");
    assert!(slicer.contains("caption=\"Pick a product\"") && slicer.contains("columnCount=\"2\""), "{slicer}");
    let ct = text("[Content_Types].xml");
    assert!(ct.contains("/xl/slicers/slicer1.xml") && ct.contains("/xl/slicerCaches/slicerCache1.xml"), "{ct}");
    assert!(text("xl/workbook.xml").contains("slicerCaches"));
    let ws = text("xl/worksheets/sheet2.xml");
    assert!(ws.contains("x14:slicerList"), "{ws}");
    let drawing =
        parts.keys().filter(|k| k.starts_with("xl/drawings/drawing")).map(|k| text(k)).find(|d| d.contains("sle:slicer")).expect("slicer frame");
    assert!(drawing.contains("mc:AlternateContent") && drawing.contains("mc:Fallback"), "{drawing}");

    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.iter().all(|w| !w.contains("slicer") && !w.contains("embedded object")), "{:?}", report.warnings);
    let a = &wb.sheet(1).unwrap();
    let b = &back.sheet(1).unwrap();
    assert_eq!(b.slicers.len(), 1);
    let (x, y) = (&a.slicers[0], &b.slicers[0]);
    assert_eq!((&y.source, &y.caption, y.columns, &y.name, &y.style), (&x.source, &x.caption, x.columns, &x.name, &x.style));
    assert_eq!(y.anchor.cell, x.anchor.cell);
    assert!((y.anchor.width - x.anchor.width).abs() < 1.0 && (y.anchor.height - x.anchor.height).abs() < 1.0);
    assert!(y.row_height.is_some_and(|h| (h - 30.0).abs() < 1.0), "{:?}", y.row_height);
    let pa = a.pivots.iter().find(|p| p.name == "Sales by Region").unwrap();
    let pb = b.pivots.iter().find(|p| p.name == "Sales by Region").unwrap();
    assert_eq!(pa.filters, pb.filters, "the slicer's selection is the pivot's hidden items");
    // A second save is stable.
    let (again, _) = read_xlsx(&write_xlsx(&back).unwrap()).unwrap();
    assert_eq!(again.sheet(1).unwrap().slicers, b.slicers);
}

#[test]
fn pivot_slicer_cache_keeps_a_unicode_case_variant_selected() {
    let mut wb = slicer_workbook();
    wb.sheet_mut(0).unwrap().cells.set(at("B2"), Cell::value(Value::text("Éclair")));
    wb.sheet_mut(1).unwrap().pivots[0].filters.iter_mut().find(|f| f.source_col == "Product").unwrap().selected = Some(vec!["éCLAIR".into()]);
    let parts = unzip(&write_xlsx(&wb).unwrap());
    let cache = xml::parse(&parts["xl/slicerCaches/slicerCache1.xml"]).unwrap();
    let data = cache.kids("data").next().unwrap();
    let tabular = data.kids("tabular").next().unwrap();
    let items = tabular.kids("items").next().unwrap();
    let selected: Vec<_> = items.kids("i").filter(|i| i.attr("s") == Some("1")).map(|i| i.attr("x").unwrap()).collect();
    assert_eq!(selected, ["0"], "the first cache item is the only selected product");
}

#[test]
fn pivot_slicer_keeps_its_id_bound_target_after_export_renames_it() {
    let mut wb = slicer_workbook();
    let report = wb.sheet_mut(1).unwrap();
    let mut duplicate = report.pivots[0].clone();
    duplicate.id = 42;
    duplicate.anchor = at("AF4");
    duplicate.last_range = None;
    report.pivots.push(duplicate);
    let SlicerSource::Pivot { pivots, .. } = &mut report.slicers[0].source else { panic!("expected pivot slicer") };
    pivots[0].id = Some(42);

    let (back, warnings) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert!(warnings.warnings.iter().all(|w| !w.contains("slicer")), "{:?}", warnings.warnings);
    let report = back.sheet(1).unwrap();
    let second = report.pivots.iter().find(|p| p.anchor == at("AF4")).unwrap();
    let SlicerSource::Pivot { pivots, .. } = &report.slicers[0].source else { panic!("expected pivot slicer") };
    assert_ne!(second.name, report.pivots[0].name);
    assert_eq!(pivots, &[SlicerPivot { sheet: "Report".into(), name: second.name.clone(), id: None }]);
}

/// A slicer grouped with a shape is still read: as before, it is attached on its own (slicers
/// are not written inside groups), and the rest of the group stays grouped.
#[test]
fn grouped_pivot_slicer_is_not_dropped() {
    let mut parts = unzip(&write_xlsx(&slicer_workbook()).unwrap());
    let key =
        parts.keys().find(|k| k.starts_with("xl/drawings/drawing") && String::from_utf8_lossy(&parts[*k]).contains("sle:slicer")).cloned().unwrap();
    let drawing = String::from_utf8(parts.remove(&key).unwrap()).unwrap();
    let (start, end) =
        (drawing.find("<mc:AlternateContent").unwrap(), drawing.find("</mc:AlternateContent>").unwrap() + "</mc:AlternateContent>".len());
    let grouped = format!(
        "{}<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id=\"50\" name=\"With slicer\"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr/>{}<xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"51\" name=\"Beside\"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"95250\" cy=\"95250\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp></xdr:grpSp>{}",
        &drawing[..start],
        &drawing[start..end],
        &drawing[end..]
    );
    parts.insert(key, grouped.into_bytes());
    let refs: Vec<(&str, &[u8])> = parts.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    let (back, report) = read_xlsx(&super::make_zip(&refs)).unwrap();
    let sh = back.sheet(1).unwrap();
    assert_eq!(sh.slicers.len(), 1, "{:?}", report.warnings);
    assert_eq!(sh.groups.len(), 1);
    assert_eq!(sh.groups[0].members.len(), 1, "the slicer is not a group member");
    let (again, _) = read_xlsx(&write_xlsx(&back).unwrap()).unwrap();
    assert_eq!(again.sheet(1).unwrap().slicers.len(), 1);
}

/// A slicer on Product connected to "Sales by Region" and a second PivotTable on the same source
/// that doesn't show Product (so its selection there is a hidden filter).
#[test]
fn pivot_slicer_keeps_every_connected_pivot_table() {
    let mut wb = slicer_workbook();
    let report = wb.sheet_mut(1).unwrap();
    report.pivots.push(PivotTable {
        id: 4,
        name: "Units by Region".into(),
        source: "Data!$A$1:$F$9".into(),
        anchor: at("AF1"),
        rows: vec![field("Region")],
        values: vec![PivotValue { source_col: "Units".into(), func: PivotFunc::Sum, name: "Sum of Units".into(), ..PivotValue::default() }],
        filters: vec![PivotFilter {
            source_col: "Product".into(),
            selected: Some(vec!["A".into(), "C".into()]),
            hidden: true,
            ..PivotFilter::default()
        }],
        ..PivotTable::default()
    });
    if let SlicerSource::Pivot { pivots, .. } = &mut report.slicers[0].source {
        pivots.push(SlicerPivot { sheet: "Report".into(), name: "Units by Region".into(), id: None });
    }
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let text = |k: &str| String::from_utf8(parts.get(k).unwrap_or_else(|| panic!("missing {k}")).clone()).unwrap();
    let cache = text("xl/slicerCaches/slicerCache1.xml");
    assert!(cache.contains("name=\"Sales by Region\"") && cache.contains("name=\"Units by Region\""), "{cache}");
    // The connected PivotTables share one pivot cache, as Excel requires.
    let cache_id = |name: &str| {
        let t = parts
            .keys()
            .filter(|k| k.starts_with("xl/pivotTables/pivotTable"))
            .map(|k| text(k))
            .find(|t| t.contains(&format!("name=\"{name}\"")))
            .unwrap();
        t.split("cacheId=\"").nth(1).and_then(|s| s.split('"').next()).unwrap().to_string()
    };
    assert_eq!(cache_id("Sales by Region"), cache_id("Units by Region"));

    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.iter().all(|w| !w.contains("slicer")), "{:?}", report.warnings);
    let (a, b) = (wb.sheet(1).unwrap(), back.sheet(1).unwrap());
    assert_eq!(b.slicers.len(), 1);
    assert_eq!(b.slicers[0].source, a.slicers[0].source);
    for name in ["Sales by Region", "Units by Region", "Trend", "PivotTable3"] {
        let pa = a.pivots.iter().find(|p| p.name == name).unwrap();
        let pb = b.pivots.iter().find(|p| p.name == name).unwrap();
        assert_eq!((&pa.rows, &pa.columns, &pa.filters), (&pb.rows, &pb.columns, &pb.filters), "{name}");
    }
}

/// PivotTables a slicer connects share one cache only when they have the same calculated fields:
/// a cache's calculated fields are read back into each of its tables, so sharing would add one
/// table's calculated field to the other.
#[test]
fn pivot_slicer_shares_no_cache_across_calculated_fields() {
    let mut wb = slicer_workbook();
    let report = wb.sheet_mut(1).unwrap();
    let pi = report.pivots.iter().position(|p| p.name == "Sales by Region").unwrap();
    report.pivots[pi].calculated_fields.push(PivotCalcField { name: "Price".into(), formula: "=Sales/Units".into() });
    report.pivots.push(PivotTable {
        id: 4,
        name: "Units by Region".into(),
        source: "Data!$A$1:$F$9".into(),
        anchor: at("AF1"),
        rows: vec![field("Region")],
        values: vec![PivotValue { source_col: "Units".into(), func: PivotFunc::Sum, name: "Sum of Units".into(), ..PivotValue::default() }],
        filters: vec![PivotFilter {
            source_col: "Product".into(),
            selected: Some(vec!["A".into(), "C".into()]),
            hidden: true,
            ..PivotFilter::default()
        }],
        ..PivotTable::default()
    });
    if let SlicerSource::Pivot { pivots, .. } = &mut report.slicers[0].source {
        pivots.push(SlicerPivot { sheet: "Report".into(), name: "Units by Region".into(), id: None });
    }
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    let calc = |name: &str| back.sheet(1).unwrap().pivots.iter().find(|p| p.name == name).unwrap().calculated_fields.clone();
    assert_eq!(calc("Sales by Region"), vec![PivotCalcField { name: "Price".into(), formula: "=Sales/Units".into() }]);
    assert_eq!(calc("Units by Region"), vec![]);

    // With the same calculated fields they share one cache and stay connected.
    let report = wb.sheet_mut(1).unwrap();
    let units = report.pivots.iter().position(|p| p.name == "Units by Region").unwrap();
    report.pivots[units].calculated_fields.push(PivotCalcField { name: "Price".into(), formula: "=Sales/Units".into() });
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(back.sheet(1).unwrap().slicers[0].source, wb.sheet(1).unwrap().slicers[0].source);
}

/// A slicer on a date field grouped by quarters lists the groups, in date order.
#[test]
fn pivot_slicer_on_grouped_dates_writes_the_groups() {
    let mut wb = workbook();
    let report = wb.sheet_mut(1).unwrap();
    report.pivots.push(PivotTable {
        id: 4,
        name: "By Quarter".into(),
        source: "Data!$A$1:$F$9".into(),
        anchor: at("AF1"),
        rows: vec![PivotField { source_col: "Date".into(), date_group: PivotDateGroup::Quarters, ..PivotField::default() }],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..PivotValue::default() }],
        filters: vec![PivotFilter { source_col: "Date".into(), selected: Some(vec!["Qtr2".into()]), ..PivotFilter::default() }],
        ..PivotTable::default()
    });
    report.slicers.push(Slicer {
        id: 1,
        source: SlicerSource::Pivot {
            pivots: vec![SlicerPivot { sheet: "Report".into(), name: "By Quarter".into(), id: None }],
            field: "Date".into(),
            sort: PivotSort::Asc,
            cross_filter: SlicerCrossFilter::ShowItemsWithDataAtTop,
            show_missing: true,
        },
        caption: "Date".into(),
        anchor: Anchor { cell: at("AJ1"), dx: 0.0, dy: 0.0, width: 180.0, height: 240.0, mode: AnchorMode::default() },
        columns: 1,
        name: "Date".into(),
        style: String::new(),
        row_height: None,
        imported_cache: Default::default(),
    });
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let cache = String::from_utf8(parts["xl/slicerCaches/slicerCache1.xml"].clone()).unwrap();
    // Items: <start, Qtr1..Qtr4, >end, listed in that order, with only Qtr2 selected.
    let items = cache.split("<items").nth(1).unwrap();
    let xs: Vec<&str> = items.split("<i x=\"").skip(1).map(|s| s.split('"').next().unwrap()).collect();
    assert_eq!(xs, ["0", "1", "2", "3", "4", "5"], "{cache}");
    assert!(items.contains("<i x=\"2\" s=\"1\"/>") && items.matches("s=\"1\"").count() == 1, "{cache}");

    let (back, _) = read_xlsx(&bytes).unwrap();
    let b = back.sheet(1).unwrap();
    assert_eq!(b.slicers[0].source, wb.sheet(1).unwrap().slicers[0].source);
    let pb = b.pivots.iter().find(|p| p.name == "By Quarter").unwrap();
    assert_eq!(pb.filters, vec![PivotFilter { source_col: "Date".into(), selected: Some(vec!["Qtr2".into()]), ..PivotFilter::default() }]);
}

/// With a date grouped at several levels, Excel keeps each coarser level in its own cache field
/// ("Years" over "Date"), and a slicer on that level names it as its source. Such a slicer is
/// skipped with one warning that says so, and the PivotTable is kept.
#[test]
fn pivot_slicer_on_a_coarser_date_level_is_skipped_with_a_warning() {
    let mut wb = workbook();
    let report = wb.sheet_mut(1).unwrap();
    report.pivots.push(PivotTable {
        id: 4,
        name: "By Year".into(),
        source: "Data!$A$1:$F$9".into(),
        anchor: at("AF1"),
        rows: vec![
            PivotField { source_col: "Date".into(), date_group: PivotDateGroup::Years, ..PivotField::default() },
            PivotField { source_col: "Date".into(), date_group: PivotDateGroup::Months, ..PivotField::default() },
        ],
        values: vec![PivotValue { source_col: "Sales".into(), func: PivotFunc::Sum, name: "Sum of Sales".into(), ..PivotValue::default() }],
        ..PivotTable::default()
    });
    report.slicers.push(Slicer {
        id: 1,
        source: SlicerSource::Pivot {
            pivots: vec![SlicerPivot { sheet: "Report".into(), name: "By Year".into(), id: None }],
            field: "Date".into(),
            sort: PivotSort::Asc,
            cross_filter: SlicerCrossFilter::ShowItemsWithDataAtTop,
            show_missing: true,
        },
        caption: "Years".into(),
        anchor: Anchor { cell: at("AJ1"), dx: 0.0, dy: 0.0, width: 180.0, height: 240.0, mode: AnchorMode::default() },
        columns: 1,
        name: "Years".into(),
        style: String::new(),
        row_height: None,
        imported_cache: Default::default(),
    });
    let mut parts = unzip(&write_xlsx(&wb).unwrap());
    let defs: Vec<String> = parts
        .iter()
        .filter(|(k, _)| k.starts_with("xl/pivotCache/pivotCacheDefinition"))
        .map(|(_, v)| String::from_utf8(v.clone()).unwrap())
        .collect();
    assert!(defs.iter().any(|d| d.contains("<cacheField name=\"Years\"") && d.contains("databaseField=\"0\"")), "{defs:?}");
    let key = "xl/slicerCaches/slicerCache1.xml".to_string();
    let cache = String::from_utf8(parts.remove(&key).unwrap()).unwrap();
    let edited = cache.replace("sourceName=\"Date\"", "sourceName=\"Years\"");
    assert_ne!(cache, edited);
    parts.insert(key, edited.into_bytes());
    let refs: Vec<(&str, &[u8])> = parts.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    let (back, report) = read_xlsx(&super::make_zip(&refs)).unwrap();
    let b = back.sheet(1).unwrap();
    assert!(b.slicers.is_empty(), "{:?}", b.slicers);
    let about: Vec<&String> = report.warnings.iter().filter(|w| w.contains("slicer")).collect();
    assert_eq!(about.len(), 1, "{:?}", report.warnings);
    assert!(about[0].contains("coarser date level of \"Date\""), "{about:?}");
    let pb = b.pivots.iter().find(|p| p.name == "By Year").unwrap();
    assert_eq!(pb.rows.iter().map(|f| f.date_group).collect::<Vec<_>>(), [PivotDateGroup::Years, PivotDateGroup::Months]);
    let _ = write_xlsx(&back).unwrap();
}

#[test]
fn hostile_slicer_parts_warn_not_panic() {
    let bytes = write_xlsx(&slicer_workbook()).unwrap();
    let cache = "xl/slicerCaches/slicerCache1.xml";
    type XmlEdit<'a> = (&'a str, &'a dyn Fn(&str) -> String);
    let edits: [XmlEdit<'_>; 7] = [
        // The cache names a PivotTable that doesn't exist.
        (cache, &|s| s.replace("name=\"Sales by Region\"", "name=\"Nowhere\"")),
        (cache, &|s| s.replace("tabId=\"", "tabId=\"99")),
        (cache, &|s| s.replace("pivotCacheId=\"", "pivotCacheId=\"77")),
        (cache, &|s| s.replace("<i x=\"", "<i x=\"4294967")),
        (cache, &|_| "garbage <<<".into()),
        ("xl/slicers/slicer1.xml", &|s| s.replace("cache=\"", "cache=\"Other")),
        ("xl/slicers/slicer1.xml", &|_| "<slicers/>".into()),
    ];
    for (part, f) in edits {
        let mut parts = unzip(&bytes);
        let old = String::from_utf8(parts.remove(part).unwrap()).unwrap();
        let new = f(&old);
        assert_ne!(old, new, "edit to {part} did nothing");
        let mut list: Vec<(String, Vec<u8>)> = parts.into_iter().collect();
        list.push((part.to_string(), new.into_bytes()));
        let refs: Vec<(&str, &[u8])> = list.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        let (wb, report) = read_xlsx(&super::make_zip(&refs)).unwrap();
        let sh = wb.sheet(1).unwrap();
        if sh.slicers.is_empty() {
            // One warning names the dropped slicer, not a second one for its frame.
            let about = report.warnings.iter().filter(|w| w.contains("\"Product\"")).count();
            assert_eq!(about, 1, "after editing {part}: {:?}", report.warnings);
        }
        // Whatever was read saves again.
        let _ = write_xlsx(&wb).unwrap();
    }
}

#[test]
fn manual_order_in_cache_order_is_kept() {
    // Not auto-sorted, items written in cache order: the order is still the file's, so a
    // refresh over reordered source rows keeps it.
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots[0].columns[0].item_order.clear();
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(back.sheet(1).unwrap().pivots[0].columns[0].item_order, ["A", "B", "C"]);
}

#[test]
fn early_dates_in_caches_count_real_days() {
    // Excel writes serial 1 as 1899-12-31 (ISO dates count days from 1899-12-30), not as the
    // 1900 calendar's 1900-01-01, which it reads as serial 2.
    let mut wb = workbook();
    let date_style = wb.sheet(0).unwrap().cells.get(at("C2")).unwrap().style;
    wb.sheet_mut(0)
        .unwrap()
        .cells
        .set(at("C2"), Cell { value: Value::number(1.5), formula: None, style: date_style, rich: Default::default(), py: None });
    let parts = unzip(&write_xlsx(&wb).unwrap());
    let caches: String =
        parts.iter().filter(|(k, _)| k.contains("pivotCacheDefinition")).map(|(_, v)| String::from_utf8_lossy(v).into_owned()).collect();
    assert!(caches.contains("minDate=\"1899-12-31T12:00:00\"") && caches.contains("startDate=\"1899-12-31T00:00:00\""), "{caches}");
    assert!(!caches.contains("1900-01-01T"), "{caches}");
}

#[test]
fn location_without_field_headers_has_no_values_row() {
    let mut wb = workbook();
    {
        let p = &mut wb.sheet_mut(1).unwrap().pivots[2];
        p.values.push(PivotValue { source_col: "Sales".into(), name: "Sum of Sales".into(), ..PivotValue::default() });
        p.layout = PivotLayout::Outline;
        p.show_headers = false;
    }
    let parts = unzip(&write_xlsx(&wb).unwrap());
    let t3 = String::from_utf8(parts.get("xl/pivotTables/pivotTable3.xml").unwrap().clone()).unwrap();
    assert!(t3.contains("firstHeaderRow=\"1\" firstDataRow=\"1\""), "{t3}");
    wb.sheet_mut(1).unwrap().pivots[2].show_headers = true;
    let parts = unzip(&write_xlsx(&wb).unwrap());
    let t3 = String::from_utf8(parts.get("xl/pivotTables/pivotTable3.xml").unwrap().clone()).unwrap();
    assert!(t3.contains("firstHeaderRow=\"1\" firstDataRow=\"2\""), "{t3}");
    {
        let p = &mut wb.sheet_mut(1).unwrap().pivots[2];
        p.values.push(PivotValue { source_col: "Sales".into(), name: "Sum of Sales".into(), ..PivotValue::default() });
        p.show_values_row = false;
    }
    let parts = unzip(&write_xlsx(&wb).unwrap());
    let t3 = String::from_utf8(parts.get("xl/pivotTables/pivotTable3.xml").unwrap().clone()).unwrap();
    assert!(t3.contains("firstHeaderRow=\"0\""), "{t3}");
    assert!(t3.contains("<x14:pivotTableDefinition hideValuesRow=\"1\"/>"), "{t3}");
}

const SIMPLE_TABLE: &str = r#"<pivotTableDefinition name="Sales"><location ref="C1:D4"/><pivotFields><pivotField axis="axisRow"><items><item x="0"/><item t="default"/></items></pivotField><pivotField dataField="1"/></pivotFields><rowFields><field x="0"/></rowFields><dataFields><dataField name="Total" fld="1"/></dataFields></pivotTableDefinition>"#;
const CACHE_PART: &str = "xl/pivotCache/pivotCacheDefinition1.xml";

/// Rewrites the uncompressed size a zip's central directory declares for `name`.
fn declare_size(mut zip: Vec<u8>, name: &str, size: u32) -> Vec<u8> {
    let at = (0..zip.len().saturating_sub(46))
        .find(|&i| {
            zip[i..i + 4] == [0x50, 0x4b, 0x01, 0x02] && {
                let len = u16::from_le_bytes([zip[i + 28], zip[i + 29]]) as usize;
                zip.get(i + 46..i + 46 + len) == Some(name.as_bytes())
            }
        })
        .unwrap();
    zip[at + 24..at + 28].copy_from_slice(&size.to_le_bytes());
    zip
}

#[test]
fn unreadable_pivot_cache_warns() {
    // Control: a readable cache gives a PivotTable and no cache warning.
    let (wb, report) = read_xlsx(&with_pivot(SIMPLE_TABLE, Some(GOOD_CACHE))).unwrap();
    assert_eq!(wb.sheet(0).unwrap().pivots.len(), 1, "{:?}", report.warnings);
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable's cache")), "{:?}", report.warnings);
    // Malformed and missing caches: the workbook opens and the lost PivotTable is reported.
    let lost = format!("a PivotTable's cache {CACHE_PART} is missing or could not be read; kept as plain cells");
    for cache in [Some("garbage <<<"), None] {
        let (wb, report) = read_xlsx(&with_pivot(SIMPLE_TABLE, cache)).unwrap();
        assert!(wb.sheet(0).unwrap().pivots.is_empty());
        assert!(report.warnings.contains(&lost), "{cache:?}: {:?}", report.warnings);
    }
}

#[test]
fn unresolved_slicer_cache_is_skipped_and_dropped_on_save() {
    let bytes = write_xlsx(&slicer_workbook()).unwrap();
    let cache = "xl/slicerCaches/slicerCache1.xml";
    for replacement in [("pivotCacheId=\"", "pivotCacheId=\"77"), (" pivotCacheId=\"1\"", "")] {
        let mut parts = unzip(&bytes);
        let original = String::from_utf8(parts.remove(cache).unwrap()).unwrap();
        let edited = original.replace(replacement.0, replacement.1);
        assert_ne!(original, edited);
        parts.insert(cache.into(), edited.into_bytes());
        let refs: Vec<(&str, &[u8])> = parts.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        let (wb, report) = read_xlsx(&super::make_zip(&refs)).unwrap();
        assert!(wb.sheet(1).unwrap().slicers.is_empty());
        assert!(report.warnings.iter().any(|w| w.contains("has no resolvable PivotTable cache; skipped")), "{:?}", report.warnings);
        let saved = unzip(&write_xlsx(&wb).unwrap());
        assert!(!saved.keys().any(|k| k.starts_with("xl/slicers/") || k.starts_with("xl/slicerCaches/")));
        assert!(!saved.values().any(|v| String::from_utf8_lossy(v).contains("x14:slicerList")));
    }
}

#[test]
fn oversized_pivot_cache_warns() {
    // The cache declares more than the per-part limit, so it is refused before it inflates.
    let declared = u32::try_from(crate::package::MAX_PART + 1).unwrap();
    let bytes = declare_size(with_pivot(SIMPLE_TABLE, Some(GOOD_CACHE)), CACHE_PART, declared);
    let (wb, report) = read_xlsx(&bytes).unwrap();
    assert_eq!(wb.sheet(0).unwrap().name, "Data");
    assert!(wb.sheet(0).unwrap().pivots.is_empty());
    let limit = crate::package::MAX_PART;
    let lost = format!("a PivotTable's cache is too large to read ({CACHE_PART} expands to more than {limit} bytes); kept as plain cells");
    assert!(report.warnings.contains(&lost), "{:?}", report.warnings);
}

/// A one-sheet-of-data workbook with a pivot on "Report": `columns` are the source columns
/// (header, values), `pt` the pivot built on `Data!A1:<last>`.
fn small_pivot(columns: &[(&str, Vec<Value>)], pt: impl FnOnce(&mut PivotTable)) -> HashMap<String, String> {
    let mut wb = Workbook::new();
    let data = wb.sheet_mut(0).unwrap();
    data.name = "Data".into();
    let mut rows = 0;
    for (c, (h, vals)) in columns.iter().enumerate() {
        data.cells.set(CellRef::new(0, c as u32), Cell::value(Value::text(*h)));
        for (r, v) in vals.iter().enumerate() {
            if *v != Value::Empty {
                data.cells.set(CellRef::new(r as u32 + 1, c as u32), Cell::value(v.clone()));
            }
        }
        rows = rows.max(vals.len());
    }
    let last = format!("{}{}", gridcraft_core::col_to_letters(columns.len() as u32 - 1), rows + 1);
    let mut table = PivotTable { id: 1, name: "PT".into(), source: format!("Data!$A$1:{last}"), anchor: at("A3"), ..PivotTable::default() };
    pt(&mut table);
    let mut report = Sheet::new("Report");
    report.pivots = vec![table];
    wb.sheets.push(Arc::new(report));
    unzip(&write_xlsx(&wb).unwrap()).into_iter().map(|(k, v)| (k, String::from_utf8_lossy(&v).into_owned())).collect()
}

/// #1447: two value fields and no column field: Excel 365 adds a `Values` row unless told not to.
#[test]
fn two_value_fields_without_columns_hide_the_values_row() {
    let cols = [
        ("Region", vec![Value::text("East"), Value::text("West"), Value::text("East")]),
        ("Sales", vec![Value::number(10.0), Value::number(20.0), Value::number(5.0)]),
        ("Qty", vec![Value::number(1.0), Value::number(2.0), Value::number(3.0)]),
    ];
    let value = |c: &str| PivotValue { source_col: c.into(), name: format!("Sum of {c}"), ..PivotValue::default() };
    let two = small_pivot(&cols, |p| {
        p.rows = vec![field("Region")];
        p.values = vec![value("Sales"), value("Qty")];
    });
    let t = &two["xl/pivotTables/pivotTable1.xml"];
    assert!(t.contains("firstHeaderRow=\"0\" firstDataRow=\"1\""), "{t}");
    assert!(!t.contains("hideValuesRow"), "{t}");
    let one = small_pivot(&cols, |p| {
        p.rows = vec![field("Region")];
        p.values = vec![value("Sales")];
    });
    let t = &one["xl/pivotTables/pivotTable1.xml"];
    assert!(t.contains("firstHeaderRow=\"1\""), "{t}");
    assert!(!t.contains("hideValuesRow"), "{t}");

    let mut wb = workbook();
    let p = &mut wb.sheet_mut(1).unwrap().pivots[2];
    p.filters.clear();
    p.layout = PivotLayout::Outline;
    p.show_headers = true;
    p.show_values_row = true;
    p.values.push(value("Sales"));
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert!(back.sheet(1).unwrap().pivots[2].show_values_row);
}

#[test]
fn separate_imported_caches_and_sheet_relative_defined_names_do_not_merge_caches() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().name = "S1".into();
    for (c, v) in [("A1", Value::text("K")), ("B1", Value::text("V")), ("A2", Value::text("x")), ("B2", Value::number(10.0))] {
        wb.sheet_mut(0).unwrap().cells.set(at(c), Cell::value(v));
    }
    let mut s2 = Sheet::new("S2");
    for (c, v) in [("A1", Value::text("K")), ("B1", Value::text("V")), ("A2", Value::text("x")), ("B2", Value::number(99.0))] {
        s2.cells.set(at(c), Cell::value(v));
    }
    wb.sheets.push(Arc::new(s2));
    wb.names.push(DefinedName {
        name: "RelRange".into(),
        scope: None,
        formula: "A1:B2".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });

    let mk_pt = |id: u32, name: &str, cache_id: Option<u32>| PivotTable {
        id,
        name: name.into(),
        source: "RelRange".into(),
        anchor: at("D1"),
        rows: vec![field("K")],
        values: vec![PivotValue { source_col: "V".into(), name: "Sum of V".into(), ..PivotValue::default() }],
        cache_id: gridcraft_model::PivotCacheId(cache_id),
        ..PivotTable::default()
    };
    wb.sheet_mut(0).unwrap().pivots.push(mk_pt(1, "PT1", None));
    wb.sheet_mut(1).unwrap().pivots.push(mk_pt(2, "PT2", None));

    let parts = unzip(&write_xlsx(&wb).unwrap());
    assert!(parts.contains_key("xl/pivotCache/pivotCacheDefinition1.xml"));
    assert!(parts.contains_key("xl/pivotCache/pivotCacheDefinition2.xml"));
    let r1 = String::from_utf8(parts["xl/pivotCache/pivotCacheRecords1.xml"].clone()).unwrap();
    let r2 = String::from_utf8(parts["xl/pivotCache/pivotCacheRecords2.xml"].clone()).unwrap();
    assert!(r1.contains("v=\"10\""), "{r1}");
    assert!(r2.contains("v=\"99\""), "{r2}");

    // Same sheet and source, but distinct imported cache ids stay separate while matching cache ids share one cache.
    std::sync::Arc::make_mut(&mut wb.sheets[1]).pivots.clear();
    wb.sheet_mut(0).unwrap().pivots = vec![
        PivotTable { source: "S1!$A$1:$B$2".into(), ..mk_pt(1, "PT1", Some(1)) },
        PivotTable { source: "S1!$A$1:$B$2".into(), anchor: at("G1"), ..mk_pt(2, "PT2", Some(2)) },
        PivotTable { source: "S1!$A$1:$B$2".into(), anchor: at("J1"), ..mk_pt(3, "PT3", Some(1)) },
    ];
    let parts = unzip(&write_xlsx(&wb).unwrap());
    assert!(parts.contains_key("xl/pivotCache/pivotCacheDefinition1.xml"));
    assert!(parts.contains_key("xl/pivotCache/pivotCacheDefinition2.xml"));
    assert!(!parts.contains_key("xl/pivotCache/pivotCacheDefinition3.xml"));
}

/// A slicer cache's defined name read from a file is the cache's own: saving again writes it once,
/// under the same name, not as a plain name beside a renumbered cache.
#[test]
fn a_read_slicer_cache_name_is_written_once_under_its_name() {
    let wb = slicer_workbook();
    let names = |bytes: &[u8]| {
        let wbx = String::from_utf8(unzip(bytes)["xl/workbook.xml"].clone()).unwrap();
        wbx.match_indices("<definedName name=\"").map(|(i, m)| wbx[i + m.len()..].split('"').next().unwrap().to_string()).collect::<Vec<_>>()
    };
    let first = write_xlsx(&wb).unwrap();
    let (back, _) = read_xlsx(&first).unwrap();
    let second = write_xlsx(&back).unwrap();
    assert_eq!(names(&second), names(&first));
}

#[test]
fn slicer_cache_names_respect_ordinary_definitions() {
    for (scope, formula) in [(None, "#N/A"), (None, "42"), (Some(1), "#N/A")] {
        let mut wb = slicer_workbook();
        let ordinary = DefinedName {
            name: "Slicer_Product".into(),
            scope,
            formula: formula.into(),
            comment: "Keep this definition".into(),
            hidden: true,
            uid: Default::default(),
            legacy_grid: false,
        };
        wb.names.push(ordinary.clone());
        let report = wb.sheet_mut(1).unwrap();
        let mut second = report.slicers[0].clone();
        second.id += 1;
        second.name = "Another product filter".into();
        second.anchor.cell = at("M20");
        report.slicers.push(second);
        let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
        assert!(back.names.contains(&ordinary), "{scope:?}, {formula}: {:?}", back.names);
        for name in ["Slicer_Product2", "Slicer_Product3"] {
            assert_eq!(back.names.iter().filter(|n| n.name == name && n.formula == "#N/A").count(), 1);
        }
        assert_eq!(back.sheet(1).unwrap().slicers.len(), 2);
    }
}

#[test]
fn pivot_style_options_round_trip_all_booleans() {
    let mut wb = workbook();
    {
        let s = wb.sheet_mut(1).unwrap();
        s.pivots[0].style = "PivotStyleMedium9".into();
        s.pivots[0].style_options = PivotStyleOptions {
            show_row_headers: false,
            show_col_headers: true,
            show_row_stripes: true,
            show_col_stripes: false,
            show_last_column: true,
        };
        s.pivots[1].style = "PivotStyleDark3".into();
        s.pivots[1].style_options = PivotStyleOptions {
            show_row_headers: true,
            show_col_headers: false,
            show_row_stripes: false,
            show_col_stripes: true,
            show_last_column: false,
        };
    }
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let t1 = String::from_utf8(parts["xl/pivotTables/pivotTable1.xml"].clone()).unwrap();
    assert!(
        t1.contains(
            "<pivotTableStyleInfo name=\"PivotStyleMedium9\" showRowHeaders=\"0\" showColHeaders=\"1\" showRowStripes=\"1\" showColStripes=\"0\" showLastColumn=\"1\"/>"
        ),
        "{t1}"
    );
    let (back, _) = read_xlsx(&bytes).unwrap();
    assert_eq!(back.sheet(1).unwrap().pivots[0].style_options, wb.sheet(1).unwrap().pivots[0].style_options);
    assert_eq!(back.sheet(1).unwrap().pivots[1].style_options, wb.sheet(1).unwrap().pivots[1].style_options);
}

#[test]
fn imported_custom_table_style_and_row_col_items_are_parsed() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    wb.sheet_mut(1).unwrap().pivots[0].style = "CustomPivotTheme".into();
    let raw = write_xlsx(&wb).unwrap();

    // Rewrite xl/styles.xml and xl/pivotTables/pivotTable1.xml inside the synthetic zip to include
    // workbook-defined <dxfs>, <tableStyles> (both a pivot style and a pivot="0" slicer style),
    // and explicit <rowItems>/<colItems> with data, subtotal, blank, and grand items.
    let mut parts = unzip(&raw);
    let styles = String::from_utf8(parts["xl/styles.xml"].clone()).unwrap();
    let dxfs_and_tables = concat!(
        "<dxfs count=\"5\">",
        "<dxf><font><color theme=\"3\"/></font></dxf>",
        "<dxf><font><b/><i val=\"0\"/><color theme=\"0\"/></font><fill><patternFill patternType=\"solid\"><fgColor theme=\"5\"/><bgColor theme=\"2\"/></patternFill></fill><border><bottom style=\"thin\"><color theme=\"4\"/></bottom></border></dxf>",
        "<dxf><font><color theme=\"1\"/></font><fill><patternFill><bgColor theme=\"0\" tint=\"-0.05\"/></patternFill></fill></dxf>",
        "<dxf><font><b/><color theme=\"1\"/></font><fill><patternFill><bgColor theme=\"0\" tint=\"-0.15\"/></patternFill></fill><border><top style=\"thin\"><color theme=\"4\"/></top><bottom style=\"thin\"><color theme=\"4\"/></bottom></border></dxf>",
        "<dxf><font><b/><color theme=\"1\"/></font><fill><patternFill patternType=\"solid\"><bgColor theme=\"0\" tint=\"-0.05\"/></patternFill></fill></dxf>",
        "</dxfs>",
        "<tableStyles count=\"2\" defaultTableStyle=\"TableStyleMedium2\" defaultPivotStyle=\"PivotStyleLight16\">",
        "<tableStyle name=\"CustomPivotTheme\" table=\"0\" count=\"5\">",
        "<tableStyleElement type=\"wholeTable\" dxfId=\"0\"/>",
        "<tableStyleElement type=\"headerRow\" dxfId=\"1\"/>",
        "<tableStyleElement type=\"firstRowStripe\" size=\"2\" dxfId=\"2\"/>",
        "<tableStyleElement type=\"firstSubtotalRow\" dxfId=\"3\"/>",
        "<tableStyleElement type=\"totalRow\" dxfId=\"4\"/>",
        "</tableStyle>",
        "<tableStyle name=\"IgnoredSlicerStyle\" pivot=\"0\" table=\"0\" count=\"1\">",
        "<tableStyleElement type=\"wholeTable\" dxfId=\"0\"/>",
        "</tableStyle>",
        "</tableStyles></styleSheet>"
    );
    let idx = styles.find("<dxfs").unwrap();
    let patched_styles = format!("{}{}", &styles[..idx], dxfs_and_tables);
    parts.insert("xl/styles.xml".into(), patched_styles.into_bytes());

    let pt_xml = String::from_utf8(parts["xl/pivotTables/pivotTable1.xml"].clone()).unwrap();
    let items_xml = concat!(
        "<rowItems count=\"5\">",
        "<i><x v=\"0\"/></i>",
        "<i t=\"default\"><x v=\"0\"/></i>",
        "<i t=\"blank\"/>",
        "<i t=\"sum\" r=\"1\"><x v=\"0\"/></i>",
        "<i t=\"grand\"><x/></i>",
        "</rowItems>",
        "<colItems count=\"3\">",
        "<i><x v=\"0\"/></i>",
        "<i t=\"default\"><x v=\"0\"/></i>",
        "<i t=\"grand\"><x/></i>",
        "</colItems>"
    );
    let patched_pt = pt_xml.replace("<pivotTableStyleInfo", &format!("{items_xml}<pivotTableStyleInfo"));
    parts.insert("xl/pivotTables/pivotTable1.xml".into(), patched_pt.into_bytes());

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }

    let (back, _) = read_xlsx(buf.get_ref()).unwrap();
    let pt = &back.sheet(1).unwrap().pivots[0];
    let custom = pt.custom_style.0.as_ref().expect("custom style parsed");
    assert_eq!(custom.len(), 5);
    let header = custom.iter().find(|e| e.kind == "headerRow").unwrap();
    assert!(header.style.font.bold);
    assert_eq!(header.style.font.color, Color::Theme(0, 0));
    assert_eq!(header.style.fill, Fill::solid(Color::Theme(2, 0)));
    let stripe = custom.iter().find(|e| e.kind == "firstRowStripe").unwrap();
    assert_eq!(stripe.size, 2);
    // Explicit `<color theme="1"/>` must remain Theme(1, 0) rather than Auto so it overrides wholeTable.
    assert_eq!(stripe.style.font.color, Color::Theme(1, 0));

    let grid = pt.style_grid.0.as_ref().expect("style grid parsed");
    assert_eq!(
        grid.row_roles,
        vec![PivotRowRole::Data, PivotRowRole::Subtotal(0), PivotRowRole::Blank, PivotRowRole::Subtotal(1), PivotRowRole::GrandTotal,]
    );
    assert_eq!(grid.col_roles, vec![PivotColRole::Data, PivotColRole::Subtotal(0), PivotColRole::GrandTotal]);
}

#[test]
fn hostile_row_item_repeat_count_does_not_overflow_and_empty_custom_table_style_is_kept() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    wb.sheet_mut(1).unwrap().pivots[0].style = "EmptyCustomPivot".into();
    let raw = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&raw);
    let styles = String::from_utf8(parts["xl/styles.xml"].clone()).unwrap();
    let idx = styles.find("<dxfs").unwrap();
    let patched_styles = format!(
        "{}<dxfs count=\"0\"/><tableStyles count=\"1\"><tableStyle name=\"EmptyCustomPivot\" pivot=\"1\" count=\"0\"/></tableStyles></styleSheet>",
        &styles[..idx]
    );
    parts.insert("xl/styles.xml".into(), patched_styles.into_bytes());
    let pt_xml = String::from_utf8(parts["xl/pivotTables/pivotTable1.xml"].clone()).unwrap();
    let patched_pt = pt_xml.replace("<pivotTableStyleInfo", r#"<rowItems count="1"><i r="4294967295"><x v="0"/></i></rowItems><pivotTableStyleInfo"#);
    parts.insert("xl/pivotTables/pivotTable1.xml".into(), patched_pt.into_bytes());
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }
    let (back, _) = read_xlsx(buf.get_ref()).unwrap();
    let pt = &back.sheet(1).unwrap().pivots[0];
    let custom = pt.custom_style.0.as_ref().expect("empty custom style must be preserved");
    assert!(custom.is_empty());
    let grid = pt.style_grid.0.as_ref().expect("style grid parsed without overflow");
    assert_eq!(grid.row_roles, vec![PivotRowRole::Data]);
}

#[test]
fn external_and_unresolved_worksheet_source_pivots_are_preserved_on_round_trip() {
    // Build a synthetic workbook with one local PivotTable (cacheId=1) AND two unresolvable
    // PivotTables: one pointing to an external workbook (<worksheetSource ref="A1:C10" sheet="Ext" r:id="rId2"/>)
    // and one pointing to an unresolved named table (<worksheetSource name="missing_table"/>).
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let base = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&base);

    let ext_cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1" recordCount="1">
<cacheSource type="worksheet"><worksheetSource ref="A1:C10" sheet="Ext" r:id="rId2"/></cacheSource>
<cacheFields count="2"><cacheField name="Region"><sharedItems count="1"><s v="North"/></sharedItems></cacheField><cacheField name="Sales"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" minValue="10" maxValue="10"/></cacheField></cacheFields>
</pivotCacheDefinition>"#;
    let ext_cache_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords" Target="pivotCacheRecords2.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="file:///C:/ext/BookExt.xlsx" TargetMode="External"/>
</Relationships>"#;
    let ext_records_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheRecords xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" count="1"><r><x v="0"/><n v="10"/></r></pivotCacheRecords>"#;
    let ext_table_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="ExtPivot" cacheId="99">
<location ref="A15:B17" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>
<pivotFields count="2"><pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField><pivotField dataField="1" showAll="0"/></pivotFields>
<rowFields count="1"><field x="0"/></rowFields>
<dataFields count="1"><dataField name="Sum of Sales" fld="1" baseField="0" baseItem="0"/></dataFields>
</pivotTableDefinition>"#;
    let ext_table_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="../pivotCache/pivotCacheDefinition2.xml"/>
</Relationships>"#;

    let missing_cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1" recordCount="1">
<cacheSource type="worksheet"><worksheetSource name="missing_table"/></cacheSource>
<cacheFields count="2"><cacheField name="Item"><sharedItems count="1"><s v="Widget"/></sharedItems></cacheField><cacheField name="Qty"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" minValue="5" maxValue="5"/></cacheField></cacheFields>
</pivotCacheDefinition>"#;
    let missing_cache_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords" Target="pivotCacheRecords3.xml"/>
</Relationships>"#;
    let missing_records_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheRecords xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" count="1"><r><x v="0"/><n v="5"/></r></pivotCacheRecords>"#;
    let missing_table_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="MissingNamePivot" cacheId="100">
<location ref="E15:F17" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>
<pivotFields count="2"><pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField><pivotField dataField="1" showAll="0"/></pivotFields>
<rowFields count="1"><field x="0"/></rowFields>
<dataFields count="1"><dataField name="Sum of Qty" fld="1" baseField="0" baseItem="0"/></dataFields>
</pivotTableDefinition>"#;
    let missing_table_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="../pivotCache/pivotCacheDefinition3.xml"/>
</Relationships>"#;

    parts.insert("xl/pivotCache/pivotCacheDefinition2.xml".into(), ext_cache_xml.as_bytes().to_vec());
    parts.insert("xl/pivotCache/_rels/pivotCacheDefinition2.xml.rels".into(), ext_cache_rels.as_bytes().to_vec());
    parts.insert("xl/pivotCache/pivotCacheRecords2.xml".into(), ext_records_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/pivotTable2.xml".into(), ext_table_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/_rels/pivotTable2.xml.rels".into(), ext_table_rels.as_bytes().to_vec());

    parts.insert("xl/pivotCache/pivotCacheDefinition3.xml".into(), missing_cache_xml.as_bytes().to_vec());
    parts.insert("xl/pivotCache/_rels/pivotCacheDefinition3.xml.rels".into(), missing_cache_rels.as_bytes().to_vec());
    parts.insert("xl/pivotCache/pivotCacheRecords3.xml".into(), missing_records_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/pivotTable3.xml".into(), missing_table_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/_rels/pivotTable3.xml.rels".into(), missing_table_rels.as_bytes().to_vec());

    // Wire into workbook.xml, workbook.xml.rels, sheet2.xml.rels, and [Content_Types].xml.
    let wb_xml = String::from_utf8(parts["xl/workbook.xml"].clone())
        .unwrap()
        .replace("</pivotCaches>", r#"<pivotCache cacheId="99" r:id="rId99"/><pivotCache cacheId="100" r:id="rId100"/></pivotCaches>"#);
    parts.insert("xl/workbook.xml".into(), wb_xml.into_bytes());
    let wb_rels = String::from_utf8(parts["xl/_rels/workbook.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition2.xml"/><Relationship Id="rId100" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition3.xml"/></Relationships>"#,
    );
    parts.insert("xl/_rels/workbook.xml.rels".into(), wb_rels.into_bytes());
    let s2_rels = String::from_utf8(parts["xl/worksheets/_rels/sheet2.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable2.xml"/><Relationship Id="rId100" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable3.xml"/></Relationships>"#,
    );
    parts.insert("xl/worksheets/_rels/sheet2.xml.rels".into(), s2_rels.into_bytes());
    let ct_xml = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap().replace(
        "</Types>",
        concat!(
            r#"<Override PartName="/xl/pivotTables/pivotTable2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheDefinition2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheRecords2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml"/>"#,
            r#"<Override PartName="/xl/pivotTables/pivotTable3.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheDefinition3.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheRecords3.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml"/>"#,
            "</Types>",
        ),
    );
    parts.insert("[Content_Types].xml".into(), ct_xml.into_bytes());

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }

    // Round-trip twice to verify preservation is stable across repeated open/save cycles.
    let mut bytes = buf.into_inner();
    for pass in 0..2 {
        let (read_wb, _) = read_xlsx(&bytes).unwrap();
        assert_eq!(read_wb.sheet(1).unwrap().pivots.len(), 2, "pass {pass}: modelled + unresolved local pivots must be read");
        bytes = write_xlsx(&read_wb).unwrap();
        let saved = unzip(&bytes);
        assert_relationship_targets_exist(&saved);
        let ids = assert_workbook_cache_relationships(&saved);
        assert_eq!(ids.len(), 3, "pass {pass}: all 3 pivot caches must be registered");
        let table_parts: Vec<String> = saved.keys().filter(|k| k.starts_with("xl/pivotTables/") && k.ends_with(".xml")).cloned().collect();
        assert_eq!(table_parts.len(), 3, "pass {pass}: all 3 pivot tables must be written: {table_parts:?}");
        for table_part in &table_parts {
            let table = xml::parse(saved.get(table_part).unwrap()).unwrap();
            assert!(ids.contains(table.attr("cacheId").unwrap()), "pass {pass}: {table_part} cacheId missing");
            let rels_path = table_part.replace("xl/pivotTables/", "xl/pivotTables/_rels/") + ".rels";
            let table_rels = xml::parse(saved.get(&rels_path).unwrap()).unwrap();
            let cache_path = crate::package::resolve("xl/pivotTables", table_rels.kids("Relationship").next().unwrap().attr("Target").unwrap());
            let cache = xml::parse(saved.get(&cache_path).unwrap()).unwrap();
            assert_pivot_table_fields_match_cache(&table, &cache);
        }
        assert_sheet_pivot_relationships(&saved);

        let cache_parts: Vec<(&String, String)> = saved
            .iter()
            .filter(|(k, _)| k.starts_with("xl/pivotCache/") && k.ends_with(".xml") && !k.contains("Records"))
            .map(|(k, v)| (k, String::from_utf8(v.clone()).unwrap()))
            .collect();
        let (ext_cache_part, _) = cache_parts
            .iter()
            .find(|(_, xml)| xml.contains(r#"<worksheetSource ref="A1:C10" sheet="Ext" r:id="rId2"/>"#))
            .unwrap_or_else(|| panic!("pass {pass}: external workbook cache missing: {cache_parts:?}"));
        let ext_rels_part = ext_cache_part.replace("xl/pivotCache/", "xl/pivotCache/_rels/") + ".rels";
        let ext_rels = String::from_utf8(saved[&ext_rels_part].clone()).unwrap();
        assert!(ext_rels.contains("externalLinkPath") && ext_rels.contains("BookExt.xlsx"), "pass {pass}: {ext_rels}");
        assert!(
            cache_parts.iter().any(|(_, xml)| xml.contains(r#"<worksheetSource name="missing_table"/>"#)),
            "pass {pass}: unresolved worksheetSource cache missing: {cache_parts:?}"
        );
    }

    let (mut repaired, _) = read_xlsx(&bytes).unwrap();
    let pivot = repaired.sheet_mut(1).unwrap().pivots.iter_mut().find(|p| p.name == "MissingNamePivot").unwrap();
    pivot.source = "Data!$A$1:$B$9".into();
    let parts = unzip(&write_xlsx(&repaired).unwrap());
    assert!(
        parts.iter().any(|(name, part)| {
            name.starts_with("xl/pivotTables/pivotTable") && xml::parse(part).is_ok_and(|table| table.attr("name") == Some("MissingNamePivot"))
        }),
        "the repaired pivot must retain its name, not collide with its old snapshot"
    );
}

#[test]
fn slicer_cache_names_preserve_imported_markers_and_respect_tables() -> Result<(), Box<dyn std::error::Error>> {
    let original = write_xlsx(&slicer_workbook()).unwrap();
    let mut parts = unzip(&original);
    for part in ["xl/workbook.xml", "xl/slicerCaches/slicerCache1.xml", "xl/slicers/slicer1.xml"] {
        let bytes = parts.get_mut(part).unwrap();
        let xml = std::str::from_utf8(bytes).unwrap().replace("Slicer_Product", "Slicer_Custom");
        *bytes = xml.replace("name=\"Slicer_Custom\">#N/A", "name=\"Slicer_Custom\" hidden=\"1\" comment=\"Imported marker\">#N/A").into_bytes();
    }
    let refs: Vec<_> = parts.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    let (mut wb, _) = read_xlsx(&super::make_zip(&refs)).unwrap();
    let marker = wb.names.iter().find(|n| n.name == "Slicer_Custom").unwrap().clone();
    let saved = write_xlsx(&wb).unwrap();
    let parts = unzip(&saved);
    let cache = std::str::from_utf8(&parts["xl/slicerCaches/slicerCache1.xml"]).unwrap();
    assert!(cache.contains("name=\"Slicer_Custom\""), "{cache}");
    let (back, _) = read_xlsx(&saved).unwrap();
    assert_eq!(back.names.iter().filter(|n| n.name == marker.name).collect::<Vec<_>>(), [&marker]);
    assert!(!back.names.iter().any(|n| n.name == "Slicer_Product"));

    let mut replaced = wb.clone();
    let replacement = replaced.names.iter_mut().find(|n| n.name == marker.name).unwrap();
    replacement.uid = Default::default();
    let saved = write_xlsx(&replaced).unwrap();
    let parts = unzip(&saved);
    let cache = std::str::from_utf8(&parts["xl/slicerCaches/slicerCache1.xml"]).unwrap();
    assert!(cache.contains("name=\"Slicer_Product\""), "{cache}");
    assert!(read_xlsx(&saved).unwrap().0.names.contains(&marker));

    let mut missing_target = wb.clone();
    missing_target.sheet_mut(1).unwrap().pivots.retain(|p| p.name != "Sales by Region");
    let saved = write_xlsx(&missing_target).unwrap();
    assert!(!unzip(&saved).keys().any(|name| name.starts_with("xl/slicerCaches/")));
    assert!(read_xlsx(&saved).unwrap().0.names.contains(&marker));

    let mut table = wb.sheet(0).unwrap().tables[0].clone();
    table.name.clone_from(&marker.name);
    table.id += 1;
    table.uid = Default::default();
    table.range = rr("H1:I2");
    table.columns.truncate(2);
    wb.sheet_mut(0).unwrap().tables.push(table);
    wb.sheet_mut(0).ok_or("missing source sheet")?.set_cell(at("H5"), Cell::formula(Formula::new("SUM(Slicer_Custom[Product])")));
    let saved = write_xlsx(&wb)?;
    let parts = unzip(&saved);
    let cache = std::str::from_utf8(&parts["xl/slicerCaches/slicerCache1.xml"])?;
    assert!(cache.contains("name=\"Slicer_Custom\""), "{cache}");
    let (back, _) = read_xlsx(&saved)?;
    assert!(back.names.contains(&marker));
    let sheet = back.sheet(0).ok_or("missing reopened source sheet")?;
    let (index, table) = sheet.tables.iter().enumerate().find(|(_, t)| t.range == rr("H1:I2")).ok_or("missing repaired table")?;
    assert!(!table.name.eq_ignore_ascii_case(&marker.name));
    assert_eq!(back.table(&table.name), Some((0, index)));
    let formula = sheet.cell(at("H5")).and_then(|c| c.formula.as_ref()).ok_or("missing repaired formula")?;
    assert_eq!(formula.text(), format!("SUM({}[Product])", table.name));
    assert_eq!(back.sheet(1).ok_or("missing reopened slicer sheet")?.slicers.len(), 1);
    Ok(())
}

/// A sheet-scoped name spelled like an imported cache's marker is a separate definition: the
/// cache keeps its name and marker, and both names are written once.
#[test]
fn an_imported_cache_keeps_its_marker_beside_a_sheet_scoped_namesake() {
    let first = write_xlsx(&slicer_workbook()).unwrap();
    let (mut wb, _) = read_xlsx(&first).unwrap();
    let local = DefinedName {
        name: "Slicer_Product".into(),
        scope: Some(0),
        formula: "42".into(),
        comment: "Local".into(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    };
    wb.names.push(local.clone());
    let saved = write_xlsx(&wb).unwrap();
    let cache = String::from_utf8(unzip(&saved)["xl/slicerCaches/slicerCache1.xml"].clone()).unwrap();
    assert!(cache.contains("name=\"Slicer_Product\""), "{cache}");
    let (back, _) = read_xlsx(&saved).unwrap();
    assert!(back.names.contains(&local));
    assert_eq!(back.names.iter().filter(|n| n.name.starts_with("Slicer_Product") && n.scope.is_none()).count(), 1, "{:?}", back.names);
    assert_eq!(back.sheet(1).unwrap().slicers[0].imported_cache.name, "Slicer_Product");
}

#[test]
fn preserved_external_pivot_reflects_rename_and_shifted_location_on_save() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let base = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&base);

    let ext_cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1" recordCount="1">
<cacheSource type="worksheet"><worksheetSource name="missing_table"/></cacheSource>
<cacheFields count="2"><cacheField name="Region"><sharedItems count="1"><s v="North"/></sharedItems></cacheField><cacheField name="Sales"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" minValue="10" maxValue="10"/></cacheField></cacheFields>
</pivotCacheDefinition>"#;
    // Include two pivotCacheRecords relationships (malformed input) to verify dedup prevents duplicate ZIP entries.
    let ext_cache_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords" Target="pivotCacheRecords2.xml"/>
<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords" Target="pivotCacheRecords2b.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="file:///C:/ext/BookExt.xlsx" TargetMode="External"/>
</Relationships>"#;
    let ext_records_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheRecords xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" count="1"><r><x v="0"/><n v="10"/></r></pivotCacheRecords>"#;
    let ext_table_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="ExtPivot" cacheId="99">
<location ref="A15:B17" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>
<pivotFields count="2"><pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField><pivotField dataField="1" showAll="0"/></pivotFields>
<rowFields count="1"><field x="0"/></rowFields>
<dataFields count="1"><dataField name="Sum of Sales" fld="1" baseField="0" baseItem="0"/></dataFields>
</pivotTableDefinition>"#;
    let ext_table_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="../pivotCache/pivotCacheDefinition2.xml"/>
</Relationships>"#;

    parts.insert("xl/pivotCache/pivotCacheDefinition2.xml".into(), ext_cache_xml.as_bytes().to_vec());
    parts.insert("xl/pivotCache/_rels/pivotCacheDefinition2.xml.rels".into(), ext_cache_rels.as_bytes().to_vec());
    parts.insert("xl/pivotCache/pivotCacheRecords2.xml".into(), ext_records_xml.as_bytes().to_vec());
    parts.insert("xl/pivotCache/pivotCacheRecords2b.xml".into(), ext_records_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/pivotTable2.xml".into(), ext_table_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/_rels/pivotTable2.xml.rels".into(), ext_table_rels.as_bytes().to_vec());

    let wb_xml = String::from_utf8(parts["xl/workbook.xml"].clone())
        .unwrap()
        .replace("</pivotCaches>", r#"<pivotCache cacheId="99" r:id="rId99"/></pivotCaches>"#);
    parts.insert("xl/workbook.xml".into(), wb_xml.into_bytes());
    let wb_rels = String::from_utf8(parts["xl/_rels/workbook.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition2.xml"/></Relationships>"#,
    );
    parts.insert("xl/_rels/workbook.xml.rels".into(), wb_rels.into_bytes());
    let s2_rels = String::from_utf8(parts["xl/worksheets/_rels/sheet2.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable2.xml"/></Relationships>"#,
    );
    parts.insert("xl/worksheets/_rels/sheet2.xml.rels".into(), s2_rels.into_bytes());
    let ct_xml = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap().replace(
        "</Types>",
        concat!(
            r#"<Override PartName="/xl/pivotTables/pivotTable2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheDefinition2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheRecords2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheRecords2b.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml"/>"#,
            "</Types>",
        ),
    );
    parts.insert("[Content_Types].xml".into(), ct_xml.into_bytes());

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }

    let (mut read_wb, _) = read_xlsx(buf.get_ref()).unwrap();
    let pt = read_wb.sheet_mut(1).unwrap().pivots.iter_mut().find(|p| p.name == "ExtPivot").expect("external pivot read");
    assert_eq!(pt.anchor, at("A15"));
    assert_eq!(pt.last_range, Some(rr("A15:B17")));

    // Simulate inserting 5 rows above the pivot and renaming it (including XML-special chars).
    pt.anchor = CellRef::new(pt.anchor.row + 5, pt.anchor.col);
    pt.last_range = pt.last_range.map(|r| RangeRef::new(CellRef::new(r.start.row + 5, r.start.col), CellRef::new(r.end.row + 5, r.end.col)));
    pt.name = r#"Sales & "Ext" Pivot"#.into();

    let saved_bytes = write_xlsx(&read_wb).unwrap();
    // Verify ZIP has no duplicate entry names (guards L3 pivotCacheRecords dedup).
    {
        let mut za = zip::ZipArchive::new(std::io::Cursor::new(&saved_bytes)).unwrap();
        let mut names = std::collections::HashSet::new();
        for i in 0..za.len() {
            let name = za.by_index(i).unwrap().name().unwrap().into_owned();
            assert!(names.insert(name.clone()), "duplicate ZIP entry emitted: {name}");
        }
    }

    let saved = unzip(&saved_bytes);
    assert_relationship_targets_exist(&saved);
    let wb_xml = xml::parse(saved.get("xl/workbook.xml").unwrap()).unwrap();
    let wb_rels = xml::parse(saved.get("xl/_rels/workbook.xml.rels").unwrap()).unwrap();
    let caches: Vec<&xml::El> = wb_xml.child("pivotCaches").unwrap().kids("pivotCache").collect();
    assert_eq!(caches.len(), 2);
    let mut ids = HashSet::new();
    for cache in &caches {
        assert!(ids.insert(cache.attr("cacheId").unwrap().to_string()));
        let rid = cache.attr("id").unwrap();
        let rel = wb_rels.kids("Relationship").find(|r| r.attr("Id") == Some(rid)).unwrap();
        assert!(rel.attr("Type").unwrap().ends_with("/pivotCacheDefinition"));
    }

    let table = xml::parse(saved.get("xl/pivotTables/pivotTable2.xml").unwrap()).unwrap();
    assert_eq!(table.attr("name"), Some(r#"Sales & "Ext" Pivot"#));
    assert_eq!(table.child("location").and_then(|l| l.attr("ref")), Some("A20:B22"));
    let cache_id = table.attr("cacheId").expect("cacheId present");
    assert!(ids.contains(cache_id), "cacheId {cache_id} not registered in workbook pivotCaches: {ids:?}");
    // Re-read to confirm the renamed and moved pivot round-trips cleanly.
    let (reloaded, _) = read_xlsx(&saved_bytes).unwrap();
    let pt2 = reloaded.sheet(1).unwrap().pivots.iter().find(|p| p.name == r#"Sales & "Ext" Pivot"#).expect("renamed external pivot reloaded");
    assert_eq!(pt2.anchor, at("A20"));
    assert_eq!(pt2.last_range, Some(rr("A20:B22")));
}

/// The "Trend" pivot of [`workbook`] with `values` as its value fields, written; returns the file
/// and its PivotTable and cache parts.
fn trend_with(values: impl FnOnce(&PivotValue) -> Vec<PivotValue>) -> (Vec<u8>, String, String) {
    let mut wb = workbook();
    let pivot = wb.sheet_mut(1).unwrap().pivots.iter_mut().find(|p| p.name == "Trend").unwrap();
    pivot.values = values(&pivot.values[0]);
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let (path, table) = parts
        .iter()
        .filter(|(path, _)| path.starts_with("xl/pivotTables/pivotTable"))
        .map(|(path, xml)| (path.clone(), String::from_utf8_lossy(xml).into_owned()))
        .find(|(_, xml)| xml.contains("name=\"Trend\""))
        .unwrap();
    let n = path.trim_start_matches("xl/pivotTables/pivotTable").trim_end_matches(".xml");
    let cache_part = format!("xl/pivotCache/pivotCacheDefinition{n}.xml");
    let rels = String::from_utf8_lossy(&parts[&format!("xl/pivotTables/_rels/pivotTable{n}.xml.rels")]).into_owned();
    assert!(rels.contains(&format!("../pivotCache/pivotCacheDefinition{n}.xml")), "{rels}");
    let cache = String::from_utf8_lossy(&parts[&cache_part]).into_owned();
    (bytes, table, cache)
}

fn trend_values(bytes: &[u8]) -> Vec<PivotValue> {
    let (back, report) = read_xlsx(bytes).unwrap();
    assert!(report.warnings.iter().all(|w| !w.to_lowercase().contains("pivot")), "{:?}", report.warnings);
    back.sheet(1).unwrap().pivots.iter().find(|p| p.name == "Trend").unwrap().values.clone()
}

const GC_DISTINCT: &str = "<ext uri=\"{80B1AD42-0C9F-45FF-B109-D57FB0F4F0B4}\" xmlns:gc=\"https://github.com/storytold/gridcraft/ns/pivot/2026\"><gc:summary func=\"distinctCount\"/></ext>";

#[test]
fn distinct_count_round_trips_through_a_gridcraft_extension() {
    // The file format's subtotal list has no distinct count: the field is written as Count, which
    // other readers use, with a GridCraft marker that brings Distinct Count back on open.
    let (bytes, table, cache) =
        trend_with(|v| vec![PivotValue { func: PivotFunc::DistinctCount, name: "Distinct Count of Sales".into(), ..v.clone() }]);
    assert!(table.contains("<dataField name=\"Distinct Count of Sales\" fld=\"4\" subtotal=\"count\""), "{table}");
    assert!(table.contains(&format!("<extLst>{GC_DISTINCT}</extLst></dataField>")), "{table}");
    // A refresh on open would recompute it as Count in Excel, over the values on the sheet.
    assert!(!cache.contains("refreshOnLoad"), "{cache}");
    let values = trend_values(&bytes);
    assert_eq!((values[0].func, values[0].name.as_str()), (PivotFunc::DistinctCount, "Distinct Count of Sales"));
}

#[test]
fn rank_and_distinct_count_write_one_extension_each() {
    let (bytes, table, _) = trend_with(|v| {
        vec![PivotValue { func: PivotFunc::DistinctCount, show_as: PivotShowAs::Rank, name: "Rank of Distinct Sales".into(), ..v.clone() }]
    });
    let rank = "<ext uri=\"{E15A36E0-9728-4e99-A89B-3F7291B0FE68}\" xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\"><x14:dataField pivotShowAs=\"rankDescending\"/></ext>";
    assert!(table.contains(&format!("<extLst>{rank}{GC_DISTINCT}</extLst></dataField>")), "{table}");
    let values = trend_values(&bytes);
    assert_eq!((values[0].func, values[0].show_as), (PivotFunc::DistinctCount, PivotShowAs::Rank));
}

#[test]
fn count_without_the_gridcraft_extension_reads_as_count() {
    // Plain `subtotal="count"`, as Excel writes it, stays Count; so does a stale marker on a field
    // whose function was changed to something else.
    let (bytes, table, cache) = trend_with(|v| vec![PivotValue { func: PivotFunc::Count, name: "Count of Sales".into(), ..v.clone() }]);
    assert!(!table.contains("extLst"), "{table}");
    assert!(cache.contains("refreshOnLoad=\"1\""), "{cache}");
    assert_eq!(trend_values(&bytes)[0].func, PivotFunc::Count);
    let marked = |subtotal: &str| {
        format!(
            r#"<pivotTableDefinition name="P" cacheId="1"><location ref="C1:D4"/><pivotFields><pivotField/><pivotField dataField="1"/></pivotFields><dataFields><dataField name="V" fld="1"{subtotal}><extLst>{GC_DISTINCT}</extLst></dataField></dataFields></pivotTableDefinition>"#
        )
    };
    let func = |table: &str| read_xlsx(&with_pivot(table, Some(GOOD_CACHE))).unwrap().0.sheet(0).unwrap().pivots[0].values[0].func;
    assert_eq!(func(&marked(" subtotal=\"count\"")), PivotFunc::DistinctCount);
    assert_eq!(func(&marked("")), PivotFunc::Sum);
    assert_eq!(func(&marked(" subtotal=\"max\"")), PivotFunc::Max);
}

#[test]
fn ooxml_row_col_items_build_getpivotdata_index_and_page_field_uses_pivot_item_order() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let raw = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&raw);

    // Patch pivotCacheDefinition1.xml to give field 0 (Region) sharedItems [East, West, North],
    // field 1 (Product) sharedItems [Apples, Pears], and field 2 (Type) sharedItems [Alpha, Beta].
    // Reorder field 2's `<pivotField><items>` so `item="1"` points to `x="0"` ("Alpha"), not
    // cache index 1 ("Beta"), and add `<rowItems>` + `<colItems>` matching a 2-row + grand report.
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:D4" sheet="Data"/></cacheSource>
  <cacheFields count="4">
    <cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>
    <cacheField name="Product" numFmtId="0"><sharedItems count="2"><s v="Apples"/><s v="Pears"/></sharedItems></cacheField>
    <cacheField name="Type" numFmtId="0"><sharedItems count="2"><s v="Alpha"/><s v="Beta"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;
    parts.insert("xl/pivotCache/pivotCacheDefinition1.xml".into(), cache_xml.as_bytes().to_vec());

    let pt_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A3:D7" firstHeaderRow="1" firstDataRow="2" firstDataCol="1" rowPageCount="1" colPageCount="1"/>
  <pivotFields count="4">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="1"/><item x="0"/><item t="default"/></items></pivotField>
    <pivotField axis="axisCol" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField axis="axisPage" showAll="0"><items count="3"><item x="1"/><item x="0"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3">
    <i><x v="0"/></i>
    <i><x v="1"/></i>
    <i t="grand"><x/></i>
  </rowItems>
  <colFields count="1"><field x="1"/></colFields>
  <colItems count="3">
    <i><x v="0"/></i>
    <i><x v="1"/></i>
    <i t="grand"><x/></i>
  </colItems>
  <pageFields count="1"><pageField fld="2" item="1" hier="-1"/></pageFields>
  <dataFields count="1"><dataField name="Sum of Sales" fld="3"/></dataFields>
</pivotTableDefinition>"#;
    parts.insert("xl/pivotTables/pivotTable1.xml".into(), pt_xml.as_bytes().to_vec());

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }
    let (back, _) = read_xlsx(buf.get_ref()).unwrap();
    let pt = &back.sheet(1).unwrap().pivots[0];

    // `pageField item="1"` must resolve via `<pivotField><items>`[1] (`x="0"`) -> "Alpha", not "Beta".
    let page = pt.filters.iter().find(|f| f.source_col == "Type").expect("page filter read");
    assert_eq!(page.selected.as_deref(), Some(&["Alpha".to_string()][..]));

    // `<rowItems>`/`<colItems>` must populate `data_index` directly on read, with `above = 2`
    // (`rowPageCount=1` + spacer) + `firstDataRow=2` => data starts at relative row 4, col 1.
    assert!(pt.data_index.cells().is_some());
    let west_apples = pt.data_index.find("Sales", &[("Region", "West", false), ("Product", "Apples", false)]).unwrap();
    assert_eq!((west_apples.row, west_apples.col), (4, 1));
    let east_pears = pt.data_index.find("Sum of Sales", &[("Region", "East", false), ("Product", "Pears", false)]).unwrap();
    assert_eq!((east_pears.row, east_pears.col), (5, 2));
    let grand = pt.data_index.find("Sales", &[]).unwrap();
    assert_eq!((grand.row, grand.col), (6, 3));
}

fn repack_pivot1(wb: &Workbook, cache_xml: &str, pt_xml: &str) -> Workbook {
    let raw = write_xlsx(wb).unwrap();
    let mut parts = unzip(&raw);
    parts.insert("xl/pivotCache/pivotCacheDefinition1.xml".into(), cache_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/pivotTable1.xml".into(), pt_xml.as_bytes().to_vec());
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }
    read_xlsx(buf.get_ref()).unwrap().0
}

#[test]
fn ooxml_bottom_subtotals_and_subtotals_off_skip_blank_item_headers() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:C4" sheet="Data"/></cacheSource>
  <cacheFields count="3">
    <cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>
    <cacheField name="Product" numFmtId="0"><sharedItems count="2"><s v="Apples"/><s v="Pears"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;

    // 1. Outline/compact layout with bottom subtotals (`subtotalTop="0"`):
    // row 0: blank East header, row 1: East/Apples, row 2: East/Pears, row 3: East Total, row 4: Grand Total.
    // `firstDataRow="1"`, `rowPageCount="0"` => relative rows are 1, 2, 3, 4, 5.
    let bottom_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B6" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="3">
    <pivotField axis="axisRow" subtotalTop="0" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="2"><field x="0"/><field x="1"/></rowFields>
  <rowItems count="5">
    <i><x v="0"/></i>
    <i r="1"><x v="0"/></i>
    <i r="1"><x v="1"/></i>
    <i t="default"><x v="0"/></i>
    <i t="grand"><x/></i>
  </rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="2"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, bottom_pt);
    let pt = &back.sheet(1).unwrap().pivots[0];
    // East subtotal MUST point to rel row 4 (the `<i t="default">` row), NOT rel row 1 (blank header)!
    let east_sub = pt.data_index.find("Sales", &[("Region", "East", false)]).expect("East subtotal indexed");
    assert_eq!((east_sub.row, east_sub.col), (4, 1));
    let east_apples = pt.data_index.find("Sales", &[("Region", "East", false), ("Product", "Apples", false)]).unwrap();
    assert_eq!((east_apples.row, east_apples.col), (2, 1));
    let grand = pt.data_index.find("Sales", &[]).unwrap();
    assert_eq!((grand.row, grand.col), (5, 1));

    // 2. Outline/compact layout with subtotals OFF (`defaultSubtotal="0"`):
    // row 0: blank East header, row 1: East/Apples, row 2: East/Pears, row 3: Grand Total.
    let no_sub_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="3">
    <pivotField axis="axisRow" defaultSubtotal="0" showAll="0"><items count="2"><item x="0"/><item x="1"/></items></pivotField>
    <pivotField axis="axisRow" showAll="0"><items count="2"><item x="0"/><item x="1"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="2"><field x="0"/><field x="1"/></rowFields>
  <rowItems count="4">
    <i><x v="0"/></i>
    <i r="1"><x v="0"/></i>
    <i r="1"><x v="1"/></i>
    <i t="grand"><x/></i>
  </rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="2"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, no_sub_pt);
    let pt = &back.sheet(1).unwrap().pivots[0];
    // Subtotals are OFF, so Region=East MUST NOT resolve to the blank header row (returns #REF!).
    assert!(pt.data_index.find("Sales", &[("Region", "East", false)]).is_none());
    let east_pears = pt.data_index.find("Sales", &[("Region", "East", false), ("Product", "Pears", false)]).unwrap();
    assert_eq!((east_pears.row, east_pears.col), (3, 1));

    // 3. Top subtotals ON (default `subtotalTop="1"`, `defaultSubtotal="1"`):
    // row 0 holds the top subtotal for East, so Region=East MUST resolve to rel row 1.
    let top_sub_pt = bottom_pt.replace(r#"subtotalTop="0""#, "");
    let back = repack_pivot1(&wb, cache_xml, &top_sub_pt.replace("<i t=\"default\"><x v=\"0\"/></i>", ""));
    let pt = &back.sheet(1).unwrap().pivots[0];
    let east_top = pt.data_index.find("Sales", &[("Region", "East", false)]).expect("top subtotal indexed");
    assert_eq!((east_top.row, east_top.col), (1, 1));
}

#[test]
fn ooxml_values_on_rows_skips_blank_item_header_row() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:C4" sheet="Data"/></cacheSource>
  <cacheFields count="3">
    <cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
    <cacheField name="Units" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;
    // Σ Values (`-2`) on rows with 2 data fields (`Sum of Sales`, `Sum of Units`):
    // row 0 (rel 1): blank East header `<i><x v="0"/></i>` (no @i)
    // row 1 (rel 2): East / Sum of Sales `<i r="1"><x/></i>`
    // row 2 (rel 3): East / Sum of Units `<i r="1" i="1"><x v="1"/></i>`
    // row 3 (rel 4): Grand Total Sum of Sales
    // row 4 (rel 5): Grand Total Sum of Units
    let pt_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataOnRows="1" dataCaption="Values">
  <location ref="A1:B6" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="3">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="2"><field x="0"/><field x="-2"/></rowFields>
  <rowItems count="5">
    <i><x v="0"/></i>
    <i r="1"><x/></i>
    <i r="1" i="1"><x v="1"/></i>
    <i t="grand"><x/></i>
    <i t="grand" i="1"><x/></i>
  </rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="2">
    <dataField name="Sum of Sales" fld="1"/>
    <dataField name="Sum of Units" fld="2"/>
  </dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, pt_xml);
    let pt = &back.sheet(1).unwrap().pivots[0];
    let east_sales = pt.data_index.find("Sum of Sales", &[("Region", "East", false)]).expect("Sales row indexed");
    assert_eq!((east_sales.row, east_sales.col), (2, 1), "must hit Sales row (2), not blank header (1)");
    let east_units = pt.data_index.find("Sum of Units", &[("Region", "East", false)]).expect("Units row indexed");
    assert_eq!((east_units.row, east_units.col), (3, 1));
    assert_eq!(pt.data_index.find("Sum of Sales", &[]).unwrap().row, 4);
    assert_eq!(pt.data_index.find("Sum of Units", &[]).unwrap().row, 5);
}

#[test]
fn ooxml_renamed_axis_field_uses_source_col_and_malformed_items_bail_out() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:B4" sheet="Data"/></cacheSource>
  <cacheFields count="2">
    <cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;

    // M1: `<pivotField name="Area">` on cache field `"Region"` must store `"Region"` in `PivotItemRef.field`.
    let renamed_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField name="Area" axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1"/></i><i t="grand"><x/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, renamed_pt);
    let pt = &back.sheet(1).unwrap().pivots[0];
    assert_eq!(pt.rows[0].source_col, "Region");
    assert_eq!(pt.rows[0].caption.as_deref(), Some("Area"));
    let east = pt.data_index.find("Sales", &[("Region", "East", false)]).expect("source name resolves");
    assert_eq!((east.row, east.col), (1, 1));

    // M2: axis `<pivotField>` without `<items>` must return `None` from `build_ooxml_data_index`
    // instead of pushing truncated keys that claim the Grand Total!
    let missing_items_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"/>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1"/></i><i t="grand"><x/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, missing_items_pt);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "missing <items> must bail out cleanly");

    // L6: invalid/negative `@r` or `@v` must bail out cleanly rather than defaulting to 0.
    let bad_attr_pt = renamed_pt.replace("<i><x v=\"0\"/></i>", "<i r=\"-1\"><x v=\"0\"/></i>");
    let back = repack_pivot1(&wb, cache_xml, &bad_attr_pt);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "negative @r must bail out");

    // L1: a skipped `<dataField>` (OOB `fld="99"`) must NOT fall back to `pt_values[0]`.
    let skipped_df_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:C4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1"/></i><i t="grand"><x/></i></rowItems>
  <colFields count="1"><field x="-2"/></colFields>
  <colItems count="2"><i><x v="0"/></i><i i="1"><x v="1"/></i></colItems>
  <dataFields count="2">
    <dataField name="Broken" fld="99"/>
    <dataField name="Sum of Sales" fld="1"/>
  </dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, skipped_df_pt);
    let pt = &back.sheet(1).unwrap().pivots[0];
    let east = pt.data_index.find("Sum of Sales", &[("Region", "East", false)]).expect("valid dataField indexed");
    assert_eq!((east.row, east.col), (1, 2), "skipped dataField 0 must not claim col 1");
}

#[test]
fn ooxml_hostile_axis_bounds_and_iteration_cap_bail_out() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:B4" sheet="Data"/></cacheSource>
  <cacheFields count="2">
    <cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;

    // 1. Multiple `-2` (Values) fields on one axis (both 2 and 200 entries) must bail out cleanly.
    for dup_values in [2usize, 200] {
        let fields: String = (0..dup_values).map(|_| r#"<field x="-2"/>"#).collect();
        let xs: String = (0..dup_values).map(|_| r#"<x v="0"/>"#).collect();
        let pt_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="2"><item x="0"/><item x="1"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="{dup_values}">{fields}</rowFields>
  <rowItems count="1"><i>{xs}</i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#
        );
        let back = repack_pivot1(&wb, cache_xml, &pt_xml);
        assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "{dup_values} Values (-2) fields on one axis must bail out");
    }

    // 2. Axis deeper than MAX_AXIS_FIELDS (33 single-axis, or 17 row + 16 col = 33 combined) must bail out cleanly.
    let deep_cache_fields: String =
        (0..34).map(|i| format!(r#"<cacheField name="F{i}" numFmtId="0"><sharedItems count="1"><s v="A"/></sharedItems></cacheField>"#)).collect();
    let deep_cache_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="1">
  <cacheSource type="worksheet"><worksheetSource ref="A1:AH2" sheet="Data"/></cacheSource>
  <cacheFields count="34">{deep_cache_fields}</cacheFields>
</pivotCacheDefinition>"#
    );
    let deep_pfs: String = (0..33)
        .map(|_| r#"<pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#)
        .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#))
        .collect();
    let deep_row_fields: String = (0..33).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let deep_xs: String = (0..33).map(|_| r#"<x v="0"/>"#).collect();
    let deep_pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="34">{deep_pfs}</pivotFields>
  <rowFields count="33">{deep_row_fields}</rowFields>
  <rowItems count="1"><i>{deep_xs}</i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of F33" fld="33"/></dataFields>
</pivotTableDefinition>"#
    );
    let back = repack_pivot1(&wb, &deep_cache_xml, &deep_pt_xml);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "33-deep single axis must bail out");

    let split_pfs: String = (0..17)
        .map(|_| r#"<pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#)
        .chain((0..16).map(|_| r#"<pivotField axis="axisCol" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#))
        .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#))
        .collect();
    let split_rows: String = (0..17).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let split_cols: String = (17..33).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let split_rxs: String = (0..17).map(|_| r#"<x v="0"/>"#).collect();
    let split_cxs: String = (0..16).map(|_| r#"<x v="0"/>"#).collect();
    let split_pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="34">{split_pfs}</pivotFields>
  <rowFields count="17">{split_rows}</rowFields>
  <rowItems count="1"><i>{split_rxs}</i></rowItems>
  <colFields count="16">{split_cols}</colFields>
  <colItems count="1"><i>{split_cxs}</i></colItems>
  <dataFields count="1"><dataField name="Sum of F33" fld="33"/></dataFields>
</pivotTableDefinition>"#
    );
    let back = repack_pivot1(&wb, &deep_cache_xml, &split_pt_xml);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "17 row + 16 col = 33 combined axis fields must bail out");
    // 3. Large duplicate + skipped row * col product (> 1_000_000 iterations) must bail out cleanly.
    let dup_rows: String = (0..1005).map(|_| r#"<i t="grand"><x/></i>"#).collect();
    let dup_and_blank_cols: String = (0..1005).map(|i| if i % 2 == 0 { r#"<i t="grand"><x/></i>"# } else { r#"<i t="blank"/>"# }).collect();
    let huge_product_pt = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:AMQ1050" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="2"><item x="0"/><item x="1"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="1005">{dup_rows}</rowItems>
  <colItems count="1005">{dup_and_blank_cols}</colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#
    );
    let back = repack_pivot1(&wb, cache_xml, &huge_product_pt);
    assert!(
        back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(),
        "row * col iteration cap must bail out even with duplicate keys and blank cols"
    );
}

#[test]
fn ooxml_missing_axis_items_with_non_empty_axis_fields_bails_out() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:B4" sheet="Data"/></cacheSource>
  <cacheFields count="2">
    <cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;

    // Non-empty `<rowFields>` with absent `<rowItems>` must return `None` instead of synthesizing an empty row entry.
    let missing_row_items = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="2"><item x="0"/><item x="1"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, missing_row_items);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "missing <rowItems> with <rowFields> must bail out");

    // Symmetric check: non-empty `<colFields>` with absent `<colItems>` must also return `None`.
    let missing_col_items = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:C3" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisCol" showAll="0"><items count="2"><item x="0"/><item x="1"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowItems count="1"><i><x/></i></rowItems>
  <colFields count="1"><field x="0"/></colFields>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, missing_col_items);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "missing <colItems> with <colFields> must bail out");
}

#[test]
fn ooxml_range_pr_group_is_not_stripped_as_manual_parent() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:B4" sheet="Data"/></cacheSource>
  <cacheFields count="2">
    <cacheField name="Amount" numFmtId="0">
      <sharedItems containsNumber="1" count="2"><n v="5"/><n v="15"/></sharedItems>
      <fieldGroup base="0">
        <rangePr startNum="0" endNum="20" groupInterval="10"/>
        <groupItems count="2"><s v="0-10"/><s v="10-20"/></groupItems>
      </fieldGroup>
    </cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;
    let pt_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" colGrandTotals="0" rowGrandTotals="0" dataCaption="Values">
  <location ref="A1:B3" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="2"><item x="0"/><item x="1"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="2"><i><x v="0"/></i><i><x v="1"/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, pt_xml);
    let pt = &back.sheet(1).unwrap().pivots[0];
    assert!(pt.data_index.find("Sum of Sales", &[]).is_none(), "rangePr field must not be stripped into a fake Grand Total");
    let bucket0 = pt.data_index.find("Sum of Sales", &[("Amount", "0-10", false)]).expect("first bucket indexed");
    assert_eq!((bucket0.row, bucket0.col), (1, 1));
}

#[test]
fn ooxml_hostile_long_strings_byte_budget_bails_out() {
    // 32 axis fields (16 row + 16 col) with 64 KiB field names and 64 KiB `<s v>` item strings
    // across 1,000 × 1,000 axis items: without `MAX_TABLE_WORK_BYTES` (128 MiB),
    // `MAX_RETAINED_INDEX_BYTES` (64 MiB), and `MAX_WORKBOOK_WORK_BYTES` (2 GiB), this would try
    // to allocate terabytes; with the work/retained budgets it bails out cleanly and rapidly.
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let long_name = "F".repeat(64 * 1024);
    let long_val = "V".repeat(64 * 1024);
    let cache_fields: String = (0..32)
        .map(|i| {
            format!(r#"<cacheField name="{i}_{long_name}" numFmtId="0"><sharedItems count="1"><s v="{i}_{long_val}"/></sharedItems></cacheField>"#)
        })
        .chain(std::iter::once(r#"<cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>"#.to_string()))
        .collect();
    let cache_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="1">
  <cacheSource type="worksheet"><worksheetSource ref="A1:AG2" sheet="Data"/></cacheSource>
  <cacheFields count="33">{cache_fields}</cacheFields>
</pivotCacheDefinition>"#
    );
    let pfs: String = (0..16)
        .map(|_| r#"<pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#)
        .chain((0..16).map(|_| r#"<pivotField axis="axisCol" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#))
        .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#))
        .collect();
    let row_fields: String = (0..16).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let col_fields: String = (16..32).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let xs16: String = (0..16).map(|_| r#"<x v="0"/>"#).collect();
    let one_i = format!("<i>{xs16}</i>");
    let row_items = one_i.repeat(1000);
    let col_items = one_i.repeat(1000);
    let pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:AMQ1050" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="33">{pfs}</pivotFields>
  <rowFields count="16">{row_fields}</rowFields>
  <rowItems count="1000">{row_items}</rowItems>
  <colFields count="16">{col_fields}</colFields>
  <colItems count="1000">{col_items}</colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="32"/></dataFields>
</pivotTableDefinition>"#
    );
    let back = repack_pivot1(&wb, &cache_xml, &pt_xml);
    assert!(
        back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(),
        "hostile 64 KiB names/items across 1000x1000 grid must bail out under MAX_TABLE_WORK_BYTES"
    );
}

#[test]
fn ooxml_numfmt_formats_date_and_number_item_labels_and_keeps_raw_serial() {
    let fmt_opts = crate::ReadOptions {
        format_value: Some(|v, code, sys| gridcraft_numfmt::format_value(v, &gridcraft_numfmt::NumberFormat::parse(code), sys).text),
        ..Default::default()
    };
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let raw = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&raw);

    // Add custom numFmtId="164" (`yyyy-mm-dd`) in styles.xml to test custom `<numFmts>` override on `<pivotField>`.
    let styles_xml = String::from_utf8(parts["xl/styles.xml"].clone()).unwrap();
    let patched_styles = if styles_xml.contains("<numFmts") {
        styles_xml.replacen("</numFmts>", r#"<numFmt numFmtId="164" formatCode="yyyy-mm-dd"/></numFmts>"#, 1)
    } else {
        styles_xml.replacen("<fonts", r#"<numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy-mm-dd"/></numFmts><fonts"#, 1)
    };
    parts.insert("xl/styles.xml".into(), patched_styles.into_bytes());

    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="1">
  <cacheSource type="worksheet"><worksheetSource ref="A1:E2" sheet="Data"/></cacheSource>
  <cacheFields count="5">
    <cacheField name="Day" numFmtId="14"><sharedItems containsDate="1" count="1"><d v="2023-03-15T00:00:00"/></sharedItems></cacheField>
    <cacheField name="Amount" numFmtId="3"><sharedItems containsNumber="1" count="1"><n v="1000"/></sharedItems></cacheField>
    <cacheField name="Rate" numFmtId="9"><sharedItems containsNumber="1" count="1"><n v="0.05"/></sharedItems></cacheField>
    <cacheField name="CustomDay" numFmtId="14"><sharedItems containsDate="1" count="1"><d v="2023-03-15T00:00:00"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;
    let pt_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:E4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="5">
    <pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>
    <pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>
    <pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>
    <pivotField axis="axisRow" numFmtId="164" showAll="0"><items count="1"><item x="0"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="4"><field x="0"/><field x="1"/><field x="2"/><field x="3"/></rowFields>
  <rowItems count="1"><i><x v="0"/><x v="0"/><x v="0"/><x v="0"/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="4"/></dataFields>
</pivotTableDefinition>"#;
    parts.insert("xl/pivotCache/pivotCacheDefinition1.xml".into(), cache_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/pivotTable1.xml".into(), pt_xml.as_bytes().to_vec());

    let zip_parts = |parts: &HashMap<String, Vec<u8>>| -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
        buf.into_inner()
    };

    // 1900 date system: serial for 2023-03-15 is 45000.
    let (back_1900, _) = crate::read_xlsx_with(&zip_parts(&parts), fmt_opts).unwrap();
    let pt_1900 = &back_1900.sheet(1).unwrap().pivots[0];
    let cell = pt_1900
        .data_index
        .find("Sales", &[("Day", "3/15/2023", false), ("Amount", "1,000", false), ("Rate", "5%", false), ("CustomDay", "2023-03-15", false)])
        .expect("displayed date/number labels indexed");
    assert_eq!(cell.items[0].value, Value::Number(45000.0));
    assert_eq!(cell.items[1].value, Value::Number(1000.0));
    assert_eq!(cell.items[2].value, Value::Number(0.05));
    assert_eq!(cell.items[3].value, Value::Number(45000.0));

    // 1904 date system (`date1904="1"`): serial for 2023-03-15 is 43538, still formats as "3/15/2023".
    let wb_xml = String::from_utf8(parts["xl/workbook.xml"].clone()).unwrap();
    let wb_1904 = if wb_xml.contains("<workbookPr") {
        wb_xml.replacen("<workbookPr", r#"<workbookPr date1904="1""#, 1)
    } else {
        wb_xml.replacen("<sheets", r#"<workbookPr date1904="1"/><sheets"#, 1)
    };
    parts.insert("xl/workbook.xml".into(), wb_1904.into_bytes());
    let (back_1904, _) = crate::read_xlsx_with(&zip_parts(&parts), fmt_opts).unwrap();
    let pt_1904 = &back_1904.sheet(1).unwrap().pivots[0];
    let cell_1904 = pt_1904
        .data_index
        .find("Sales", &[("Day", "3/15/2023", false), ("Amount", "1,000", false), ("Rate", "5%", false), ("CustomDay", "2023-03-15", false)])
        .expect("date1904 displayed labels indexed");
    assert_eq!(cell_1904.items[0].value, Value::Number(43538.0));
    assert_eq!(cell_1904.items[3].value, Value::Number(43538.0));
}

#[test]
fn ooxml_hostile_short_string_struct_budget_and_rel_target_dedup() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);

    let row_items_shared: String = (0..200).map(|i| format!(r#"<s v="r{i}"/>"#)).collect();
    let col_items_shared: String = (0..200).map(|i| format!(r#"<s v="c{i}"/>"#)).collect();
    let cache_fields: String = (0..32)
        .map(|i| match i {
            0 => format!(r#"<cacheField name="f0" numFmtId="0"><sharedItems count="200">{row_items_shared}</sharedItems></cacheField>"#),
            16 => format!(r#"<cacheField name="f16" numFmtId="0"><sharedItems count="200">{col_items_shared}</sharedItems></cacheField>"#),
            _ => format!(r#"<cacheField name="f{i}" numFmtId="0"><sharedItems count="1"><s v="x"/></sharedItems></cacheField>"#),
        })
        .chain(std::iter::once(r#"<cacheField name="S" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>"#.to_string()))
        .collect();
    let cache_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="1">
  <cacheSource type="worksheet"><worksheetSource ref="A1:AG2" sheet="Data"/></cacheSource>
  <cacheFields count="33">{cache_fields}</cacheFields>
</pivotCacheDefinition>"#
    );
    let pf_items_200: String = (0..200).map(|i| format!(r#"<item x="{i}"/>"#)).collect();
    let pfs: String = (0..16)
        .map(|i| {
            if i == 0 {
                format!(r#"<pivotField axis="axisRow" showAll="0"><items count="200">{pf_items_200}</items></pivotField>"#)
            } else {
                r#"<pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#.to_string()
            }
        })
        .chain((16..32).map(|i| {
            if i == 16 {
                format!(r#"<pivotField axis="axisCol" showAll="0"><items count="200">{pf_items_200}</items></pivotField>"#)
            } else {
                r#"<pivotField axis="axisCol" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#.to_string()
            }
        }))
        .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#.to_string()))
        .collect();
    let row_fields: String = (0..16).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let col_fields: String = (16..32).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let tail15: String = (0..15).map(|_| r#"<x v="0"/>"#).collect();
    let distinct_is = |n: usize| -> String { (0..n).map(|i| format!(r#"<i><x v="{i}"/>{tail15}</i>"#)).collect() };

    // 1. Short-string 16x16 grid (200x200 = 40,000 distinct cells): string+key bytes stay ~16 MiB,
    //    but charging `size_of::<PivotItemRef>()` + `size_of::<PivotDataCell>()` (~95.5 MiB retained)
    //    trips the 64 MiB retained cap and emits a warning.
    let dense_pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="DensePivot" cacheId="1" dataCaption="Values">
  <location ref="A1:HV250" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="33">{pfs}</pivotFields>
  <rowFields count="16">{row_fields}</rowFields>
  <rowItems count="200">{}</rowItems>
  <colFields count="16">{col_fields}</colFields>
  <colItems count="200">{}</colItems>
  <dataFields count="1"><dataField name="S" fld="32"/></dataFields>
</pivotTableDefinition>"#,
        distinct_is(200),
        distinct_is(200)
    );
    let raw = write_xlsx(&wb).unwrap();
    let mut dense_parts = unzip(&raw);
    dense_parts.insert("xl/pivotCache/pivotCacheDefinition1.xml".into(), cache_xml.as_bytes().to_vec());
    dense_parts.insert("xl/pivotTables/pivotTable1.xml".into(), dense_pt_xml.into_bytes());
    let zip_parts = |parts: &HashMap<String, Vec<u8>>| -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
        buf.into_inner()
    };
    let (back, report) = read_xlsx(&zip_parts(&dense_parts)).unwrap();
    assert!(
        back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(),
        "dense short-string 16x16 grid must bail out under struct-size + string MAX_RETAINED_INDEX_BYTES"
    );
    assert!(
        report.warnings.iter().any(|w| w.contains("DensePivot") && w.contains("retained budget")),
        "retained-budget bailout must emit a warning, got: {:?}",
        report.warnings
    );

    // 2. Duplicate pivotTable rels pointing at the same `pivotTable1.xml` part are deduplicated
    //    in `read_pivots` so the part is parsed and indexed only once.
    let medium_pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:AZ50" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="33">{pfs}</pivotFields>
  <rowFields count="16">{row_fields}</rowFields>
  <rowItems count="25">{}</rowItems>
  <colFields count="16">{col_fields}</colFields>
  <colItems count="25">{}</colItems>
  <dataFields count="1"><dataField name="S" fld="32"/></dataFields>
</pivotTableDefinition>"#,
        distinct_is(25),
        distinct_is(25)
    );
    let mut dup_parts = unzip(&raw);
    dup_parts.insert("xl/pivotCache/pivotCacheDefinition1.xml".into(), cache_xml.as_bytes().to_vec());
    dup_parts.insert("xl/pivotTables/pivotTable1.xml".into(), medium_pt_xml.into_bytes());
    let rels_key = dup_parts
        .iter()
        .find(|(k, v)| k.starts_with("xl/worksheets/_rels/") && String::from_utf8_lossy(v).contains("pivotTable1.xml"))
        .map(|(k, _)| k.clone())
        .expect("sheet rels referencing pivotTable1.xml");
    let rels_xml = String::from_utf8(dup_parts[&rels_key].clone()).unwrap();
    let extra_rels: String = (2..=30)
        .map(|k| {
            let target = if k % 2 == 0 { "/xl/pivotTables/pivotTable1.xml" } else { "../pivotTables/pivotTable1.xml" };
            format!(
                r#"<Relationship Id="rIdDup{k}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="{target}"/>"#
            )
        })
        .collect();
    dup_parts.insert(rels_key, rels_xml.replacen("</Relationships>", &format!("{extra_rels}</Relationships>"), 1).into_bytes());
    let (dedup_wb, dedup_report) = read_xlsx(&zip_parts(&dup_parts)).unwrap();
    let pivots = &dedup_wb.sheet(1).unwrap().pivots;
    assert_eq!(pivots.len(), 1, "duplicate rel.target entries must be deduplicated in read_pivots");
    assert!(pivots[0].data_index.cells().is_some(), "deduplicated pivot is indexed");
    assert!(dedup_report.warnings.is_empty(), "deduplicated pivot emits no warnings, got: {:?}", dedup_report.warnings);
}

struct OoxmlBudgetFixture {
    base_raw: Vec<u8>,
    cache_xml: String,
    pfs: String,
    row_fields: String,
    col_fields: String,
    tail15: String,
}

impl OoxmlBudgetFixture {
    fn new() -> Self {
        let mut wb = workbook();
        wb.sheet_mut(1).unwrap().pivots.truncate(1);
        let row_items_shared: String = (0..200).map(|i| format!(r#"<s v="r{i}"/>"#)).collect();
        let col_items_shared: String = (0..200).map(|i| format!(r#"<s v="c{i}"/>"#)).collect();
        let cache_fields: String = (0..32)
            .map(|i| match i {
                0 => format!(r#"<cacheField name="f0" numFmtId="0"><sharedItems count="200">{row_items_shared}</sharedItems></cacheField>"#),
                16 => format!(r#"<cacheField name="f16" numFmtId="0"><sharedItems count="200">{col_items_shared}</sharedItems></cacheField>"#),
                _ => format!(r#"<cacheField name="f{i}" numFmtId="0"><sharedItems count="1"><s v="x"/></sharedItems></cacheField>"#),
            })
            .chain(std::iter::once(r#"<cacheField name="S" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>"#.to_string()))
            .collect();
        let cache_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="1">
  <cacheSource type="worksheet"><worksheetSource ref="A1:AG2" sheet="Data"/></cacheSource>
  <cacheFields count="33">{cache_fields}</cacheFields>
</pivotCacheDefinition>"#
        );
        let pf_items_200: String = (0..200).map(|i| format!(r#"<item x="{i}"/>"#)).collect();
        let pfs: String = (0..16)
            .map(|i| {
                if i == 0 {
                    format!(r#"<pivotField axis="axisRow" showAll="0"><items count="200">{pf_items_200}</items></pivotField>"#)
                } else {
                    r#"<pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#.to_string()
                }
            })
            .chain((16..32).map(|i| {
                if i == 16 {
                    format!(r#"<pivotField axis="axisCol" showAll="0"><items count="200">{pf_items_200}</items></pivotField>"#)
                } else {
                    r#"<pivotField axis="axisCol" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#.to_string()
                }
            }))
            .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#.to_string()))
            .collect();
        let row_fields: String = (0..16).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
        let col_fields: String = (16..32).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
        let tail15: String = (0..15).map(|_| r#"<x v="0"/>"#).collect();
        let base_raw = write_xlsx(&wb).unwrap();
        Self { base_raw, cache_xml, pfs, row_fields, col_fields, tail15 }
    }

    fn distinct_is(&self, n: usize) -> String {
        (0..n).map(|i| format!(r#"<i><x v="{i}"/>{}</i>"#, self.tail15)).collect()
    }

    fn make_pt(&self, name: &str, n: usize, loc: &str, items_xml: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="{name}" cacheId="1" dataCaption="Values">
  <location ref="{loc}" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="33">{}</pivotFields>
  <rowFields count="16">{}</rowFields>
  <rowItems count="{n}">{items_xml}</rowItems>
  <colFields count="16">{}</colFields>
  <colItems count="{n}">{items_xml}</colItems>
  <dataFields count="1"><dataField name="S" fld="32"/></dataFields>
</pivotTableDefinition>"#,
            self.pfs, self.row_fields, self.col_fields
        )
    }

    fn build_multi(&self, tables: Vec<(String, String)>) -> Vec<u8> {
        let mut parts = unzip(&self.base_raw);
        parts.insert("xl/pivotCache/pivotCacheDefinition1.xml".into(), self.cache_xml.as_bytes().to_vec());
        let rels_key = parts
            .iter()
            .find(|(k, v)| k.starts_with("xl/worksheets/_rels/") && String::from_utf8_lossy(v).contains("pivotTable1.xml"))
            .map(|(k, _)| k.clone())
            .expect("sheet rels referencing pivotTable1.xml");
        let pt1_rels = parts["xl/pivotTables/_rels/pivotTable1.xml.rels"].clone();
        let mut extra_rels = String::new();
        for (idx, (_, xml)) in tables.into_iter().enumerate() {
            let n = idx + 1;
            parts.insert(format!("xl/pivotTables/pivotTable{n}.xml"), xml.into_bytes());
            if n > 1 {
                parts.insert(format!("xl/pivotTables/_rels/pivotTable{n}.xml.rels"), pt1_rels.clone());
                extra_rels.push_str(&format!(
                    r#"<Relationship Id="rIdPt{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable{n}.xml"/>"#
                ));
            }
        }
        let rels_xml = String::from_utf8(parts[&rels_key].clone()).unwrap();
        parts.insert(rels_key, rels_xml.replacen("</Relationships>", &format!("{extra_rels}</Relationships>"), 1).into_bytes());
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
        buf.into_inner()
    }
}

#[test]
fn ooxml_split_retained_and_work_budgets_rollback_failed_table_and_warn() {
    let fx = OoxmlBudgetFixture::new();

    // A. Four legitimate medium pivots (~1.5 MiB retained each), then one oversized pivot
    //    (200x200 distinct = ~95.5 MiB retained -> trips 64 MiB cap and rolls back retained),
    //    followed by two more legitimate medium pivots: all six legitimate pivots are indexed
    //    and only the oversized pivot emits a warning.
    let med_items = fx.distinct_is(25);
    let big_items = fx.distinct_is(200);
    let mut tables = Vec::new();
    for i in 1..=4 {
        let name = format!("MedBefore{i}");
        tables.push((name.clone(), fx.make_pt(&name, 25, "A1:AZ50", &med_items)));
    }
    tables.push(("OversizedPivot".into(), fx.make_pt("OversizedPivot", 200, "A1:HV250", &big_items)));
    for i in 1..=2 {
        let name = format!("MedAfter{i}");
        tables.push((name.clone(), fx.make_pt(&name, 25, "A1:AZ50", &med_items)));
    }
    let (wb_a, report_a) = read_xlsx(&fx.build_multi(tables)).unwrap();
    let pivots_a = &wb_a.sheet(1).unwrap().pivots;
    assert_eq!(pivots_a.len(), 7);
    for idx in [0, 1, 2, 3, 5, 6] {
        assert!(
            pivots_a[idx].data_index.cells().is_some(),
            "legitimate pivot {} ({}) must be indexed even after an oversized pivot failed",
            idx,
            pivots_a[idx].name
        );
    }
    assert!(pivots_a[4].data_index.cells().is_none(), "oversized pivot must bail out");
    assert_eq!(report_a.warnings.len(), 1, "only the oversized pivot should warn, got: {:?}", report_a.warnings);
    assert!(report_a.warnings[0].contains("OversizedPivot"), "warning should name OversizedPivot: {:?}", report_a.warnings);

    // B. Many distinct medium pivots exhausting the shared 64 MiB retained budget:
    //    46 tables x ~1.5 MiB retained (~69 MiB) -> early pivots indexed, last pivot bails out with warning.
    let many_tables: Vec<(String, String)> = (1..=46)
        .map(|i| {
            let name = format!("Med{i}");
            (name.clone(), fx.make_pt(&name, 25, "A1:AZ50", &med_items))
        })
        .collect();
    let (wb_b, report_b) = read_xlsx(&fx.build_multi(many_tables)).unwrap();
    let pivots_b = &wb_b.sheet(1).unwrap().pivots;
    assert_eq!(pivots_b.len(), 46);
    assert!(pivots_b[0].data_index.cells().is_some(), "early pivots fit in 64 MiB retained budget");
    assert!(pivots_b[45].data_index.cells().is_none(), "later distinct pivots must bail out past 64 MiB retained budget");
    assert!(
        report_b.warnings.iter().any(|w| w.contains("Med46") && w.contains("retained budget")),
        "over-budget pivot must emit warning, got: {:?}",
        report_b.warnings
    );

    // C. Duplicate-key work bombing (250x250 = 62,500 identical 32-field cells -> 1 retained cell,
    //    but ~170 MiB per-table work) still bails out under the 128 MiB per-table work budget with
    //    a warning, and because work bytes are per-table, later pivots (`MedAfter1`/`MedAfter2`)
    //    are unaffected.
    let dup_i = format!(r#"<i><x v="0"/>{}</i>"#, fx.tail15);
    let dup_items = dup_i.repeat(250);
    let work_bomb = vec![
        ("WorkBomb".into(), fx.make_pt("WorkBomb", 250, "A1:JZ300", &dup_items)),
        ("MedAfter1".into(), fx.make_pt("MedAfter1", 25, "A1:AZ50", &med_items)),
        ("MedAfter2".into(), fx.make_pt("MedAfter2", 25, "A1:AZ50", &med_items)),
    ];
    let (wb_c, report_c) = read_xlsx(&fx.build_multi(work_bomb)).unwrap();
    let pivots_c = &wb_c.sheet(1).unwrap().pivots;
    assert_eq!(pivots_c.len(), 3);
    assert!(pivots_c[0].data_index.cells().is_none(), "duplicate-key bombing must trip 128 MiB per-table work budget");
    assert!(pivots_c[1].data_index.cells().is_some(), "MedAfter1 must stay indexed after WorkBomb");
    assert!(pivots_c[2].data_index.cells().is_some(), "MedAfter2 must stay indexed after WorkBomb");
    assert_eq!(report_c.warnings.len(), 1, "only WorkBomb should warn, got: {:?}", report_c.warnings);
    assert!(
        report_c.warnings[0].contains("WorkBomb") && report_c.warnings[0].contains("work budget"),
        "work-budget bailout must emit warning, got: {:?}",
        report_c.warnings
    );

    // D. Two oversized pivots placed FIRST before two legitimate medium pivots: each oversized
    //    pivot bails on the 64 MiB retained cap and rolls back its retained bytes, while its
    //    per-table work budget is discarded on bailout, so neither starves `MedAfter1`/`MedAfter2`.
    let oversized_first = vec![
        ("OversizedFirst1".into(), fx.make_pt("OversizedFirst1", 200, "A1:HV250", &big_items)),
        ("OversizedFirst2".into(), fx.make_pt("OversizedFirst2", 200, "A1:HV250", &big_items)),
        ("MedAfter1".into(), fx.make_pt("MedAfter1", 25, "A1:AZ50", &med_items)),
        ("MedAfter2".into(), fx.make_pt("MedAfter2", 25, "A1:AZ50", &med_items)),
    ];
    let (wb_d, report_d) = read_xlsx(&fx.build_multi(oversized_first)).unwrap();
    let pivots_d = &wb_d.sheet(1).unwrap().pivots;
    assert_eq!(pivots_d.len(), 4);
    assert!(pivots_d[0].data_index.cells().is_none(), "OversizedFirst1 must bail out");
    assert!(pivots_d[1].data_index.cells().is_none(), "OversizedFirst2 must bail out");
    assert!(pivots_d[2].data_index.cells().is_some(), "MedAfter1 must stay indexed after two oversized pivots");
    assert!(pivots_d[3].data_index.cells().is_some(), "MedAfter2 must stay indexed after two oversized pivots");
    assert_eq!(report_d.warnings.len(), 2, "both oversized pivots must warn, got: {:?}", report_d.warnings);
    assert!(report_d.warnings[0].contains("OversizedFirst1") && report_d.warnings[0].contains("retained budget"));
    assert!(report_d.warnings[1].contains("OversizedFirst2") && report_d.warnings[1].contains("retained budget"));
}

#[test]
fn ooxml_tall_pivot_work_budget_and_workbook_iteration_cap() {
    let fx = OoxmlBudgetFixture::new();
    let med_items = fx.distinct_is(25);

    // E. Cumulative workbook iteration cap (`MAX_WORKBOOK_INDEX_ITERATIONS = 16_000_000`) counts
    //    BOTH decoded axis `<i>` entries and row x col cell-loop iterations across all tables:
    //    16 tables of 998 rows x 1000 cols (1 data col + 999 blank cols) consume
    //    998 + 1,000 + 998,000 = 999,998 iterations each (15,999,968 total, <= 16M).
    //    The 17th table has only 50 row `<i>` entries x 1 col (would fit if axis entries were not
    //    counted, since 16 * 998,000 + 50 < 16M), so it proves axis decoding is charged and bails
    //    at 16,000,000 with a "workbook iteration limit" warning.
    let row_998 = r#"<i><x v="0"/></i>"#.repeat(998);
    let col_1000 = format!(r#"<i><x v="0"/></i>{}"#, r#"<i t="blank"/>"#.repeat(999));
    let make_iter_pt = |name: &str, r_count: usize, r_xml: &str, c_count: usize, c_xml: &str| -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="{name}" cacheId="1" dataCaption="Values">
  <location ref="A1:AML1000" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="33">{}</pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="{r_count}">{r_xml}</rowItems>
  <colFields count="1"><field x="16"/></colFields>
  <colItems count="{c_count}">{c_xml}</colItems>
  <dataFields count="1"><dataField name="S" fld="32"/></dataFields>
</pivotTableDefinition>"#,
            fx.pfs
        )
    };
    let mut iter_tables: Vec<(String, String)> = (1..=16)
        .map(|i| {
            let name = format!("IterPt{i}");
            (name.clone(), make_iter_pt(&name, 998, &row_998, 1000, &col_1000))
        })
        .collect();
    let row_50 = r#"<i><x v="0"/></i>"#.repeat(50);
    iter_tables.push(("IterPt17".into(), make_iter_pt("IterPt17", 50, &row_50, 1, r#"<i><x v="0"/></i>"#)));
    let (wb_e, report_e) = read_xlsx(&fx.build_multi(iter_tables)).unwrap();
    let pivots_e = &wb_e.sheet(1).unwrap().pivots;
    assert_eq!(pivots_e.len(), 17);
    for (idx, pt) in pivots_e.iter().enumerate().take(16) {
        assert!(pt.data_index.cells().is_some(), "IterPt{} fits in 16M workbook iteration cap", idx + 1);
    }
    assert!(pivots_e[16].data_index.cells().is_none(), "IterPt17 must bail out at MAX_WORKBOOK_INDEX_ITERATIONS");
    assert!(
        report_e.warnings.iter().any(|w| w.contains("IterPt17") && w.contains("workbook iteration limit")),
        "workbook iteration cap bailout must emit warning, got: {:?}",
        report_e.warnings
    );

    // F. Tall 1-field ~320K-row pivot placed FIRST before two legitimate medium pivots: the tall
    //    pivot exceeds the per-table 128 MiB work budget and bails with a warning, while both
    //    subsequent tables (`MedAfter1`/`MedAfter2`) stay indexed because work bytes reset per table.
    let tall_rows = r#"<i><x v="0"/></i>"#.repeat(320_000);
    let tall_pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="TallPivot" cacheId="1" dataCaption="Values">
  <location ref="A1:C320005" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="33">{}</pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="320000">{tall_rows}</rowItems>
  <colFields count="1"><field x="16"/></colFields>
  <colItems count="1"><i><x v="0"/></i></colItems>
  <dataFields count="1"><dataField name="S" fld="32"/></dataFields>
</pivotTableDefinition>"#,
        fx.pfs
    );
    let tall_first = vec![
        ("TallPivot".into(), tall_pt_xml),
        ("MedAfter1".into(), fx.make_pt("MedAfter1", 25, "A1:AZ50", &med_items)),
        ("MedAfter2".into(), fx.make_pt("MedAfter2", 25, "A1:AZ50", &med_items)),
    ];
    let (wb_f, report_f) = read_xlsx(&fx.build_multi(tall_first)).unwrap();
    let pivots_f = &wb_f.sheet(1).unwrap().pivots;
    assert_eq!(pivots_f.len(), 3);
    assert!(pivots_f[0].data_index.cells().is_none(), "TallPivot must bail out on per-table 128 MiB work budget");
    assert!(pivots_f[1].data_index.cells().is_some(), "MedAfter1 must stay indexed after TallPivot");
    assert!(pivots_f[2].data_index.cells().is_some(), "MedAfter2 must stay indexed after TallPivot");
    assert_eq!(report_f.warnings.len(), 1, "only TallPivot should warn, got: {:?}", report_f.warnings);
    assert!(
        report_f.warnings[0].contains("TallPivot") && report_f.warnings[0].contains("work budget"),
        "TallPivot bailout must warn about work budget, got: {:?}",
        report_f.warnings
    );
}

#[test]
fn ooxml_32_real_axis_fields_plus_values_placeholder_is_allowed() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_fields: String = (0..32)
        .map(|i| format!(r#"<cacheField name="F{i}" numFmtId="0"><sharedItems count="1"><s v="A"/></sharedItems></cacheField>"#))
        .chain(std::iter::once(r#"<cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>"#.to_string()))
        .chain(std::iter::once(r#"<cacheField name="Units" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>"#.to_string()))
        .collect();
    let cache_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="1">
  <cacheSource type="worksheet"><worksheetSource ref="A1:AH2" sheet="Data"/></cacheSource>
  <cacheFields count="34">{cache_fields}</cacheFields>
</pivotCacheDefinition>"#
    );
    let pfs: String = (0..16)
        .map(|_| r#"<pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#)
        .chain((0..16).map(|_| r#"<pivotField axis="axisCol" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#))
        .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#))
        .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#))
        .collect();
    // 16 real row fields + `-2` Values placeholder + 16 real col fields = 32 real axis fields (exact cap).
    let row_fields: String = (0..16).map(|i| format!(r#"<field x="{i}"/>"#)).chain(std::iter::once(r#"<field x="-2"/>"#.to_string())).collect();
    let col_fields: String = (16..32).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let rxs0: String = (0..16).map(|_| r#"<x v="0"/>"#).chain(std::iter::once(r#"<x v="0"/>"#)).collect();
    let rxs1: String = (0..16).map(|_| r#"<x v="0"/>"#).chain(std::iter::once(r#"<x v="1"/>"#)).collect();
    let cxs: String = (0..16).map(|_| r#"<x v="0"/>"#).collect();
    let pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:D5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="34">{pfs}</pivotFields>
  <rowFields count="17">{row_fields}</rowFields>
  <rowItems count="2"><i>{rxs0}</i><i>{rxs1}</i></rowItems>
  <colFields count="16">{col_fields}</colFields>
  <colItems count="1"><i>{cxs}</i></colItems>
  <dataFields count="2"><dataField name="Sum of Sales" fld="32"/><dataField name="Sum of Units" fld="33"/></dataFields>
</pivotTableDefinition>"#
    );
    let back = repack_pivot1(&wb, &cache_xml, &pt_xml);
    let pt = &back.sheet(1).unwrap().pivots[0];
    assert!(pt.data_index.cells().is_some(), "32 real axis fields + -2 Values placeholder must be allowed");
    let query: Vec<(String, &str, bool)> = (0..32).map(|i| (format!("F{i}"), "A", false)).collect();
    let qrefs: Vec<(&str, &str, bool)> = query.iter().map(|(f, l, b)| (f.as_str(), *l, *b)).collect();
    assert_eq!(pt.data_index.find("Sum of Sales", &qrefs).map(|c| (c.row, c.col)), Some((1, 1)));
    assert_eq!(pt.data_index.find("Sum of Units", &qrefs).map(|c| (c.row, c.col)), Some((2, 1)));
}

#[test]
fn ooxml_workbook_work_bytes_ceiling_across_20_sheets() {
    // 20 worksheets each linking the same long-string WorkBomb PivotTable part (~128 MiB transient
    // work per sheet -> ~2.56 GiB cumulative): earlier sheets bail on the 128 MiB per-table work
    // budget, and once cumulative workbook work reaches `MAX_WORKBOOK_WORK_BYTES` (2 GiB), later
    // sheets bail immediately with "workbook work limit reached" and stay `None`.
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    for k in 2..=21 {
        wb.sheets.push(Arc::new(Sheet::new(format!("Report{k}"))));
    }
    let raw = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&raw);

    let long_name = "F".repeat(64 * 1024);
    let long_val = "V".repeat(64 * 1024);
    let cache_fields: String = (0..16)
        .map(|i| {
            format!(r#"<cacheField name="{i}_{long_name}" numFmtId="0"><sharedItems count="1"><s v="{i}_{long_val}"/></sharedItems></cacheField>"#)
        })
        .chain(std::iter::once(r#"<cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>"#.to_string()))
        .collect();
    let cache_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="1">
  <cacheSource type="worksheet"><worksheetSource ref="A1:Q2" sheet="Data"/></cacheSource>
  <cacheFields count="17">{cache_fields}</cacheFields>
</pivotCacheDefinition>"#
    );
    let pfs: String = (0..16)
        .map(|_| r#"<pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField>"#)
        .chain(std::iter::once(r#"<pivotField dataField="1" showAll="0"/>"#))
        .collect();
    let row_fields: String = (0..16).map(|i| format!(r#"<field x="{i}"/>"#)).collect();
    let xs16: String = (0..16).map(|_| r#"<x v="0"/>"#).collect();
    // 65 row items x 16 fields x (64 KiB name + 64 KiB value) = ~130 MiB > MAX_TABLE_WORK_BYTES (128 MiB).
    let row_items = format!("<i>{xs16}</i>").repeat(65);
    let pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="WorkBomb" cacheId="1" dataCaption="Values">
  <location ref="A1:C100" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="17">{pfs}</pivotFields>
  <rowFields count="16">{row_fields}</rowFields>
  <rowItems count="65">{row_items}</rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="16"/></dataFields>
</pivotTableDefinition>"#
    );
    let small_pt_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="SmallAfter" cacheId="1" dataCaption="Values">
  <location ref="A1:C5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="17">{pfs}</pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="1"><i><x v="0"/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="16"/></dataFields>
</pivotTableDefinition>"#
    );
    parts.insert("xl/pivotCache/pivotCacheDefinition1.xml".into(), cache_xml.into_bytes());
    parts.insert("xl/pivotTables/pivotTable1.xml".into(), pt_xml.into_bytes());
    parts.insert("xl/pivotTables/pivotTable2.xml".into(), small_pt_xml.into_bytes());
    let pt1_rels = parts["xl/pivotTables/_rels/pivotTable1.xml.rels"].clone();
    parts.insert("xl/pivotTables/_rels/pivotTable2.xml.rels".into(), pt1_rels);

    let sheet2_rels = parts["xl/worksheets/_rels/sheet2.xml.rels"].clone();
    for sheet_num in 3..=21 {
        parts.insert(format!("xl/worksheets/_rels/sheet{sheet_num}.xml.rels"), sheet2_rels.clone());
    }
    let small_sheet_rels = String::from_utf8(sheet2_rels).unwrap().replace("pivotTable1.xml", "pivotTable2.xml");
    parts.insert("xl/worksheets/_rels/sheet22.xml.rels".into(), small_sheet_rels.into_bytes());

    let mut buf = std::io::Cursor::new(Vec::new());
    let mut zw = zip::ZipWriter::new(&mut buf);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in &parts {
        zw.start_file(name, opts).unwrap();
        std::io::Write::write_all(&mut zw, data).unwrap();
    }
    zw.finish().unwrap();
    let bytes = buf.into_inner();

    let (back, report) = read_xlsx(&bytes).unwrap();
    for idx in 1..=20 {
        let pivots = &back.sheet(idx).unwrap().pivots;
        assert_eq!(pivots.len(), 1, "sheet {idx} should link WorkBomb");
        assert!(pivots[0].data_index.cells().is_none(), "sheet {idx} WorkBomb must stay None");
    }
    let trailing = &back.sheet(21).unwrap().pivots;
    assert_eq!(trailing.len(), 1, "sheet 21 should link SmallAfter");
    assert!(trailing[0].data_index.cells().is_none(), "SmallAfter must stay None once workbook 2 GiB work limit is reached");
    assert!(
        report.warnings.iter().any(|w| w.contains("WorkBomb") && w.contains("table work budget exceeded")),
        "early WorkBomb sheets must trip per-table work budget, got: {:?}",
        report.warnings
    );
    assert!(
        report.warnings.iter().any(|w| w.contains("WorkBomb") && w.contains("workbook work limit reached")),
        "later WorkBomb sheets must trip workbook work limit, got: {:?}",
        report.warnings
    );
    assert!(
        report.warnings.iter().any(|w| w.contains("SmallAfter") && w.contains("workbook work limit reached")),
        "trailing small pivot must hit pre-check workbook work limit, got: {:?}",
        report.warnings
    );
}

#[test]
fn ooxml_sentinel_1048832_and_out_of_bounds_axis_items_bail_cleanly() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" refreshOnLoad="0" recordCount="2">
  <cacheSource type="worksheet"><worksheetSource ref="A1:B4" sheet="Data"/></cacheSource>
  <cacheFields count="2">
    <cacheField name="Region" numFmtId="0"><sharedItems count="2"><s v="East"/><s v="West"/></sharedItems></cacheField>
    <cacheField name="Sales" numFmtId="0"><sharedItems containsNumber="1" count="0"/></cacheField>
  </cacheFields>
</pivotCacheDefinition>"#;

    // 1a. `<item x="1048832"/>` sentinel must bail cleanly (`None`), never publishing a partial index.
    let sentinel_item_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1048832"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1"/></i><i t="grand"><x/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, sentinel_item_pt);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "item x=1048832 must bail cleanly");

    // 1b. `<x v="1048832"/>` sentinel in `<rowItems>` (including on `-2` Values axis) must bail cleanly.
    let sentinel_row_x_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:C4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1048832"/></i><i t="grand"><x/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, sentinel_row_x_pt);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "rowItems <x v=1048832> must bail cleanly");

    let sentinel_values_x_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:C4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1"/></i><i t="grand"><x/></i></rowItems>
  <colFields count="1"><field x="-2"/></colFields>
  <colItems count="2"><i><x v="0"/></i><i><x v="1048832"/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, sentinel_values_x_pt);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "Values axis <x v=1048832> must bail cleanly");

    // 2a. `<rowItems>` running past `<location>` (`A1:B3` with `firstDataRow="1"` holds only 2 data rows,
    //     while `<rowItems>` has 3 entries) must bail cleanly instead of publishing a partial index.
    let oob_row_items_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B3" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1"/></i><i t="grand"><x/></i></rowItems>
  <colItems count="1"><i><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, oob_row_items_pt);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "rowItems past location must bail cleanly");

    // 2b. `<colItems>` running past `<location>` (`A1:B4` with `firstDataCol="1"` holds only 1 data col,
    //     while `<colItems>` has 2 entries) must bail cleanly instead of publishing a partial index.
    let oob_col_items_pt = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="PivotTable1" cacheId="1" dataCaption="Values">
  <location ref="A1:B4" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="0" colPageCount="0"/>
  <pivotFields count="2">
    <pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField>
    <pivotField dataField="1" showAll="0"/>
  </pivotFields>
  <rowFields count="1"><field x="0"/></rowFields>
  <rowItems count="3"><i><x v="0"/></i><i><x v="1"/></i><i t="grand"><x/></i></rowItems>
  <colItems count="2"><i><x/></i><i t="grand"><x/></i></colItems>
  <dataFields count="1"><dataField name="Sum of Sales" fld="1"/></dataFields>
</pivotTableDefinition>"#;
    let back = repack_pivot1(&wb, cache_xml, oob_col_items_pt);
    assert!(back.sheet(1).unwrap().pivots[0].data_index.cells().is_none(), "colItems past location must bail cleanly");
}

#[test]
fn preserved_unresolved_local_pivot_reflects_rename_and_shifted_location_on_save() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    let base = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&base);

    let ext_cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1" recordCount="1">
<cacheSource type="worksheet"><worksheetSource name="missing_table"/></cacheSource>
<cacheFields count="2"><cacheField name="Region"><sharedItems count="1"><s v="North"/></sharedItems></cacheField><cacheField name="Sales"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" minValue="10" maxValue="10"/></cacheField></cacheFields>
</pivotCacheDefinition>"#;
    // Include two pivotCacheRecords relationships (malformed input) to verify dedup prevents duplicate ZIP entries.
    let ext_cache_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords" Target="pivotCacheRecords2.xml"/>
<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords" Target="pivotCacheRecords2b.xml"/>
</Relationships>"#;
    let ext_records_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheRecords xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" count="1"><r><x v="0"/><n v="10"/></r></pivotCacheRecords>"#;
    let ext_table_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="ExtPivot" cacheId="99">
<location ref="A15:B17" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>
<pivotFields count="2"><pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField><pivotField dataField="1" showAll="0"/></pivotFields>
<rowFields count="1"><field x="0"/></rowFields>
<dataFields count="1"><dataField name="Sum of Sales" fld="1" baseField="0" baseItem="0"/></dataFields>
</pivotTableDefinition>"#;
    let ext_table_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="../pivotCache/pivotCacheDefinition2.xml"/>
</Relationships>"#;

    parts.insert("xl/pivotCache/pivotCacheDefinition2.xml".into(), ext_cache_xml.as_bytes().to_vec());
    parts.insert("xl/pivotCache/_rels/pivotCacheDefinition2.xml.rels".into(), ext_cache_rels.as_bytes().to_vec());
    parts.insert("xl/pivotCache/pivotCacheRecords2.xml".into(), ext_records_xml.as_bytes().to_vec());
    parts.insert("xl/pivotCache/pivotCacheRecords2b.xml".into(), ext_records_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/pivotTable2.xml".into(), ext_table_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/_rels/pivotTable2.xml.rels".into(), ext_table_rels.as_bytes().to_vec());

    let wb_xml = String::from_utf8(parts["xl/workbook.xml"].clone())
        .unwrap()
        .replace("</pivotCaches>", r#"<pivotCache cacheId="99" r:id="rId99"/></pivotCaches>"#);
    parts.insert("xl/workbook.xml".into(), wb_xml.into_bytes());
    let wb_rels = String::from_utf8(parts["xl/_rels/workbook.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition2.xml"/></Relationships>"#,
    );
    parts.insert("xl/_rels/workbook.xml.rels".into(), wb_rels.into_bytes());
    let s2_rels = String::from_utf8(parts["xl/worksheets/_rels/sheet2.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable2.xml"/></Relationships>"#,
    );
    parts.insert("xl/worksheets/_rels/sheet2.xml.rels".into(), s2_rels.into_bytes());
    let ct_xml = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap().replace(
        "</Types>",
        concat!(
            r#"<Override PartName="/xl/pivotTables/pivotTable2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheDefinition2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheRecords2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheRecords2b.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml"/>"#,
            "</Types>",
        ),
    );
    parts.insert("[Content_Types].xml".into(), ct_xml.into_bytes());

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }

    let (mut read_wb, _) = read_xlsx(buf.get_ref()).unwrap();
    let pt = read_wb.sheet_mut(1).unwrap().pivots.iter_mut().find(|p| p.name == "ExtPivot").expect("unresolved local pivot read");
    assert_eq!(pt.anchor, at("A15"));
    assert_eq!(pt.last_range, Some(rr("A15:B17")));

    // Simulate inserting 5 rows above the pivot and renaming it (including XML-special chars).
    pt.anchor = CellRef::new(pt.anchor.row + 5, pt.anchor.col);
    pt.last_range = pt.last_range.map(|r| RangeRef::new(CellRef::new(r.start.row + 5, r.start.col), CellRef::new(r.end.row + 5, r.end.col)));
    pt.name = r#"Sales & "Ext" Pivot"#.into();

    let saved_bytes = write_xlsx(&read_wb).unwrap();
    // Verify ZIP has no duplicate entry names (guards L3 pivotCacheRecords dedup).
    {
        let mut za = zip::ZipArchive::new(std::io::Cursor::new(&saved_bytes)).unwrap();
        let mut names = std::collections::HashSet::new();
        for i in 0..za.len() {
            let name = za.by_index(i).unwrap().name().unwrap().into_owned();
            assert!(names.insert(name.clone()), "duplicate ZIP entry emitted: {name}");
        }
    }

    let saved = unzip(&saved_bytes);
    assert_relationship_targets_exist(&saved);
    let wb_xml = xml::parse(saved.get("xl/workbook.xml").unwrap()).unwrap();
    let wb_rels = xml::parse(saved.get("xl/_rels/workbook.xml.rels").unwrap()).unwrap();
    let caches: Vec<&xml::El> = wb_xml.child("pivotCaches").unwrap().kids("pivotCache").collect();
    assert_eq!(caches.len(), 2);
    let mut ids = HashSet::new();
    for cache in &caches {
        assert!(ids.insert(cache.attr("cacheId").unwrap().to_string()));
        let rid = cache.attr("id").unwrap();
        let rel = wb_rels.kids("Relationship").find(|r| r.attr("Id") == Some(rid)).unwrap();
        assert!(rel.attr("Type").unwrap().ends_with("/pivotCacheDefinition"));
    }

    let table = xml::parse(saved.get("xl/pivotTables/pivotTable2.xml").unwrap()).unwrap();
    assert_eq!(table.attr("name"), Some(r#"Sales & "Ext" Pivot"#));
    assert_eq!(table.child("location").and_then(|l| l.attr("ref")), Some("A20:B22"));
    let cache_id = table.attr("cacheId").expect("cacheId present");
    assert!(ids.contains(cache_id), "cacheId {cache_id} not registered in workbook pivotCaches: {ids:?}");
    // Re-read to confirm the renamed and moved pivot round-trips cleanly.
    let (reloaded, _) = read_xlsx(&saved_bytes).unwrap();
    let pt2 = reloaded.sheet(1).unwrap().pivots.iter().find(|p| p.name == r#"Sales & "Ext" Pivot"#).expect("renamed unresolved local pivot reloaded");
    assert_eq!(pt2.anchor, at("A20"));
    assert_eq!(pt2.last_range, Some(rr("A20:B22")));
}

#[test]
fn preserved_unresolved_local_pivot_remaps_dxf_and_num_fmt_ids_on_save() {
    let mut wb = workbook();
    wb.sheet_mut(1).unwrap().pivots.truncate(1);
    // Add a custom cell number format and a conditional format on Sheet 0 so saved styles.xml
    // assigns them earlier indices and shifts our preserved pivot's dxfId and numFmtId.
    let custom_cell_style =
        wb.styles.intern(gridcraft_model::Style { num_fmt: gridcraft_model::NumFmt::new("#,##0.00 \"eur\""), ..Default::default() });
    wb.sheet_mut(0)
        .unwrap()
        .cells
        .set(at("D1"), gridcraft_model::Cell { value: Value::Number(42.0), style: custom_cell_style, ..Default::default() });
    wb.sheet_mut(0).unwrap().cond_formats.push(gridcraft_model::CondFormat {
        ranges: vec![rr("D1:D1")],
        rule: gridcraft_model::CfRule::CellIs {
            op: gridcraft_model::CfOperator::Greater,
            a: "0".into(),
            b: None,
            style: Box::new(gridcraft_model::Style {
                font: gridcraft_model::Font { bold: true, color: gridcraft_model::Color::Rgb(0xFF0000), ..Default::default() },
                ..Default::default()
            }),
        },
        stop_if_true: false,
        priority: 1,
    });

    let base = write_xlsx(&wb).unwrap();
    let mut parts = unzip(&base);

    // Append pivot numFmt at numFmtId=200 and prepend the pivot dxf at index 0 in source
    // xl/styles.xml so the pivot's original ids (dxfId=0, numFmtId=200) MUST shift when
    // styles.xml is rebuilt on save (CF takes dxfId=0; custom numFmts renumber from 164).
    let orig_styles = String::from_utf8(parts["xl/styles.xml"].clone()).unwrap();
    let styles_el = xml::parse(orig_styles.as_bytes()).unwrap();
    let existing_dxf_count = styles_el.child("dxfs").map(|d| d.kids("dxf").count()).unwrap_or(0);
    assert_eq!(existing_dxf_count, 1, "base workbook should have 1 CF dxf: {orig_styles}");
    let existing_fmt_count = styles_el.child("numFmts").map(|n| n.kids("numFmt").count()).unwrap_or(0);
    assert!(existing_fmt_count >= 1, "base workbook should have custom numFmts: {orig_styles}");
    let patched_styles = orig_styles
        .replace(&format!(r#"<numFmts count="{existing_fmt_count}">"#), &format!(r#"<numFmts count="{}">"#, existing_fmt_count + 1))
        .replace("</numFmts>", r##"<numFmt numFmtId="200" formatCode="#,##0 &quot;widgets&quot;"/></numFmts>"##)
        .replace(
            r#"<dxfs count="1">"#,
            r#"<dxfs count="2"><dxf><font><u/></font><fill><patternFill patternType="solid"><bgColor rgb="FF00AA00"/></patternFill></fill></dxf>"#,
        );
    assert!(patched_styles.contains(r#"numFmtId="200""#), "patched styles must contain numFmtId 200: {patched_styles}");
    // In patched_styles, dxfs are: [0]=underline+green (pivot), [1]=CF bold red.
    // Update sheet1 CF dxfId from 0 -> 1 so CF still references bold red.
    let patched_sheet1 = String::from_utf8(parts["xl/worksheets/sheet1.xml"].clone()).unwrap().replace(r#"dxfId="0""#, r#"dxfId="1""#);
    parts.insert("xl/styles.xml".into(), patched_styles.into_bytes());
    parts.insert("xl/worksheets/sheet1.xml".into(), patched_sheet1.into_bytes());

    // Build unresolved local PivotTable referencing dxfId="0" and numFmtId="200" in both table and cache.
    let cache_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId1" recordCount="1">
<cacheSource type="worksheet"><worksheetSource name="missing_styled_table"/></cacheSource>
<cacheFields count="2"><cacheField name="Item"><sharedItems count="1"><s v="Widget"/></sharedItems></cacheField><cacheField name="Qty" numFmtId="200"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" minValue="5" maxValue="5"/></cacheField></cacheFields>
</pivotCacheDefinition>"#;
    let cache_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheRecords" Target="pivotCacheRecords2.xml"/>
</Relationships>"#;
    let records_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheRecords xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" count="1"><r><x v="0"/><n v="5"/></r></pivotCacheRecords>"#;
    let table_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="StyledUnresolvedPivot" cacheId="99">
<location ref="E15:F17" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/>
<pivotFields count="2"><pivotField axis="axisRow" showAll="0"><items count="1"><item x="0"/></items></pivotField><pivotField dataField="1" showAll="0"/></pivotFields>
<rowFields count="1"><field x="0"/></rowFields>
<dataFields count="1"><dataField name="Sum of Qty" fld="1" numFmtId="200" baseField="0" baseItem="0"/></dataFields>
<formats count="1"><format dxfId="0"><pivotArea/></format></formats>
</pivotTableDefinition>"#;
    let table_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="../pivotCache/pivotCacheDefinition2.xml"/>
</Relationships>"#;

    parts.insert("xl/pivotCache/pivotCacheDefinition2.xml".into(), cache_xml.as_bytes().to_vec());
    parts.insert("xl/pivotCache/_rels/pivotCacheDefinition2.xml.rels".into(), cache_rels.as_bytes().to_vec());
    parts.insert("xl/pivotCache/pivotCacheRecords2.xml".into(), records_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/pivotTable2.xml".into(), table_xml.as_bytes().to_vec());
    parts.insert("xl/pivotTables/_rels/pivotTable2.xml.rels".into(), table_rels.as_bytes().to_vec());

    let wb_xml = String::from_utf8(parts["xl/workbook.xml"].clone())
        .unwrap()
        .replace("</pivotCaches>", r#"<pivotCache cacheId="99" r:id="rId99"/></pivotCaches>"#);
    parts.insert("xl/workbook.xml".into(), wb_xml.into_bytes());
    let wb_rels = String::from_utf8(parts["xl/_rels/workbook.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition2.xml"/></Relationships>"#,
    );
    parts.insert("xl/_rels/workbook.xml.rels".into(), wb_rels.into_bytes());
    let s2_rels = String::from_utf8(parts["xl/worksheets/_rels/sheet2.xml.rels"].clone()).unwrap().replace(
        "</Relationships>",
        r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable2.xml"/></Relationships>"#,
    );
    parts.insert("xl/worksheets/_rels/sheet2.xml.rels".into(), s2_rels.into_bytes());
    let ct_xml = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap().replace(
        "</Types>",
        concat!(
            r#"<Override PartName="/xl/pivotTables/pivotTable2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheDefinition2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml"/>"#,
            r#"<Override PartName="/xl/pivotCache/pivotCacheRecords2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheRecords+xml"/>"#,
            "</Types>",
        ),
    );
    parts.insert("[Content_Types].xml".into(), ct_xml.into_bytes());

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            zw.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut zw, data).unwrap();
        }
        zw.finish().unwrap();
    }

    let (mut read_wb, _) = read_xlsx(buf.get_ref()).unwrap();
    // Also rename the pivot to verify rewrite_preserved_pivot_table + finish_style_ids compose.
    let pt = read_wb.sheet_mut(1).unwrap().pivots.iter_mut().find(|p| p.name == "StyledUnresolvedPivot").expect("styled pivot read");
    pt.name = "RenamedStyledPivot".into();

    let saved_bytes = write_xlsx(&read_wb).unwrap();
    let mut saved = crate::package::Package::open(&saved_bytes).unwrap();
    let saved_styles = saved.read_xml("xl/styles.xml").unwrap().unwrap();

    // Locate the saved custom numFmt for our pivot and verify it shifted away from 200.
    let saved_fmt_id = saved_styles
        .child("numFmts")
        .expect("saved numFmts")
        .kids("numFmt")
        .find(|f| f.attr("formatCode") == Some(r#"#,##0 "widgets""#))
        .and_then(|f| f.attr_u32("numFmtId"))
        .expect("pivot custom numFmt must be registered in saved styles.xml");
    assert_ne!(saved_fmt_id, 200, "numFmtId should shift from source id 200");

    // Locate the saved dxf for our pivot (underlined font + green fill).
    let saved_dxfs: Vec<&xml::El> = saved_styles.child("dxfs").expect("saved dxfs").kids("dxf").collect();
    let saved_dxf_id = saved_dxfs
        .iter()
        .position(|d| d.child("font").and_then(|f| f.child("u")).is_some())
        .expect("pivot dxf must be registered in saved styles.xml") as u32;
    assert_ne!(saved_dxf_id, 0, "dxfId should shift from source index 0 after CF takes index 0");
    let table_part = "xl/pivotTables/pivotTable2.xml";
    let saved_table = saved.read_xml(table_part).unwrap().unwrap();
    assert_eq!(saved_table.attr("name"), Some("RenamedStyledPivot"), "table rewrite must survive finish_style_ids");
    let table_dxf_id =
        saved_table.child("formats").and_then(|fs| fs.child("format")).and_then(|f| f.attr_u32("dxfId")).expect("saved pivotTable format dxfId");
    assert_eq!(table_dxf_id, saved_dxf_id, "pivotTable <format dxfId> must match saved styles.xml <dxfs> index");
    let table_fmt_id = saved_table
        .child("dataFields")
        .and_then(|dfs| dfs.child("dataField"))
        .and_then(|df| df.attr_u32("numFmtId"))
        .expect("saved pivotTable dataField numFmtId");
    assert_eq!(table_fmt_id, saved_fmt_id, "pivotTable <dataField numFmtId> must match saved styles.xml <numFmts>");

    // Kept and rebuilt caches have different part allocation. Follow the table's relationship
    // and check the workbook registers the same cache under the table's cacheId.
    let cache_link = saved.rels(table_part).unwrap().into_iter().find(|r| !r.external && r.kind == "pivotCacheDefinition").unwrap();
    let workbook_part = "xl/workbook.xml";
    let workbook = saved.read_xml(workbook_part).unwrap().unwrap();
    let cache_rid = workbook
        .child("pivotCaches")
        .unwrap()
        .kids("pivotCache")
        .find(|c| c.attr("cacheId") == saved_table.attr("cacheId"))
        .and_then(|c| c.attr("id"))
        .unwrap();
    let workbook_link = saved.rels(workbook_part).unwrap().into_iter().find(|r| r.id == cache_rid).unwrap();
    assert!(!workbook_link.external && workbook_link.kind == "pivotCacheDefinition");
    assert_eq!(cache_link.target, workbook_link.target);
    let saved_cache = saved.read_xml(&cache_link.target).unwrap().unwrap();
    assert_eq!(saved_cache.path(&["cacheSource", "worksheetSource"]).unwrap().attr("name"), Some("missing_styled_table"));
    let records_link = saved
        .rels(&cache_link.target)
        .unwrap()
        .into_iter()
        .find(|r| !r.external && r.kind == "pivotCacheRecords" && Some(r.id.as_str()) == saved_cache.attr("id"))
        .unwrap();
    let records = saved.read_xml(&records_link.target).unwrap().unwrap();
    assert_eq!(records.child("r").and_then(|r| r.child("n")).and_then(|n| n.attr("v")), Some("5"));
    let cache_fmt_id = saved_cache
        .child("cacheFields")
        .and_then(|cfs| cfs.kids("cacheField").find(|cf| cf.attr("name") == Some("Qty")))
        .and_then(|cf| cf.attr_u32("numFmtId"))
        .expect("saved pivotCacheDefinition cacheField numFmtId");
    assert_eq!(cache_fmt_id, saved_fmt_id, "pivotCacheDefinition <cacheField numFmtId> must match saved styles.xml <numFmts>");
}

/// A PivotTable on `Data!A1:B4` (K: text, V: numbers) whose cache asks for a refresh on open when
/// `refresh_on_load`, with `filters` as its `<filters>` children.
fn filtered_pivot(filters: &str, refresh_on_load: bool) -> Vec<u8> {
    pivot_with(filters, refresh_on_load, "")
}

/// [`filtered_pivot`] whose cache definition also has `calculated_items` after its fields.
fn pivot_with(filters: &str, refresh_on_load: bool, calculated_items: &str) -> Vec<u8> {
    let rows: String = [("K", "V"), ("alpha", "1"), ("alpine", "2"), ("beta", "3")]
        .iter()
        .enumerate()
        .map(|(i, (k, v))| {
            let r = i + 1;
            let v = if i == 0 { format!(r#"<c r="B{r}" t="inlineStr"><is><t>{v}</t></is></c>"#) } else { format!(r#"<c r="B{r}"><v>{v}</v></c>"#) };
            format!(r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>{k}</t></is></c>{v}</row>"#)
        })
        .collect();
    let refresh = if refresh_on_load { r#" refreshOnLoad="1""# } else { "" };
    let cache = format!(
        r#"<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"{refresh} recordCount="3"><cacheSource type="worksheet"><worksheetSource ref="A1:B4" sheet="Data"/></cacheSource><cacheFields count="2"><cacheField name="K"><sharedItems><s v="alpha"/><s v="alpine"/><s v="beta"/></sharedItems></cacheField><cacheField name="V"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" containsInteger="1" minValue="1" maxValue="3"/></cacheField></cacheFields>{calculated_items}</pivotCacheDefinition>"#
    );
    let filters = if filters.is_empty() { String::new() } else { format!("<filters>{filters}</filters>") };
    let table = format!(
        r#"<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="P" cacheId="1" dataCaption="Values"><location ref="D1:E5" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/><pivotFields count="2"><pivotField axis="axisRow" showAll="0"><items count="4"><item x="0"/><item x="1"/><item x="2"/><item t="default"/></items></pivotField><pivotField dataField="1" showAll="0"/></pivotFields><rowFields count="1"><field x="0"/></rowFields><dataFields count="1"><dataField name="Sum of V" fld="1"/></dataFields><pivotTableStyleInfo name="PivotStyleLight16" showRowHeaders="1" showColHeaders="1"/>{filters}</pivotTableDefinition>"#
    );
    let sheet = format!("<sheetData>{rows}</sheetData>");
    minimal(
        &sheet,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", PT_RELS),
            ("xl/pivotTables/pivotTable1.xml", &table),
            ("xl/pivotTables/_rels/pivotTable1.xml.rels", PT_CACHE_RELS),
            ("xl/pivotCache/pivotCacheDefinition1.xml", &cache),
        ],
        "",
        "",
    )
}

fn label_filter_xml(id: u32, ty: &str, v1: &str, v2: Option<&str>) -> String {
    let v2 = v2.map(|v| format!(r#" stringValue2="{v}""#)).unwrap_or_default();
    format!(
        r#"<filter fld="0" type="{ty}" evalOrder="-1" id="{id}" name="N{id}" stringValue1="{v1}"{v2}><autoFilter ref="A1"><filterColumn colId="0"><customFilters><customFilter val="{v1}"/></customFilters></filterColumn></autoFilter></filter>"#
    )
}

/// GEOAPP-1850: label filters (`captionEqual` and the rest of the caption family) are read into
/// the model, not dropped with a warning, and a PivotTable rebuilt on save writes them back.
#[test]
fn label_filters_are_read_and_written_back() {
    let filters = [
        label_filter_xml(1, "captionEqual", "ALPHA", None),
        label_filter_xml(2, "captionBeginsWith", "al?", None),
        label_filter_xml(3, "captionNotBetween", "b", Some("c")),
    ]
    .concat();
    let (wb, report) = read_xlsx(&filtered_pivot(&filters, true)).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    let pt = &wb.sheet(0).unwrap().pivots[0];
    let ops: Vec<_> = pt.label_filters.iter().map(|f| (f.source_col.as_str(), f.op, f.value.as_str(), f.value2.as_deref())).collect();
    assert_eq!(
        ops,
        [("K", PivotLabelOp::Equal, "ALPHA", None), ("K", PivotLabelOp::BeginsWith, "al?", None), ("K", PivotLabelOp::NotBetween, "b", Some("c"))]
    );
    assert!(pt.import.refresh_on_load && !pt.import.losses);
    // No `useAutoFormatting`: a refresh keeps the column widths.
    assert!(!pt.autofit_on_update);

    // The writer rebuilds this PivotTable (its source is a range): the filters go back in the
    // schema's place, after the style info, and read back the same.
    let bytes = write_xlsx(&wb).unwrap();
    let table = String::from_utf8(unzip(&bytes)["xl/pivotTables/pivotTable1.xml"].clone()).unwrap();
    let (style, filters_at) = (table.find("<pivotTableStyleInfo").unwrap(), table.find("<filters count=").unwrap());
    assert!(style < filters_at, "{table}");
    assert!(!table.contains("useAutoFormatting"), "{table}");
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    let again = &back.sheet(0).unwrap().pivots[0];
    assert_eq!(again.label_filters, pt.label_filters);
    assert_eq!(again.autofit_on_update, pt.autofit_on_update);
}

/// A value or Top 10 filter of type `ty` on K in the AutoFilter form Excel writes: `iMeasureFld`
/// names the data field, `conditions` (`customFilters` or `top10`) hold the test.
fn value_filter_xml(id: u32, ty: &str, conditions: &str) -> String {
    format!(
        r#"<filter fld="0" type="{ty}" evalOrder="-1" id="{id}" iMeasureFld="0"><autoFilter ref="A1"><filterColumn colId="0">{conditions}</filterColumn></autoFilter></filter>"#
    )
}

/// GEOAPP-1875: a PivotTable read from a file and saved without a refresh keeps its value filter
/// (it was rebuilt from a model that had dropped it, so Excel's next refresh showed every item).
#[test]
fn a_value_filter_is_kept_by_a_save_without_refresh() {
    let gt = value_filter_xml(2, "valueGreaterThan", r#"<customFilters><customFilter operator="greaterThan" val="1"/></customFilters>"#);
    let (wb, report) = read_xlsx(&filtered_pivot(&gt, false)).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    let pt = &wb.sheet(0).unwrap().pivots[0];
    assert!(!pt.import.losses && pt.import.unrefreshable.is_none());
    let bytes = write_xlsx(&wb).unwrap();
    let table = String::from_utf8(unzip(&bytes)["xl/pivotTables/pivotTable1.xml"].clone()).unwrap();
    assert!(table.contains(r#"type="valueGreaterThan""#) && table.contains(r#"iMeasureFld="0""#), "{table}");
    let (back, _) = read_xlsx(&bytes).unwrap();
    assert_eq!(back.sheet(0).unwrap().pivots[0].value_filters, pt.value_filters);
}

/// GEOAPP-1875: value and Top 10 filters (`count`, `percent`, `sum`; top and bottom) are read into
/// the model, not dropped with a warning, and written back so the file reads the same again.
#[test]
fn value_and_top_10_filters_are_read_and_written_back() {
    let filters = [
        value_filter_xml(1, "valueGreaterThan", r#"<customFilters><customFilter operator="greaterThan" val="1"/></customFilters>"#),
        value_filter_xml(
            2,
            "valueBetween",
            r#"<customFilters and="1"><customFilter operator="greaterThanOrEqual" val="1.5"/><customFilter operator="lessThanOrEqual" val="3"/></customFilters>"#,
        ),
        value_filter_xml(3, "count", r#"<top10 val="2" filterVal="2"/>"#),
        value_filter_xml(4, "percent", r#"<top10 top="0" percent="1" val="50" filterVal="1"/>"#),
        value_filter_xml(5, "sum", r#"<top10 val="3" filterVal="3"/>"#),
    ]
    .concat();
    let (wb, report) = read_xlsx(&filtered_pivot(&filters, true)).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    let pt = &wb.sheet(0).unwrap().pivots[0];
    let read: Vec<_> = pt.value_filters.iter().map(|f| (f.source_col.as_str(), f.value_field.as_str(), f.op, f.value, f.value2, f.bottom)).collect();
    assert_eq!(
        read,
        [
            ("K", "Sum of V", PivotValueOp::GreaterThan, 1.0, None, false),
            ("K", "Sum of V", PivotValueOp::Between, 1.5, Some(3.0), false),
            ("K", "Sum of V", PivotValueOp::Count, 2.0, None, false),
            ("K", "Sum of V", PivotValueOp::Percent, 50.0, None, true),
            ("K", "Sum of V", PivotValueOp::Sum, 3.0, None, false),
        ]
    );
    // Nothing is lost, so the PivotTable refreshes when the file opens, and is saved so it does.
    assert!(pt.import.refresh_on_load && !pt.import.losses && pt.import.unrefreshable.is_none());
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let table = String::from_utf8(parts["xl/pivotTables/pivotTable1.xml"].clone()).unwrap();
    // Five filters on one field: the table must allow several, and counts them.
    assert!(table.contains(r#"multipleFieldFilters="1""#) && table.contains(r#"<filters count="5">"#), "{table}");
    let cache = String::from_utf8(parts["xl/pivotCache/pivotCacheDefinition1.xml"].clone()).unwrap();
    assert!(cache.contains(r#"refreshOnLoad="1""#), "{cache}");
    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    assert_eq!(back.sheet(0).unwrap().pivots[0].value_filters, pt.value_filters);
}

/// GEOAPP-1850/1875: a filter GridCraft can't apply (a date filter here) still warns and marks the
/// PivotTable as read with losses; it can't be refreshed, and a save keeps it as the file had it
/// (its filter goes back), whether or not its cache asks for a refresh on open. One that does also
/// says, naming it, that it shows the result Excel saved.
#[test]
fn unsupported_filter_marks_the_pivot_read_with_losses() {
    let date = r#"<filter fld="0" type="dateNewerThan" evalOrder="-1" id="1"><autoFilter ref="A1"><filterColumn colId="0"><customFilters><customFilter operator="greaterThan" val="45000"/></customFilters></filterColumn></autoFilter></filter>"#;
    for refresh_on_load in [true, false] {
        let (wb, report) = read_xlsx(&filtered_pivot(date, refresh_on_load)).unwrap();
        let pt = &wb.sheet(0).unwrap().pivots[0];
        assert!(pt.import.losses && pt.label_filters.is_empty() && pt.value_filters.is_empty());
        assert_eq!(pt.import.unrefreshable, Some(PivotUnrefreshable::Filter));
        assert!(report.warnings.iter().any(|w| w.contains("\"dateNewerThan\" filter is not supported")), "{:?}", report.warnings);
        let stale = report.warnings.iter().any(|w| w.contains("PivotTable \"P\" on sheet \"Data\"") && w.contains("Excel last saved"));
        assert_eq!(stale, refresh_on_load, "{:?}", report.warnings);
        let saved = write_xlsx(&wb).unwrap();
        let table = String::from_utf8(unzip(&saved)["xl/pivotTables/pivotTable1.xml"].clone()).unwrap();
        assert!(table.contains("dateNewerThan"), "{table}");
    }
    let (wb, _) = read_xlsx(&filtered_pivot("", true)).unwrap();
    assert!(!wb.sheet(0).unwrap().pivots[0].import.losses);
    // A Top 10 never keeps a negative number of items: that filter isn't applied either.
    let negative = value_filter_xml(1, "count", r#"<top10 val="-5"/>"#);
    let (wb, report) = read_xlsx(&filtered_pivot(&negative, false)).unwrap();
    assert_eq!(wb.sheet(0).unwrap().pivots[0].import.unrefreshable, Some(PivotUnrefreshable::Filter), "{:?}", report.warnings);
}

/// GEOAPP-1875: calculated items (in the cache definition) aren't computed, so the PivotTable is
/// marked as one that can't be refreshed, and a save keeps the calculated items as Excel wrote them.
#[test]
fn calculated_items_are_kept_on_save() {
    let items = r#"<calculatedItems count="1"><calculatedItem formula="alpha+beta"><pivotArea cacheIndex="1" outline="0" fieldPosition="0"><references count="1"><reference field="0" count="1"><x v="3"/></reference></references></pivotArea></calculatedItem></calculatedItems>"#;
    let (wb, report) = read_xlsx(&pivot_with("", false, items)).unwrap();
    let pt = &wb.sheet(0).unwrap().pivots[0];
    assert_eq!(pt.import.unrefreshable, Some(PivotUnrefreshable::CalculatedItems));
    assert!(report.warnings.iter().any(|w| w.contains("calculated items are not supported")), "{:?}", report.warnings);
    let saved = unzip(&write_xlsx(&wb).unwrap());
    // The PivotTable goes on the kept-parts path, which names its cache part anew.
    let caches: Vec<_> = saved.iter().filter(|(k, _)| k.starts_with("xl/pivotCache/") && !k.contains("/_rels/")).collect();
    assert!(caches.iter().any(|(_, v)| String::from_utf8_lossy(v).contains(r#"<calculatedItem formula="alpha+beta">"#)), "{:?}", saved.keys());
}

/// GEOAPP-1875: an empty `<calculatedItems>` list has no calculated item to keep the PivotTable
/// from refreshing.
#[test]
fn an_empty_calculated_items_list_leaves_the_pivot_refreshable() {
    let (wb, report) = read_xlsx(&pivot_with("", false, r#"<calculatedItems count="0"/>"#)).unwrap();
    assert_eq!(wb.sheet(0).unwrap().pivots[0].import.unrefreshable, None, "{:?}", report.warnings);
}
