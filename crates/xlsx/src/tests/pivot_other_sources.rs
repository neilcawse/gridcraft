//! PivotTables made from consolidation ranges or scenarios (`cacheSource type="consolidation"` /
//! `"scenario"`): read into the model's cache, written back from it, reopened identically.

use std::collections::HashMap;
use std::io::Read;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::*;

use super::{CT, ROOT_RELS, make_zip};
use crate::{read_xlsx, write_xlsx};

const NS: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn s(r: &str, t: &str) -> String {
    format!(r#"<c r="{r}" t="inlineStr"><is><t>{t}</t></is></c>"#)
}
fn n(r: &str, v: f64) -> String {
    format!(r#"<c r="{r}"><v>{v}</v></c>"#)
}

/// A workbook like a public test workbook's: sheet "Data" with two cross-tabs (A1:B3 and D1:E2)
/// consolidated with two user page fields by the PivotTable on "Report" (A4), and a scenario
/// PivotTable report (G4) on the same sheet.
fn package() -> Vec<u8> {
    let data = format!(
        r#"<worksheet {NS}><sheetData><row r="1">{}{}{}{}</row><row r="2">{}{}{}{}</row><row r="3">{}{}</row></sheetData></worksheet>"#,
        s("A1", "Name"),
        s("B1", "Value"),
        s("D1", "Name"),
        s("E1", "Tax"),
        s("A2", "Cake"),
        n("B2", 25.0),
        s("D2", "Cake"),
        n("E2", 1.21),
        s("A3", "Muffin"),
        n("B3", 17.0),
    );
    let report = format!(r#"<worksheet {NS}><sheetData><row r="4">{}</row></sheetData></worksheet>"#, s("A4", "Sum of Value"));
    let wb = format!(
        r#"<workbook {NS}><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Report" sheetId="2" r:id="rId2"/></sheets><pivotCaches><pivotCache cacheId="6" r:id="rId3"/><pivotCache cacheId="5" r:id="rId4"/></pivotCaches></workbook>"#
    );
    let wb_rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="{REL}/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition1.xml"/><Relationship Id="rId4" Type="{REL}/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition2.xml"/></Relationships>"#
    );
    let sheet_rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/pivotTable" Target="../pivotTables/pivotTable1.xml"/><Relationship Id="rId2" Type="{REL}/pivotTable" Target="../pivotTables/pivotTable2.xml"/></Relationships>"#
    );
    let one = |kind: &str, target: &str| {
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/{kind}" Target="{target}"/></Relationships>"#
        )
    };
    let consolidation_cache = format!(
        r#"<pivotCacheDefinition {NS} r:id="rId1" recordCount="3"><cacheSource type="consolidation"><consolidation autoPage="0"><pages count="2"><page count="2"><pageItem name="Cakes"/><pageItem name="Taxes"/></page><page count="2"><pageItem name="Cakes"/><pageItem name="Tax1"/></page></pages><rangeSets count="2"><rangeSet i1="0" i2="0" ref="A1:B3" sheet="Data"/><rangeSet i1="1" i2="1" ref="D1:E2" sheet="Data"/></rangeSets></consolidation></cacheSource><cacheFields count="5"><cacheField name="Row"><sharedItems count="2"><s v="Cake"/><s v="Muffin"/></sharedItems></cacheField><cacheField name="Column"><sharedItems count="2"><s v="Value"/><s v="Tax"/></sharedItems></cacheField><cacheField name="Value"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" minValue="1.21" maxValue="25" count="3"><n v="25"/><n v="17"/><n v="1.21"/></sharedItems></cacheField><cacheField name="Page1"><sharedItems count="2"><s v="Cakes"/><s v="Taxes"/></sharedItems></cacheField><cacheField name="Page2"><sharedItems count="2"><s v="Cakes"/><s v="Tax1"/></sharedItems></cacheField></cacheFields></pivotCacheDefinition>"#
    );
    let consolidation_records = format!(
        r#"<pivotCacheRecords {NS} count="3"><r><x v="0"/><x v="0"/><x v="0"/><x v="0"/><x v="0"/></r><r><x v="1"/><x v="0"/><x v="1"/><x v="0"/><x v="0"/></r><r><x v="0"/><x v="1"/><x v="2"/><x v="1"/><x v="1"/></r></pivotCacheRecords>"#
    );
    let consolidation_table = format!(
        r#"<pivotTableDefinition {NS} name="Consolidated" cacheId="6" dataCaption="Values"><location ref="A4:D8" firstHeaderRow="1" firstDataRow="2" firstDataCol="1" rowPageCount="2" colPageCount="1"/><pivotFields count="5"><pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField axis="axisCol" showAll="0"><items count="3"><item x="1"/><item x="0"/><item t="default"/></items></pivotField><pivotField dataField="1" showAll="0"/><pivotField axis="axisPage" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField axis="axisPage" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField></pivotFields><rowFields count="1"><field x="0"/></rowFields><colFields count="1"><field x="1"/></colFields><pageFields count="2"><pageField fld="3" hier="-1"/><pageField fld="4" hier="-1"/></pageFields><dataFields count="1"><dataField name="Sum of Value" fld="2" baseField="0" baseItem="0"/></dataFields></pivotTableDefinition>"#
    );
    let scenario_cache = format!(
        r#"<pivotCacheDefinition {NS} r:id="rId1" recordCount="2"><cacheSource type="scenario"/><cacheFields count="3"><cacheField name="$B$2:$B$3"><sharedItems count="2"><s v="Original"/><s v="Expensive"/></sharedItems></cacheField><cacheField name="$B$2:$B$3 by"><sharedItems count="1"><s v="Someone"/></sharedItems></cacheField><cacheField name="res $B$5"><sharedItems containsSemiMixedTypes="0" containsString="0" containsNumber="1" minValue="30.25" maxValue="151.25" count="2"><n v="30.25"/><n v="151.25"/></sharedItems></cacheField></cacheFields></pivotCacheDefinition>"#
    );
    let scenario_records = format!(
        r#"<pivotCacheRecords {NS} count="2"><r><x v="0"/><x v="0"/><x v="0"/></r><r><x v="1"/><x v="0"/><x v="1"/></r></pivotCacheRecords>"#
    );
    let scenario_table = format!(
        r#"<pivotTableDefinition {NS} name="Scenarios" cacheId="5" dataCaption="Values"><location ref="G4:H6" firstHeaderRow="1" firstDataRow="1" firstDataCol="1" rowPageCount="1" colPageCount="1"/><pivotFields count="3"><pivotField axis="axisRow" showAll="0"><items count="3"><item x="0"/><item x="1"/><item t="default"/></items></pivotField><pivotField axis="axisPage" showAll="0"><items count="2"><item x="0"/><item t="default"/></items></pivotField><pivotField dataField="1" showAll="0"/></pivotFields><rowFields count="1"><field x="0"/></rowFields><pageFields count="1"><pageField fld="1" hier="-1"/></pageFields><dataFields count="1"><dataField name="res $B$5" fld="2" baseField="0" baseItem="0"/></dataFields></pivotTableDefinition>"#
    );
    let cache1_rels = one("pivotCacheRecords", "pivotCacheRecords1.xml");
    let cache2_rels = one("pivotCacheRecords", "pivotCacheRecords2.xml");
    let table1_rels = one("pivotCacheDefinition", "../pivotCache/pivotCacheDefinition1.xml");
    let table2_rels = one("pivotCacheDefinition", "../pivotCache/pivotCacheDefinition2.xml");
    make_zip(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes()),
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", data.as_bytes()),
        ("xl/worksheets/sheet2.xml", report.as_bytes()),
        ("xl/worksheets/_rels/sheet2.xml.rels", sheet_rels.as_bytes()),
        ("xl/pivotCache/pivotCacheDefinition1.xml", consolidation_cache.as_bytes()),
        ("xl/pivotCache/_rels/pivotCacheDefinition1.xml.rels", cache1_rels.as_bytes()),
        ("xl/pivotCache/pivotCacheRecords1.xml", consolidation_records.as_bytes()),
        ("xl/pivotCache/pivotCacheDefinition2.xml", scenario_cache.as_bytes()),
        ("xl/pivotCache/_rels/pivotCacheDefinition2.xml.rels", cache2_rels.as_bytes()),
        ("xl/pivotCache/pivotCacheRecords2.xml", scenario_records.as_bytes()),
        ("xl/pivotTables/pivotTable1.xml", consolidation_table.as_bytes()),
        ("xl/pivotTables/_rels/pivotTable1.xml.rels", table1_rels.as_bytes()),
        ("xl/pivotTables/pivotTable2.xml", scenario_table.as_bytes()),
        ("xl/pivotTables/_rels/pivotTable2.xml.rels", table2_rels.as_bytes()),
    ])
}

fn unzip(bytes: &[u8]) -> HashMap<String, String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut m = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut b = String::new();
        if f.read_to_string(&mut b).is_ok() {
            m.insert(f.name().unwrap().to_string(), b);
        }
    }
    m
}

fn t(v: &str) -> Value {
    Value::text(v)
}

fn consolidation(pt: &PivotTable) -> &PivotConsolidation {
    match &pt.cached.as_ref().expect("a cached source").kind {
        PivotCacheKind::Consolidation(c) => c,
        PivotCacheKind::Scenario => panic!("{} isn't a consolidation", pt.name),
    }
}

#[test]
fn consolidation_and_scenario_sources_are_read() {
    let (wb, report) = read_xlsx(&package()).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    let pivots = &wb.sheet(1).unwrap().pivots;
    assert_eq!(pivots.len(), 2, "{:?}", report.warnings);

    let c = &pivots[0];
    assert_eq!(c.name, "Consolidated");
    assert_eq!(c.source, "");
    let cons = consolidation(c);
    assert!(!cons.auto_page);
    assert_eq!(cons.pages, vec![vec!["Cakes".to_string(), "Taxes".into()], vec!["Cakes".to_string(), "Tax1".into()]]);
    let ranges: Vec<(&str, &[Option<u32>])> = cons.ranges.iter().map(|r| (r.source.as_str(), r.items.as_slice())).collect();
    assert_eq!(ranges, vec![("Data!$A$1:$B$3", &[Some(0), Some(0)][..]), ("Data!$D$1:$E$2", &[Some(1), Some(1)][..])]);
    let cached = c.cached.as_ref().unwrap();
    let names: Vec<&str> = cached.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Row", "Column", "Value", "Page1", "Page2"]);
    assert_eq!(cached.fields[1].items, vec![t("Value"), t("Tax")]);
    let records = cached.records.as_deref().unwrap();
    assert_eq!(
        records,
        &vec![
            vec![t("Cake"), t("Value"), Value::number(25.0), t("Cakes"), t("Cakes")],
            vec![t("Muffin"), t("Value"), Value::number(17.0), t("Cakes"), t("Cakes")],
            vec![t("Cake"), t("Tax"), Value::number(1.21), t("Taxes"), t("Tax1")],
        ]
    );
    assert_eq!(c.rows[0].source_col, "Row");
    assert_eq!(c.columns[0].source_col, "Column");
    assert_eq!(c.values[0].source_col, "Value");
    let pages: Vec<&str> = c.filters.iter().map(|f| f.source_col.as_str()).collect();
    assert_eq!(pages, ["Page1", "Page2"]);

    let sc = &pivots[1];
    let cached = sc.cached.as_ref().unwrap();
    assert_eq!(cached.kind, PivotCacheKind::Scenario);
    assert_eq!(cached.fields[2].name, "res $B$5");
    assert_eq!(cached.records.as_deref().unwrap()[1], vec![t("Expensive"), t("Someone"), Value::number(151.25)]);
    // The report cells stay as read.
    assert_eq!(wb.sheet(1).unwrap().value(CellRef::parse("A4").unwrap()), t("Sum of Value"));
}

#[test]
fn consolidation_and_scenario_sources_round_trip() {
    let (wb, _) = read_xlsx(&package()).unwrap();
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let cache_of = |ty: &str| {
        parts
            .iter()
            .find(|(k, v)| k.starts_with("xl/pivotCache/pivotCacheDefinition") && v.contains(&format!("<cacheSource type=\"{ty}\"")))
            .map(|(_, v)| v)
    };
    let cons = cache_of("consolidation").expect("a consolidation cache");
    assert!(
        cons.contains(r#"<consolidation autoPage="0"><pages count="2"><page count="2"><pageItem name="Cakes"/><pageItem name="Taxes"/></page>"#),
        "{cons}"
    );
    assert!(cons.contains(r#"<rangeSet i1="0" i2="0" ref="A1:B3" sheet="Data"/><rangeSet i1="1" i2="1" ref="D1:E2" sheet="Data"/>"#), "{cons}");
    let scen = cache_of("scenario").expect("a scenario cache");
    assert!(scen.contains(r#"<cacheSource type="scenario"/>"#), "{scen}");
    // Neither source type is refreshed on open (see the `pivot` module documentation).
    for c in [cons, scen] {
        assert!(!c.contains("refreshOnLoad"), "{c}");
        assert!(c.contains("r:id="), "records are saved: {c}");
    }
    // Both PivotTable relationships survive on the report sheet.
    let sheet_rels = parts.get("xl/worksheets/_rels/sheet2.xml.rels").expect("report sheet rels");
    assert_eq!(sheet_rels.matches("/pivotTable\"").count(), 2, "{sheet_rels}");

    let (back, report) = read_xlsx(&bytes).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    let before = &wb.sheet(1).unwrap().pivots;
    let after = &back.sheet(1).unwrap().pivots;
    assert_eq!(after.len(), 2);
    for (a, b) in before.iter().zip(after) {
        assert_eq!(a.cached, b.cached, "{}", a.name);
        assert_eq!(a.rows, b.rows, "{}", a.name);
        assert_eq!(a.columns, b.columns, "{}", a.name);
        assert_eq!(a.values, b.values, "{}", a.name);
        assert_eq!(a.filters, b.filters, "{}", a.name);
        assert_eq!(a.anchor, b.anchor, "{}", a.name);
    }
    // A second trip is stable.
    let (again, _) = read_xlsx(&write_xlsx(&back).unwrap()).unwrap();
    assert_eq!(&again.sheet(1).unwrap().pivots, after);
}

#[test]
fn consolidation_range_name_is_written_as_a_name() {
    let (mut wb, _) = read_xlsx(&package()).unwrap();
    wb.names.push(DefinedName {
        name: "Taxes".into(),
        scope: None,
        formula: "Data!$D$1:$E$2".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    if let Some(PivotCacheKind::Consolidation(c)) = wb.sheet_mut(1).unwrap().pivots[0].cached.as_mut().map(|c| &mut c.kind) {
        c.ranges[1].source = "Taxes".into();
    }
    let parts = unzip(&write_xlsx(&wb).unwrap());
    let cons = parts.values().find(|v| v.contains("<cacheSource type=\"consolidation\"")).expect("a consolidation cache");
    assert!(cons.contains(r#"<rangeSet i1="1" i2="1" name="Taxes"/>"#), "{cons}");
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(consolidation(&back.sheet(1).unwrap().pivots[0]).ranges[1].source, "Taxes");
}

#[test]
fn consolidation_range_that_no_longer_resolves_is_not_written() {
    let (mut wb, _) = read_xlsx(&package()).unwrap();
    if let Some(PivotCacheKind::Consolidation(c)) = wb.sheet_mut(1).unwrap().pivots[0].cached.as_mut().map(|c| &mut c.kind) {
        c.ranges[0].source = "Gone!$A$1:$B$3".into();
    }
    let parts = unzip(&write_xlsx(&wb).unwrap());
    assert!(!parts.values().any(|v| v.contains("<cacheSource type=\"consolidation\"")));
    assert!(parts.values().any(|v| v.contains("<cacheSource type=\"scenario\"")));
}

fn replace_part(part: &str, edit: impl FnOnce(&str) -> String) -> Vec<u8> {
    let mut edit = Some(edit);
    replace_parts(&mut [(part, &mut |s: &str| edit.take().map_or_else(|| s.to_owned(), |f| f(s)))])
}

/// A part's name and an edit of its XML.
type PartEdit<'a> = (&'a str, &'a mut dyn FnMut(&str) -> String);

fn replace_parts(edits: &mut [PartEdit<'_>]) -> Vec<u8> {
    replace_parts_adding(edits, &[])
}

fn replace_parts_adding(edits: &mut [PartEdit<'_>], added: &[(String, String)]) -> Vec<u8> {
    let bytes = package();
    let mut parts: Vec<(String, Vec<u8>)> = {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).unwrap();
                let mut b = Vec::new();
                f.read_to_end(&mut b).unwrap();
                (f.name().unwrap().to_string(), b)
            })
            .collect()
    };
    for (part, edit) in edits.iter_mut() {
        let (_, xml) = parts.iter_mut().find(|(n, _)| n == part).unwrap();
        *xml = edit(std::str::from_utf8(xml).unwrap()).into_bytes();
    }
    let refs: Vec<(&str, &[u8])> =
        parts.iter().map(|(n, b)| (n.as_str(), b.as_slice())).chain(added.iter().map(|(n, x)| (n.as_str(), x.as_bytes()))).collect();
    make_zip(&refs)
}

const CONS_DEF: &str = "xl/pivotCache/pivotCacheDefinition1.xml";
const CONS_REC: &str = "xl/pivotCache/pivotCacheRecords1.xml";
const SCEN_DEF: &str = "xl/pivotCache/pivotCacheDefinition2.xml";

#[test]
fn consolidation_of_another_workbook_warns() {
    let bytes = replace_part(CONS_DEF, |s| s.replace(r#"<rangeSet i1="0" i2="0" ref"#, r#"<rangeSet i1="0" i2="0" r:id="rId9" ref"#));
    let (wb, report) = read_xlsx(&bytes).unwrap();
    assert_eq!(wb.sheet(1).unwrap().pivots.len(), 1, "only the scenario PivotTable");
    assert!(report.warnings.iter().any(|w| w.contains("another workbook")), "{:?}", report.warnings);
}

#[test]
fn cached_source_options_and_unsaved_scenario_records_count_round_trip() {
    let bytes = replace_part(SCEN_DEF, |s| {
        s.replace(
            r#"r:id="rId1" recordCount="2""#,
            r#"saveData="0" recordCount="2" refreshOnLoad="1" enableRefresh="0" invalid="1" upgradeOnRefresh="0" missingItemsLimit="18""#,
        )
    });
    let (wb, _) = read_xlsx(&bytes).unwrap();
    assert!(wb.sheet(1).unwrap().pivots[1].cached.as_ref().unwrap().records.is_none());
    let saved = write_xlsx(&wb).unwrap();
    let parts = unzip(&saved);
    let scenario = parts.values().find(|xml| xml.contains("type=\"scenario\"")).unwrap();
    for attr in [
        r#"saveData="0""#,
        r#"recordCount="2""#,
        r#"refreshOnLoad="1""#,
        r#"enableRefresh="0""#,
        r#"invalid="1""#,
        r#"upgradeOnRefresh="0""#,
        r#"missingItemsLimit="18""#,
    ] {
        assert!(scenario.contains(attr), "missing {attr}: {scenario}");
    }
    assert!(!scenario.contains("r:id="));
    assert_eq!(parts.keys().filter(|k| k.starts_with("xl/pivotCache/pivotCacheRecords")).count(), 1);
    let (back, _) = read_xlsx(&saved).unwrap();
    assert_eq!(wb.sheet(1).unwrap().pivots[1].cached, back.sheet(1).unwrap().pivots[1].cached);
}

#[test]
fn cached_date_and_number_with_identical_serials_keep_distinct_types() {
    let date = "2024-01-01T00:00:00";
    let bytes = replace_part(SCEN_DEF, |s| {
        let start = s.find("<cacheField name=\"res $B$5\"").unwrap();
        format!(
            r#"{}<cacheField name="res $B$5" numFmtId="14"><sharedItems containsString="0" containsNonDate="1" containsMixedTypes="1" containsDate="1" containsNumber="1" minValue="45292" maxValue="45292" minDate="{date}" maxDate="{date}" count="2"><d v="{date}"/><n v="45292"/></sharedItems></cacheField></cacheFields></pivotCacheDefinition>"#,
            &s[..start]
        )
    });
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let before = wb.sheet(1).unwrap().pivots[1].cached.as_ref().unwrap();
    assert_eq!(before.fields[2].items, [Value::number(45292.0), Value::number(45292.0)]);
    let saved = write_xlsx(&wb).unwrap();
    let parts = unzip(&saved);
    let scenario = parts.values().find(|xml| xml.contains("type=\"scenario\"")).unwrap();
    for token in [
        r#"numFmtId="14""#,
        r#"containsDate="1""#,
        r#"containsNonDate="1""#,
        r#"minDate="2024-01-01T00:00:00""#,
        r#"<d v="2024-01-01T00:00:00"/><n v="45292"/>"#,
    ] {
        assert!(scenario.contains(token), "missing {token}: {scenario}");
    }
    let records = parts.values().find(|xml| xml.contains("<pivotCacheRecords") && xml.contains("count=\"2\"")).unwrap();
    assert!(records.contains(r#"<r><x v="0"/><x v="0"/><x v="0"/></r><r><x v="1"/><x v="0"/><x v="1"/></r>"#), "{records}");
    let (back, _) = read_xlsx(&saved).unwrap();
    assert_eq!(Some(before), back.sheet(1).unwrap().pivots[1].cached.as_ref());
}

#[test]
fn malformed_or_unsupported_caches_leave_a_warning_and_keep_report_cells() {
    for (part, replace, by, warning) in [
        (CONS_REC, "count=\"3\"", "count=\"4294967295\"", "declared count"),
        (CONS_DEF, "recordCount=\"3\"", "recordCount=\"2\"", "declared count"),
        (CONS_REC, "<x v=\"2\"/>", "<x v=\"4294967295\"/>", "shared item"),
        (CONS_REC, "<x v=\"2\"/>", "", "one value per field"),
        (CONS_REC, "<x v=\"2\"/>", "<unknown/>", "invalid cache item"),
        (CONS_DEF, "name=\"Row\"", "name=\"Row\" formula=\"1\" databaseField=\"0\"", "grouped or calculated"),
        (CONS_DEF, "</sharedItems></cacheField>", "</sharedItems><fieldGroup/></cacheField>", "grouped or calculated"),
    ] {
        let bytes = replace_part(part, |s| s.replacen(replace, by, 1));
        let (wb, report) = read_xlsx(&bytes).unwrap();
        let sh = wb.sheet(1).unwrap();
        assert_eq!(sh.pivots.len(), 1, "{by}: {:?}", report.warnings);
        assert_eq!(sh.value(CellRef::parse("A4").unwrap()), t("Sum of Value"));
        assert!(report.warnings.iter().any(|w| w.contains(warning)), "{by}: {:?}", report.warnings);
    }
}

#[test]
fn scoped_consolidation_range_follows_renamed_sheet_and_xstring_escapes() {
    let (mut wb, _) = read_xlsx(&package()).unwrap();
    wb.names.push(DefinedName {
        name: "Taxes".into(),
        scope: Some(0),
        formula: "$D$1:$E$2".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    if let PivotCacheKind::Consolidation(c) = &mut wb.sheet_mut(1).unwrap().pivots[0].cached.as_mut().unwrap().kind {
        c.ranges[1].source = "Data!Taxes".into();
        c.pages[0][0] = "Page\u{1}name".into();
    }
    wb.sheet_mut(0).unwrap().name = "Source_x0041_ Data".into();
    wb.rewrite_references(&|_, e| gridcraft_formula::adjust::rename_sheet(e, "Data", "Source_x0041_ Data"));
    let bytes = write_xlsx(&wb).unwrap();
    let parts = unzip(&bytes);
    let cons = parts.values().find(|xml| xml.contains("type=\"consolidation\"")).unwrap();
    assert!(cons.contains(r#"name="Taxes" sheet="Source_x005F_x0041_ Data""#), "{cons}");
    assert!(cons.contains(r#"name="Page_x0001_name""#), "{cons}");
    let (back, _) = read_xlsx(&bytes).unwrap();
    let c = consolidation(&back.sheet(1).unwrap().pivots[0]);
    assert_eq!(c.ranges[1].source, "'Source_x0041_ Data'!Taxes");
    assert_eq!(c.pages[0][0], "Page\u{1}name");
}

/// Each broken records part warns once, saying what is wrong with it (a record that doesn't fit
/// the cache isn't reported as invalid XML), and the report cells stay as stored.
#[test]
fn broken_cache_records_warn_once_with_their_reason() {
    const CONS_REC_RELS: &str = "xl/pivotCache/_rels/pivotCacheDefinition1.xml.rels";
    for (part, from, to, reason) in [
        (CONS_REC_RELS, "/pivotCacheRecords\"", "/pivotTable\"", "relationship is missing or invalid"),
        (CONS_REC_RELS, "pivotCacheRecords1.xml", "absent.xml", "are missing or could not be read"),
        (CONS_REC, "<x v=\"2\"/>", "<n v=\"abc\"/>", "have an invalid cache item"),
        (CONS_REC, "<x v=\"2\"/>", "<b v=\"2\"/>", "have an invalid cache item"),
        (CONS_REC, "<x v=\"2\"/>", "<e v=\"#FOO!\"/>", "have an invalid cache item"),
        (CONS_REC, "<x v=\"2\"/>", "<d v=\"nonsense\"/>", "have an invalid cache item"),
        (CONS_REC, "<x v=\"2\"/>", "<x v=\"9\"/>", "name a shared item that isn't there"),
        (CONS_REC, "<x v=\"2\"/>", "<x v=\"2/>", "can't be read"),
    ] {
        let (wb, report) = read_xlsx(&replace_part(part, |s| s.replacen(from, to, 1))).unwrap();
        let warnings: Vec<&String> = report.warnings.iter().filter(|w| w.contains("PivotTable")).collect();
        assert_eq!(warnings.len(), 1, "{to}: {warnings:?}");
        assert!(warnings[0].contains(reason), "{to}: {warnings:?}");
        if reason != "can't be read" {
            assert!(!warnings[0].contains("invalid XML"), "{to}: {warnings:?}");
        }
        let sh = wb.sheet(1).unwrap();
        assert_eq!(sh.pivots.len(), 1, "{to}: only the scenario PivotTable");
        assert_eq!(sh.value(CellRef::parse("A4").unwrap()), t("Sum of Value"));
    }
}

/// The package with the "Data" sheet stored as `stored` (`sheet@name` text, so `_xHHHH_`
/// escapes are `ST_Xstring`), empty sheets named `extra` after "Report", and `defined_names`.
/// Both consolidation ranges name the stored spelling; with `named`, the second range is the
/// name `Taxes` scoped to that sheet instead of `D1:E2`.
fn renamed_data_sheet(stored: &str, extra: &[&str], defined_names: &str, named: bool) -> Vec<u8> {
    let sheets: String = extra.iter().enumerate().map(|(i, name)| format!(r#"<sheet name="{name}" sheetId="{}" r:id="rIdX{i}"/>"#, 10 + i)).collect();
    let rels: String =
        (0..extra.len()).map(|i| format!(r#"<Relationship Id="rIdX{i}" Type="{REL}/worksheet" Target="worksheets/extra{i}.xml"/>"#)).collect();
    let parts: Vec<(String, String)> =
        (0..extra.len()).map(|i| (format!("xl/worksheets/extra{i}.xml"), format!("<worksheet {NS}><sheetData/></worksheet>"))).collect();
    let range_set = |s: &str| {
        let s = s.replace(r#"sheet="Data""#, &format!(r#"sheet="{stored}""#));
        if named { s.replacen(r#"ref="D1:E2" sheet="#, r#"name="Taxes" sheet="#, 1) } else { s }
    };
    let workbook = |s: &str| {
        s.replacen(r#"name="Data""#, &format!(r#"name="{stored}""#), 1).replacen("</sheets>", &format!("{sheets}</sheets>{defined_names}"), 1)
    };
    replace_parts_adding(
        &mut [
            ("xl/workbook.xml", &mut |s: &str| workbook(s)),
            ("xl/_rels/workbook.xml.rels", &mut |s: &str| s.replacen("</Relationships>", &format!("{rels}</Relationships>"), 1)),
            (CONS_DEF, &mut |s: &str| range_set(s)),
        ],
        &parts,
    )
}

/// Reads `bytes`, whose "Data" sheet is read as `name`, and checks the consolidation's range
/// sources (`{sheet}` stands for `name` as a qualifier); then saves and reopens. The cache XML
/// names `name` (as `ST_Xstring`) in both range sets and never `stale`, and the reopened sources
/// are unchanged.
fn assert_sources_round_trip(bytes: &[u8], name: &str, sources: [&str; 2], stale: &str) {
    let qualifier = gridcraft_core::quote_sheet(name);
    let sources = sources.map(|s| s.replace("{sheet}", &qualifier));
    let ranges = |wb: &Workbook| consolidation(&wb.sheet(1).unwrap().pivots[0]).ranges.iter().map(|r| r.source.clone()).collect::<Vec<_>>();
    let (wb, report) = read_xlsx(bytes).unwrap();
    assert_eq!(wb.sheet(0).unwrap().name, name);
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable") || w.contains("#REF!")), "{:?}", report.warnings);
    assert_eq!(ranges(&wb), sources);
    let saved = write_xlsx(&wb).unwrap();
    let parts = unzip(&saved);
    let cons = parts.values().find(|xml| xml.contains("type=\"consolidation\"")).expect("a consolidation cache");
    let attr = format!(r#"sheet="{}""#, crate::xml::encode_xstring(name));
    assert_eq!(cons.matches(&attr).count(), 2, "{cons}");
    assert!(!cons.contains(stale), "{cons}");
    let (back, report) = read_xlsx(&saved).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("PivotTable")), "{:?}", report.warnings);
    assert_eq!(back.sheet(0).unwrap().name, name);
    assert_eq!(ranges(&back), sources);
}

/// `rangeSet@sheet` names one sheet, never a 3-D span: a range on the sheet stored as
/// `Jan:Feb` (repaired to `JanFeb`) follows the repair even though sheets `Jan` and `Feb` exist.
#[test]
fn consolidation_range_follows_repaired_sheet_name() {
    let bytes = renamed_data_sheet("Jan:Feb", &["Jan", "Feb"], "", false);
    assert_sources_round_trip(&bytes, "JanFeb", ["{sheet}!$A$1:$B$3", "{sheet}!$D$1:$E$2"], "Jan:Feb");
}

/// A consolidation source that is a name scoped to the sheet stored as `Jan:Feb` names that
/// sheet's repaired name.
#[test]
fn consolidation_scoped_name_follows_repaired_sheet_name() {
    let names = r#"<definedNames><definedName name="Taxes" localSheetId="0">$D$1:$E$2</definedName></definedNames>"#;
    let bytes = renamed_data_sheet("Jan:Feb", &["Jan", "Feb"], names, true);
    assert_sources_round_trip(&bytes, "JanFeb", ["{sheet}!$A$1:$B$3", "{sheet}!Taxes"], "Jan:Feb");
}

/// `rangeSet@sheet` is decoded once. The sheet stored as `_x005F_x0041__x0001_` reads as
/// `_x0041_` + U+0001 and is repaired to `_x0041_`; another sheet's stored spelling is `_x0041_`
/// (sheet `A`). The ranges stay on the repaired sheet, for a direct range and a scoped name.
#[test]
fn consolidation_sheet_is_decoded_once() {
    let names = r#"<definedNames><definedName name="Taxes" localSheetId="0">$D$1:$E$2</definedName></definedNames>"#;
    for (defined, named, second) in [("", false, "{sheet}!$D$1:$E$2"), (names, true, "{sheet}!Taxes")] {
        let bytes = renamed_data_sheet("_x005F_x0041__x0001_", &["_x0041_"], defined, named);
        assert_sources_round_trip(&bytes, "_x0041_", ["{sheet}!$A$1:$B$3", second], r#"sheet="A""#);
    }
}
