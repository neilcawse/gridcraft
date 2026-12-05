//! Integration-style tests: round trips, hand-written fixtures, hostile input and CSV.

/// Open test fixtures with the legacy (Windows) grid geometry regardless of the test host.
fn read_xlsx_legacy(bytes: &[u8]) -> Result<(gridcraft_model::Workbook, crate::ReadReport), crate::IoError> {
    crate::read::read_xlsx(bytes, crate::ReadOptions::default(), |_| gridcraft_model::Geometry::Legacy)
}

mod array_export;
mod cellmetadata;
mod chart_book_names;
mod chart_bool_default;
mod chart_combo_kinds;
mod chart_data_table;
mod chart_line_percent_stacked;
mod chart_number_format;
mod chart_read_tests;
mod chart_ref_offsets;
mod chart_style_roundtrip;
mod check_box_tests;
mod controls_tests;
mod csv_tests;
mod drop_down_tests;
mod encrypted_tests;
mod equation_tests;
mod extlist;
mod fixtures;
mod formulatext;
mod google_sheets_dummy;
mod ink_roundtrip;
mod literal_category_roundtrip;
mod locale_numfmt;
mod malformed;
mod multilevel_category_roundtrip;
mod note_box;
mod ods_format_tests;
mod ods_tests;
mod page_order;
mod passthrough_tests;
mod phonetic_tests;
mod pivot_other_sources;
mod pivot_tests;
mod rich_errors;
mod rich_text_tests;
mod richdata_tests;
mod roundtrip;
mod shape_text_rtl;
mod shared_media;
mod sheet_data_pin;
mod sheet_names;
mod smooth_roundtrip;
mod table_collisions;
mod table_slicers;
mod tablefilter;
mod theme_fonts;
mod trendline_roundtrip;
mod xls_dv_tests;
mod xls_style_tests;
mod xls_tests;
mod xlsb_tests;
mod zip_order;

use std::io::Write;

/// Builds a zip package from (name, content) pairs.
pub fn make_zip(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in parts {
        z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

pub const CT: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/></Types>"#;
pub const ROOT_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

/// A minimal one-sheet package with the given sheet XML body (inside `<worksheet>`), plus
/// optional extra parts and workbook relationships.
pub fn minimal(sheet_body: &str, extra_parts: &[(&str, &str)], wb_extra_rels: &str, wb_extra: &str) -> Vec<u8> {
    minimal_named("Data", sheet_body, extra_parts, wb_extra_rels, wb_extra)
}

fn minimal_named(name: &str, sheet_body: &str, extra_parts: &[(&str, &str)], wb_extra_rels: &str, wb_extra: &str) -> Vec<u8> {
    let wb = format!(
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{wb_extra}<sheets><sheet name="{name}" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>{wb_extra_rels}</Relationships>"#
    );
    let sheet = format!(
        r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{sheet_body}</worksheet>"#
    );
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes()),
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
    ];
    for (n, c) in extra_parts {
        parts.push((n, c.as_bytes()));
    }
    make_zip(&parts)
}

#[test]
fn transition_evaluation_survives_xlsx_round_trip() {
    for (properties, expected) in [("", false), (r#"<sheetPr transitionEvaluation="0"/>"#, false), (r#"<sheetPr transitionEvaluation="1"/>"#, true)] {
        let bytes = minimal(&format!("{properties}<sheetData/>"), &[], "", "");
        let (wb, _) = crate::read_xlsx(&bytes).unwrap();
        assert_eq!(wb.sheet(0).unwrap().transition_evaluation, expected);
        let (reopened, _) = crate::read_xlsx(&crate::write_xlsx(&wb).unwrap()).unwrap();
        assert_eq!(reopened.sheet(0).unwrap().transition_evaluation, expected);
    }
}

#[test]
/// Verifies that a cross-sheet `.xlsx` table slicer (`x15:tableSlicerCache`) imports cleanly without skipped-object warnings.
fn cross_sheet_table_slicer_imports_without_skipped_object_warning() -> Result<(), crate::IoError> {
    verify_cross_sheet_table_slicer(false)
}

#[test]
fn table_slicer_file_id_selects_the_second_duplicate_table() -> Result<(), crate::IoError> {
    verify_cross_sheet_table_slicer(true)
}

fn verify_cross_sheet_table_slicer(duplicate: bool) -> Result<(), crate::IoError> {
    let wb_xml = r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Dashboard" sheetId="1" r:id="rId1"/><sheet name="Tracker" sheetId="2" r:id="rId2"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.microsoft.com/office/2007/relationships/slicerCache" Target="slicerCaches/slicerCache1.xml"/></Relationships>"#;
    let sheet1 = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData/><drawing r:id="rId1"/></worksheet>"#;
    let sheet1_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2007/relationships/slicer" Target="../slicers/slicer1.xml"/></Relationships>"#;
    let drawing1 = r#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:sle="http://schemas.microsoft.com/office/drawing/2010/slicer"><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>10</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="10" name="Date for Slicer_1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/drawing/2010/slicer"><sle:slicer name="Date for Slicer_1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
    let slicer1 = r#"<?xml version="1.0"?><slicers xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><slicer name="Date for Slicer_1" cache="SlicerCache_Table_3_Col_36" caption="Date for Slicer" columnCount="2"/></slicers>"#;
    let slicer_cache1 = r#"<?xml version="1.0"?><slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main" name="SlicerCache_Table_3_Col_36" sourceName="Date for Slicer"><extLst><ext uri="{2F2917AC-EB37-4324-AD4E-5DD8C200BD13}"><x15:tableSlicerCache tableId="3" column="36"/></ext></extLst></slicerCacheDefinition>"#;
    let sheet2 = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Date for Slicer</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>2026-Q1</t></is></c></row><row r="3" hidden="1"><c r="A3" t="inlineStr"><is><t>2026-Q2</t></is></c></row></sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts></worksheet>"#;
    let sheet2_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table3.xml"/></Relationships>"#;
    let table3 = r#"<?xml version="1.0"?><table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="3" name="Table_3" displayName="Table_3" ref="A1:A3"><autoFilter ref="A1:A3"><filterColumn colId="0"><filters><filter val="2026-Q1"/></filters></filterColumn></autoFilter><tableColumns count="1"><tableColumn id="36" name="Date for Slicer"/></tableColumns></table>"#;
    let first = table3.replace("id=\"3\"", "id=\"2\"").replace("A1:A3", "C1:C3").replace("2026-Q1", "Other");
    let second = table3.replace("Table_3", "TABLE_3");
    let duplicate_sheet =
        sheet2.replace("count=\"1\"><tablePart r:id=\"rId1\"/>", "count=\"2\"><tablePart r:id=\"rId2\"/><tablePart r:id=\"rId1\"/>");
    let duplicate_rels = sheet2_rels.replace("</Relationships>", r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table2.xml"/></Relationships>"#);
    let table_parts = if duplicate { [duplicate_sheet.as_str(), duplicate_rels.as_str(), second.as_str()] } else { [sheet2, sheet2_rels, table3] };
    let zip = make_zip(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes()),
        ("xl/workbook.xml", wb_xml.as_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet1.as_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels.as_bytes()),
        ("xl/drawings/drawing1.xml", drawing1.as_bytes()),
        ("xl/slicers/slicer1.xml", slicer1.as_bytes()),
        ("xl/slicerCaches/slicerCache1.xml", slicer_cache1.as_bytes()),
        ("xl/worksheets/sheet2.xml", table_parts[0].as_bytes()),
        ("xl/worksheets/_rels/sheet2.xml.rels", table_parts[1].as_bytes()),
        ("xl/tables/table3.xml", table_parts[2].as_bytes()),
        ("xl/tables/table2.xml", first.as_bytes()),
    ]);
    if duplicate {
        let (workbook, _) = crate::read_xlsx(&zip)?;
        assert_eq!(workbook.table("Table_3"), Some((1, 0)));
        assert_eq!(workbook.table("TABLE_3_2"), Some((1, 1)));
        let source = workbook.sheets[0].slicers.first().map(|s| &s.source);
        assert!(matches!(source, Some(gridcraft_model::SlicerSource::Table { table, column, selected })
            if table == "TABLE_3_2" && column == "Date for Slicer" && selected.as_deref() == Some(&["2026-Q1".to_string()])));
        return Ok(());
    }
    let (wb, report) = crate::read_xlsx(&zip).unwrap();
    assert!(!report.warnings.iter().any(|w| w.contains("skipped")), "expected no skipped warnings, got: {:?}", report.warnings);
    assert_eq!(wb.sheets[0].slicers.len(), 1);
    let sl = &wb.sheets[0].slicers[0];
    assert_eq!(sl.caption, "Date for Slicer");
    assert_eq!(sl.columns, 2);
    let gridcraft_model::SlicerSource::Table { table, column, selected } = &sl.source else { panic!("expected table slicer") };
    assert_eq!(table, "Table_3");
    assert_eq!(column, "Date for Slicer");
    assert_eq!(selected.as_deref(), Some(&["2026-Q1".to_string()][..]));
    assert_eq!(sl.anchor.cell, gridcraft_core::CellRef::new(2, 1));
    assert!(sl.anchor.width > 0.0 && sl.anchor.height > 0.0);

    // 2. `sourceName` fallback when `<x15:tableSlicerCache>` is absent resolves the table and column by header name.
    let cache_by_source = r#"<?xml version="1.0"?><slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" name="SlicerCache_Table_3_Col_36" sourceName="Date for Slicer"/>"#;
    let zip_fallback = make_zip(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes()),
        ("xl/workbook.xml", wb_xml.as_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet1.as_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels.as_bytes()),
        ("xl/drawings/drawing1.xml", drawing1.as_bytes()),
        ("xl/slicers/slicer1.xml", slicer1.as_bytes()),
        ("xl/slicerCaches/slicerCache1.xml", cache_by_source.as_bytes()),
        ("xl/worksheets/sheet2.xml", sheet2.as_bytes()),
        ("xl/worksheets/_rels/sheet2.xml.rels", sheet2_rels.as_bytes()),
        ("xl/tables/table3.xml", table3.as_bytes()),
    ]);
    let (wb_fb, _) = crate::read_xlsx(&zip_fallback).unwrap();
    assert_eq!(wb_fb.sheets[0].slicers.len(), 1);
    let gridcraft_model::SlicerSource::Table { table, column, .. } = &wb_fb.sheets[0].slicers[0].source else { panic!("expected table slicer") };
    assert_eq!((table.as_str(), column.as_str()), ("Table_3", "Date for Slicer"));

    // 3. Negative cases: a missing cache, an unknown table/column, or a mismatched frame name when multiple slicer definitions exist attaches nothing.
    let slicer_two_defs = r#"<?xml version="1.0"?><slicers xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><slicer name="Other_1" cache="SlicerCache_Table_3_Col_36" caption="Other"/><slicer name="Other_2" cache="SlicerCache_Table_3_Col_36" caption="Other 2"/></slicers>"#;
    for (slicers_xml, cache_xml) in [
        (slicer_two_defs, slicer_cache1),
        (
            slicer1,
            r#"<?xml version="1.0"?><slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" name="UnrelatedCache" sourceName="MissingCol"/>"#,
        ),
        (
            slicer1,
            r#"<?xml version="1.0"?><slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" name="SlicerCache_Table_3_Col_36" sourceName="MissingCol"/>"#,
        ),
        (
            slicer1,
            r#"<?xml version="1.0"?><slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" name="SlicerCache_Table_3_Col_36" sourceName="Date for Slicer"><pivotTables><pivotTable tabId="1" name="PivotTable1"/></pivotTables><data><tabular data="1"/></data></slicerCacheDefinition>"#,
        ),
    ] {
        let zip_neg = make_zip(&[
            ("[Content_Types].xml", CT.as_bytes()),
            ("_rels/.rels", ROOT_RELS.as_bytes()),
            ("xl/workbook.xml", wb_xml.as_bytes()),
            ("xl/_rels/workbook.xml.rels", wb_rels.as_bytes()),
            ("xl/worksheets/sheet1.xml", sheet1.as_bytes()),
            ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels.as_bytes()),
            ("xl/drawings/drawing1.xml", drawing1.as_bytes()),
            ("xl/slicers/slicer1.xml", slicers_xml.as_bytes()),
            ("xl/slicerCaches/slicerCache1.xml", cache_xml.as_bytes()),
            ("xl/worksheets/sheet2.xml", sheet2.as_bytes()),
            ("xl/worksheets/_rels/sheet2.xml.rels", sheet2_rels.as_bytes()),
            ("xl/tables/table3.xml", table3.as_bytes()),
        ]);
        let (wb_neg, _) = crate::read_xlsx(&zip_neg).unwrap();
        assert!(wb_neg.sheets[0].slicers.is_empty(), "mismatched or unresolvable slicer must not attach");
    }
    Ok(())
}
