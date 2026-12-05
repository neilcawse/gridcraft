//! Table slicers (Excel 2013's `x15:tableSlicerCache`): written from the model and read back with
//! the same table binding, selection and geometry, through renames and X17's name repair.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::*;

use super::{CT, ROOT_RELS, make_zip};
use crate::read_xlsx;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn unzip(bytes: &[u8]) -> Result<BTreeMap<String, String>, Box<dyn std::error::Error>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut parts = BTreeMap::new();
    for i in 0..archive.len() {
        let mut f = archive.by_index(i)?;
        let mut text = String::new();
        if f.read_to_string(&mut text).is_ok() {
            parts.insert(f.name()?.into_owned(), text);
        }
    }
    Ok(parts)
}

fn save(wb: &Workbook) -> Result<(Vec<u8>, Vec<String>), Box<dyn std::error::Error>> {
    let (bytes, report) = crate::write::write_xlsx_named_with(wb, crate::XlsxKind::Workbook, None, Default::default())?;
    Ok((bytes, report.warnings))
}

fn column(name: &str) -> TableColumn {
    TableColumn { name: name.into(), totals: TotalsFn::None, totals_label: None, formula: None, unique_name: None, query_field_id: None, xml: None }
}

/// "Data" holds table "Sales" (A1:C5: Amount, Region, Channel) with Region filtered to East and
/// West, as the engine applies a table slicer's selection (the sheet's AutoFilter over the table);
/// "Dash" holds a slicer on Sales[Region] with that selection.
fn workbook() -> Workbook {
    let mut wb = Workbook::new();
    let mut data = Sheet::new("Data");
    let rows = [["Amount", "Region", "Channel"], ["10", "East", "Web"], ["20", "West", "Store"], ["30", "North", "Web"], ["40", "East", "Store"]];
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            let value = v.parse::<f64>().map(Value::Number).unwrap_or_else(|_| Value::text(*v));
            data.set_value(CellRef::new(r as u32, c as u32), value);
        }
    }
    let range = RangeRef::new(CellRef::new(0, 0), CellRef::new(4, 2));
    data.tables.push(Table {
        id: 1,
        name: "Sales".into(),
        xlsx_name: None,
        range,
        header_row: true,
        totals_row: false,
        columns: vec![column("Amount"), column("Region"), column("Channel")],
        style: "TableStyleMedium2".into(),
        banded_rows: true,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: true,
        filter: vec![],
        table_type: None,
        connection_id: None,
        uid: Default::default(),
        query_table: None,
    });
    let selected = vec!["East".to_string(), "West".to_string()];
    data.autofilter =
        Some(AutoFilter { range, criteria: vec![(1, FilterCriterion::Values { values: selected.clone(), blanks: false, identities: vec![] })] });
    let mut dash = Sheet::new("Dash");
    dash.slicers.push(Slicer {
        id: 7,
        source: SlicerSource::Table { table: "Sales".into(), column: "Region".into(), selected: Some(selected) },
        caption: "Pick a region".into(),
        anchor: Anchor { cell: CellRef::new(2, 3), dx: 4.0, dy: 2.0, width: 180.0, height: 220.0, mode: AnchorMode::default() },
        columns: 2,
        name: "Region 1".into(),
        style: "SlicerStyleDark2".into(),
        row_height: Some(30.0),
        imported_cache: Default::default(),
    });
    wb.sheets = vec![Arc::new(data), Arc::new(dash)];
    wb
}

#[test]
fn totals_filter_refs_repair_only_the_stale_active_filter() -> TestResult {
    let mut wb = workbook();
    let data = wb.sheet_mut(0).ok_or("source sheet")?;
    data.tables[0].range.end.row = 5;
    data.tables[0].totals_row = true;
    data.set_value(CellRef::new(5, 0), Value::text("Total"));
    data.rows.entry(3).or_default().hidden = true;
    data.rows.entry(5).or_default().hidden = true;
    let mut parts = unzip(&save(&wb)?.0)?;
    let table = parts.remove("xl/tables/table1.xml").ok_or("table part")?;
    let sheet = parts.remove("xl/worksheets/sheet1.xml").ok_or("sheet part")?;
    let start = table.find("<autoFilter").ok_or("table filter")?;
    let end = table.find("</autoFilter>").ok_or("table filter end")? + "</autoFilter>".len();
    let stale = table[start..end].replace("A1:C5", "A1:C6");

    for (table, sheet, totals_hidden) in [
        (table.clone(), sheet.clone(), true), // valid ref: an explicitly hidden row stays hidden
        (table.replace(&table[start..end], &stale), sheet.clone(), false),
        (
            format!("{}<autoFilter ref=\"A1:C5\"/>{}", &table[..start], &table[end..]),
            sheet.replace("<tableParts", &format!("{stale}<tableParts")),
            false,
        ),
    ] {
        let mut entries: Vec<_> = parts.iter().map(|(k, v)| (k.as_str(), v.as_bytes())).collect();
        entries.extend([("xl/worksheets/sheet1.xml", sheet.as_bytes()), ("xl/tables/table1.xml", table.as_bytes())]);
        let (back, _) = read_xlsx(&make_zip(&entries))?;
        assert!(back.sheets[0].is_row_filtered(3));
        assert_eq!(back.sheets[0].is_row_hidden(5), totals_hidden);
        assert!(!back.sheets[0].is_row_filtered(5));
        let saved = unzip(&save(&back)?.0)?;
        assert!(saved["xl/tables/table1.xml"].contains("<autoFilter ref=\"A1:C5\">"));
    }
    Ok(())
}

fn assert_same_slicer(a: &Slicer, b: &Slicer) {
    assert_eq!((&b.source, &b.caption, b.columns, &b.name, &b.style), (&a.source, &a.caption, a.columns, &a.name, &a.style));
    assert_eq!(b.anchor.cell, a.anchor.cell);
    for (x, y) in [(a.anchor.dx, b.anchor.dx), (a.anchor.dy, b.anchor.dy), (a.anchor.width, b.anchor.width), (a.anchor.height, b.anchor.height)] {
        assert!((x - y).abs() < 1.0, "{:?} vs {:?}", a.anchor, b.anchor);
    }
    assert!(b.row_height.zip(a.row_height).is_some_and(|(x, y)| (x - y).abs() < 1.0), "{:?} vs {:?}", a.row_height, b.row_height);
}

#[test]
fn table_slicer_round_trips_binding_selection_and_geometry() -> TestResult {
    let wb = workbook();
    let (bytes, warnings) = save(&wb)?;
    assert!(warnings.is_empty(), "{warnings:?}");
    let parts = unzip(&bytes)?;
    let part = |k: &str| parts.get(k).cloned().ok_or_else(|| format!("missing {k}: {:?}", parts.keys().collect::<Vec<_>>()));
    // The cache names the table and column by the ids they are written with.
    let table = part("xl/tables/table1.xml")?;
    assert!(table.contains(" id=\"1\" name=\"Sales\"") && table.contains("<tableColumn id=\"2\" name=\"Region\""), "{table}");
    let cache = part("xl/slicerCaches/slicerCache1.xml")?;
    assert!(cache.contains("name=\"Slicer_Region\" sourceName=\"Region\""), "{cache}");
    assert!(cache.contains("<x:ext uri=\"{2F2917AC-EB37-4324-AD4E-5DD8C200BD13}\""), "{cache}");
    assert!(cache.contains("<x15:tableSlicerCache tableId=\"1\" column=\"2\"/>"), "{cache}");
    assert!(!cache.contains("pivotTables") && !cache.contains("<data>"), "{cache}");
    let book = part("xl/workbook.xml")?;
    assert!(book.contains("{46BE6895-7355-4a93-B00E-2C351335B9C9}") && book.contains("<x15:slicerCaches"), "{book}");
    assert!(!book.contains("{BBE1A952-AA13-448e-AADC-164F8A28A991}"), "a table slicer cache is not listed as a PivotTable one: {book}");
    assert!(book.contains("<definedName name=\"Slicer_Region\">#N/A</definedName>"), "{book}");
    let book_rels = part("xl/_rels/workbook.xml.rels")?;
    assert!(book_rels.contains("relationships/slicerCache\" Target=\"slicerCaches/slicerCache1.xml\""), "{book_rels}");
    let dash = part("xl/worksheets/sheet2.xml")?;
    assert!(dash.contains("{3A4CF648-6AED-40f4-86FF-DC5316D8AED3}") && dash.contains("<x14:slicerList"), "{dash}");
    assert!(!dash.contains("{A8765BA9-456A-4dab-B4F3-ACF838C121DE}"), "{dash}");
    let slicer = part("xl/slicers/slicer1.xml")?;
    assert!(
        slicer.contains("name=\"Region 1\" cache=\"Slicer_Region\" caption=\"Pick a region\" columnCount=\"2\" style=\"SlicerStyleDark2\""),
        "{slicer}"
    );
    let ct = part("[Content_Types].xml")?;
    assert!(ct.contains("/xl/slicers/slicer1.xml") && ct.contains("/xl/slicerCaches/slicerCache1.xml"), "{ct}");
    let drawing = parts.iter().find(|(k, v)| k.starts_with("xl/drawings/drawing") && v.contains("sle:slicer")).map(|(_, v)| v).ok_or("frame")?;
    assert!(drawing.contains("Requires=\"sle15\"") && drawing.contains("name=\"Region 1\"") && drawing.contains("mc:Fallback"), "{drawing}");
    // The selection is the table's filter on the column.
    assert!(table.contains("<filterColumn colId=\"1\">") && table.contains("val=\"East\"") && table.contains("val=\"West\""), "{table}");

    let (back, report) = read_xlsx(&bytes)?;
    assert!(report.warnings.iter().all(|w| !w.contains("slicer")), "{:?}", report.warnings);
    assert_eq!(back.sheets[1].slicers.len(), 1);
    assert_same_slicer(&wb.sheets[1].slicers[0], &back.sheets[1].slicers[0]);
    assert_eq!(back.sheets[1].slicers[0].imported_cache.name, "Slicer_Region");

    // A second save keeps the cache's name and marker (written once) and the slicer.
    let (again, warnings) = save(&back)?;
    assert!(warnings.is_empty(), "{warnings:?}");
    let parts = unzip(&again)?;
    let book = parts.get("xl/workbook.xml").ok_or("workbook")?;
    assert_eq!(book.matches("name=\"Slicer_Region\"").count(), 1, "{book}");
    let (third, _) = read_xlsx(&again)?;
    assert_same_slicer(&wb.sheets[1].slicers[0], &third.sheets[1].slicers[0]);
    Ok(())
}

/// Two table slicer parts that name the same drawing frame share the ID reserved for that frame:
/// only the first slicer takes it, so no two objects in the workbook have one ID.
#[test]
fn table_slicers_sharing_a_frame_name_keep_distinct_ids() -> TestResult {
    let mut wb = workbook();
    let dash = Arc::make_mut(&mut wb.sheets[1]);
    let mut twin = dash.slicers[0].clone();
    twin.id = 8;
    dash.slicers.push(twin);
    let (bytes, _) = save(&wb)?;
    // The writer names the twin "Region 1 2"; its slicer part is renamed back to the first
    // frame's name, leaving its own frame without a slicer.
    let mut parts = unzip(&bytes)?;
    let slicer = parts.get_mut("xl/slicers/slicer1.xml").ok_or("slicer part")?;
    assert_eq!(slicer.matches("<slicer name=\"Region 1 2\"").count(), 1, "{slicer}");
    *slicer = slicer.replace("<slicer name=\"Region 1 2\"", "<slicer name=\"Region 1\"");
    let parts: Vec<(&str, &[u8])> = parts.iter().map(|(k, v)| (k.as_str(), v.as_bytes())).collect();
    let (back, report) = read_xlsx(&make_zip(&parts))?;
    let ids: Vec<u32> = back.sheets.iter().flat_map(|s| s.slicers.iter().map(|sl| sl.id)).collect();
    assert_eq!(ids.len(), 1, "{ids:?}");
    assert!(report.warnings.iter().any(|w| w.contains("\"Region 1 2\" has no slicer part")), "{:?}", report.warnings);
    Ok(())
}

/// A slicer part whose XML is damaged is skipped with its slicers, and warned about once. The
/// slicer names are in the part, so on a sheet without a drawing frame the warning names the part;
/// with the frame, the frame's warning names the slicer and is the only one.
#[test]
fn an_unreadable_slicer_part_warns_once_with_or_without_its_frame() -> TestResult {
    let (bytes, _) = save(&workbook())?;
    let mut parts = unzip(&bytes)?;
    parts.insert("xl/slicers/slicer1.xml".into(), "<slicers><slicer name=\"Region 1\" cache=\"Slicer_Region\"".into());
    let dash = parts.get("xl/worksheets/sheet2.xml").cloned().ok_or("slicer sheet")?;
    let start = dash.find("<drawing ").ok_or("drawing element")?;
    let end = start + dash[start..].find("/>").ok_or("drawing element end")? + "/>".len();
    let frameless = format!("{}{}", &dash[..start], &dash[end..]);
    for (framed, sheet) in [(true, dash), (false, frameless)] {
        parts.insert("xl/worksheets/sheet2.xml".into(), sheet);
        let entries: Vec<(&str, &[u8])> = parts.iter().map(|(k, v)| (k.as_str(), v.as_bytes())).collect();
        let (back, report) = read_xlsx(&make_zip(&entries))?;
        assert!(back.sheets[1].slicers.is_empty(), "framed: {framed}");
        let about: Vec<&String> = report.warnings.iter().filter(|w| w.contains("slicer1.xml") || w.contains("Region 1")).collect();
        assert_eq!(about.len(), 1, "framed: {framed}: {:?}", report.warnings);
        if framed {
            assert_eq!(about[0], "slicer \"Region 1\" has no slicer part and was skipped on sheet \"Dash\"");
        } else {
            assert!(about[0].starts_with("slicer part xl/slicers/slicer1.xml on sheet \"Dash\" could not be read ("), "{about:?}");
            assert_eq!(about[0].matches("slicer1.xml").count(), 1, "{about:?}");
            assert!(about[0].ends_with("; its slicers were skipped"), "{about:?}");
        }
    }
    Ok(())
}

/// Two relationships to the same missing part must not outvote its one drawing frame.
#[test]
fn aliases_to_one_missing_slicer_part_do_not_hide_its_frame() -> TestResult {
    let (bytes, _) = save(&workbook())?;
    let mut parts = unzip(&bytes)?;
    parts.remove("xl/slicers/slicer1.xml").ok_or("slicer part")?;
    let rels = parts.get_mut("xl/worksheets/_rels/sheet2.xml.rels").ok_or("slicer sheet relationships")?;
    *rels = rels.replace(
        "</Relationships>",
        r#"<Relationship Id="alias" Type="http://schemas.microsoft.com/office/2007/relationships/slicer" Target="../slicers/slicer1.xml"/></Relationships>"#,
    );
    let entries: Vec<_> = parts.iter().map(|(p, x)| (p.as_str(), x.as_bytes())).collect();
    let (back, report) = read_xlsx(&make_zip(&entries))?;
    assert!(back.sheets[1].slicers.is_empty());
    let about: Vec<_> = report.warnings.iter().filter(|w| w.contains("slicer1.xml") || w.contains("Region 1")).collect();
    assert_eq!(about, ["slicer \"Region 1\" has no slicer part and was skipped on sheet \"Dash\""], "{:?}", report.warnings);
    Ok(())
}

/// An unmatched frame doesn't identify a broken part on a sheet with several targets. Report
/// the unreadable part and list the frame without assigning it to that part.
#[test]
fn ambiguous_unreadable_slicer_parts_name_each_part_and_unmatched_frame() -> TestResult {
    let (bytes, _) = save(&workbook())?;
    let mut parts = unzip(&bytes)?;
    // A readable, empty slicer part plus one frame whose ownership is unknown.
    parts.insert("xl/slicers/slicer1.xml".into(), "<slicers/>".into());
    let rels = parts.get_mut("xl/worksheets/_rels/sheet2.xml.rels").ok_or("slicer sheet relationships")?;
    *rels = rels.replace(
        "</Relationships>",
        r#"<Relationship Id="missing" Type="http://schemas.microsoft.com/office/2007/relationships/slicer" Target="../slicers/slicer2.xml"/></Relationships>"#,
    );
    let entries: Vec<_> = parts.iter().map(|(p, x)| (p.as_str(), x.as_bytes())).collect();
    let (_, report) = read_xlsx(&make_zip(&entries))?;
    let about: Vec<_> = report.warnings.iter().filter(|w| w.contains("slicer2.xml") || w.contains("Region 1")).collect();
    assert_eq!(about.len(), 1, "{:?}", report.warnings);
    assert!(about[0].contains("slicer2.xml") && about[0].contains("Region 1"), "{about:?}");
    Ok(())
}

#[test]
fn renamed_table_keeps_its_slicer() -> TestResult {
    let mut wb = workbook();
    wb.rename_table(0, 0, "Revenue");
    let SlicerSource::Table { table, .. } = &wb.sheets[1].slicers[0].source else { return Err("table slicer".into()) };
    assert_eq!(table, "Revenue");
    let (bytes, warnings) = save(&wb)?;
    assert!(warnings.is_empty(), "{warnings:?}");
    let (back, _) = read_xlsx(&bytes)?;
    assert_same_slicer(&wb.sheets[1].slicers[0], &back.sheets[1].slicers[0]);
    Ok(())
}

/// X17 renames a table that shares a defined name's spelling on save: the slicer follows the
/// written name, and the cache keeps naming it by id.
#[test]
fn table_repaired_on_save_keeps_its_slicer() -> TestResult {
    let mut wb = workbook();
    wb.names.push(DefinedName {
        name: "SALES".into(),
        scope: None,
        formula: "Data!$H$1".into(),
        comment: String::new(),
        hidden: false,
        uid: Default::default(),
        legacy_grid: false,
    });
    let (bytes, warnings) = save(&wb)?;
    assert!(warnings.iter().any(|w| w.contains("was renamed")), "{warnings:?}");
    assert!(warnings.iter().all(|w| !w.contains("slicer")), "{warnings:?}");
    let (back, _) = read_xlsx(&bytes)?;
    let renamed = back.sheets[0].tables[0].name.clone();
    assert_ne!(renamed.to_ascii_lowercase(), "sales");
    let SlicerSource::Table { table, column, selected } = &back.sheets[1].slicers[0].source else { return Err("table slicer".into()) };
    assert_eq!((table.as_str(), column.as_str()), (renamed.as_str(), "Region"));
    assert_eq!(selected.as_deref(), Some(&["East".to_string(), "West".to_string()][..]));
    Ok(())
}

#[test]
fn slicer_without_its_table_or_column_is_dropped_with_a_warning() -> TestResult {
    let removed_table = {
        let mut wb = workbook();
        Arc::make_mut(&mut wb.sheets[0]).tables.clear();
        wb
    };
    let removed_column = {
        let mut wb = workbook();
        if let SlicerSource::Table { column, .. } = &mut Arc::make_mut(&mut wb.sheets[1]).slicers[0].source {
            *column = "Country".into();
        }
        wb
    };
    for (wb, expected) in [
        (removed_table, "slicer \"Region 1\" was dropped because its table \"Sales\" is not in the saved workbook"),
        (removed_column, "slicer \"Region 1\" was dropped because table \"Sales\" has no column \"Country\""),
    ] {
        let (bytes, warnings) = save(&wb)?;
        assert_eq!(warnings.iter().filter(|w| w.contains("slicer")).collect::<Vec<_>>(), [expected]);
        let parts = unzip(&bytes)?;
        assert!(parts.keys().all(|k| !k.contains("slicer")), "{:?}", parts.keys().collect::<Vec<_>>());
        for (k, v) in &parts {
            assert!(!v.contains("slicer") && !v.contains("Slicer_"), "{k} still names a slicer: {v}");
        }
        let (back, report) = read_xlsx(&bytes)?;
        assert!(back.sheets.iter().all(|s| s.slicers.is_empty()));
        assert!(report.warnings.iter().all(|w| !w.contains("slicer")), "{:?}", report.warnings);
    }
    Ok(())
}

/// At the file boundary a table outranks an imported cache name the file gave no marker: the table
/// keeps its spelling, which formulas may use, and the cache is written under another name.
#[test]
fn a_table_keeps_its_name_over_a_markerless_imported_cache() -> TestResult {
    let mut wb = workbook();
    wb.sheet_mut(0).ok_or("data")?.tables[0].name = "Slicer_Region".into();
    let sl = &mut wb.sheet_mut(1).ok_or("dash")?.slicers[0];
    sl.source = SlicerSource::Table { table: "Slicer_Region".into(), column: "Region".into(), selected: None };
    sl.imported_cache = SlicerCacheOrigin { name: "SLICER_REGION".into(), marker: None, table_items: None };
    let (bytes, warnings) = save(&wb)?;
    assert!(warnings.is_empty(), "{warnings:?}");
    let parts = unzip(&bytes)?;
    let part = |k: &str| parts.get(k).cloned().ok_or_else(|| format!("missing {k}"));
    assert!(part("xl/tables/table1.xml")?.contains(" name=\"Slicer_Region\" displayName=\"Slicer_Region\""));
    let cache = part("xl/slicerCaches/slicerCache1.xml")?;
    let name = cache.split(" name=\"").nth(1).and_then(|s| s.split('"').next()).ok_or("cache name")?;
    assert!(!name.eq_ignore_ascii_case("Slicer_Region"), "{cache}");
    assert!(part("xl/workbook.xml")?.contains(&format!("<definedName name=\"{name}\">#N/A</definedName>")));
    let (back, report) = read_xlsx(&bytes)?;
    assert!(!report.warnings.iter().any(|w| w.contains("was renamed")), "{:?}", report.warnings);
    assert_eq!(back.table("Slicer_Region"), Some((0, 0)));
    assert_eq!(back.sheets[1].slicers[0].imported_cache.name, name);
    Ok(())
}

#[test]
fn empty_table_drops_its_slicer_but_preserves_imported_marker() -> TestResult {
    let (mut wb, _) = read_xlsx(&save(&workbook())?.0)?;
    let cache_name = wb.sheets[1].slicers[0].imported_cache.name.clone();
    let marker = wb.names.iter().find(|n| n.name == cache_name).ok_or("imported marker")?.clone();
    for (range, totals) in [("A1:C1", false), ("A1:C2", true)] {
        let table = &mut wb.sheet_mut(0).ok_or("source sheet")?.tables[0];
        table.range = RangeRef::parse(range).ok_or("test range")?;
        table.totals_row = totals;
        let (bytes, warnings) = save(&wb)?;
        let parts = unzip(&bytes)?;
        assert!(parts.contains_key("xl/tables/table1.xml"));
        assert!(parts.keys().all(|k| !k.contains("slicer")));
        assert!(parts.values().all(|xml| !xml.contains("slicerList") && !xml.contains("slicerCaches") && !xml.contains("sle:slicer")));
        assert!(warnings.iter().any(|w| w.contains("slicer \"Region 1\"") && w.contains("no data rows")), "{warnings:?}");
        let (back, _) = read_xlsx(&bytes)?;
        assert!(back.names.contains(&marker));
        assert!(back.sheets[1].slicers.is_empty());
    }
    Ok(())
}

/// A file's table slicer keeps its cache name, its marker (written once, with its attributes) and
/// the cache's item options, and is bound by file id even when another table has a column of the
/// same name.
#[test]
fn imported_table_slicer_keeps_its_cache() -> TestResult {
    let book = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets><definedNames><definedName name="Slicer_Status" hidden="1">#N/A</definedName></definedNames><extLst><ext uri="{46BE6895-7355-4a93-B00E-2C351335B9C9}" xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main"><x15:slicerCaches xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:slicerCache r:id="rId2"/></x15:slicerCaches></ext></extLst></workbook>"#;
    let book_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2007/relationships/slicerCache" Target="slicerCaches/slicerCache1.xml"/></Relationships>"#;
    let sheet = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Status</t></is></c><c r="C1" t="inlineStr"><is><t>Status</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Open</t></is></c><c r="C2" t="inlineStr"><is><t>Done</t></is></c></row></sheetData><drawing r:id="rId1"/><tableParts count="2"><tablePart r:id="rId2"/><tablePart r:id="rId3"/></tableParts><extLst><ext uri="{3A4CF648-6AED-40f4-86FF-DC5316D8AED3}" xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main"><x14:slicerList xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:slicer r:id="rId4"/></x14:slicerList></ext></extLst></worksheet>"#;
    let sheet_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table2.xml"/><Relationship Id="rId4" Type="http://schemas.microsoft.com/office/2007/relationships/slicer" Target="../slicers/slicer1.xml"/></Relationships>"#;
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>7</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>12</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:sle15="http://schemas.microsoft.com/office/drawing/2012/slicer"><mc:Choice Requires="sle15"><xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Status"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/drawing/2010/slicer"><sle:slicer xmlns:sle="http://schemas.microsoft.com/office/drawing/2010/slicer" name="Status"/></a:graphicData></a:graphic></xdr:graphicFrame></mc:Choice><mc:Fallback/></mc:AlternateContent><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
    let table = |id: u32, name: &str, r: &str| {
        format!(
            r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="{id}" name="{name}" displayName="{name}" ref="{r}"><autoFilter ref="{r}"/><tableColumns count="1"><tableColumn id="5" name="Status"/></tableColumns></table>"#
        )
    };
    let slicer = r#"<slicers xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><slicer name="Status" cache="Slicer_Status" caption="Status" rowHeight="241300"/></slicers>"#;
    let cache = r#"<slicerCacheDefinition xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="Slicer_Status" sourceName="Status"><extLst><x:ext uri="{2F2917AC-EB37-4324-AD4E-5DD8C200BD13}" xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main"><x15:tableSlicerCache tableId="9" column="5" sortOrder="descending" customListSort="0" crossFilter="none"/></x:ext></extLst></slicerCacheDefinition>"#;
    let (first, second) = (table(4, "Open", "A1:A2"), table(9, "Done", "C1:C2"));
    let package = |second: &str, cache: &str| {
        let sheet = if second.contains("name=\"Other\"") {
            sheet.replace(r#"r="C1" t="inlineStr"><is><t>Status"#, r#"r="C1" t="inlineStr"><is><t>Other"#)
        } else {
            sheet.to_owned()
        };
        make_zip(&[
            ("[Content_Types].xml", CT.as_bytes()),
            ("_rels/.rels", ROOT_RELS.as_bytes()),
            ("xl/workbook.xml", book.as_bytes()),
            ("xl/_rels/workbook.xml.rels", book_rels.as_bytes()),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels.as_bytes()),
            ("xl/drawings/drawing1.xml", drawing.as_bytes()),
            ("xl/tables/table1.xml", first.as_bytes()),
            ("xl/tables/table2.xml", second.as_bytes()),
            ("xl/slicers/slicer1.xml", slicer.as_bytes()),
            ("xl/slicerCaches/slicerCache1.xml", cache.as_bytes()),
        ])
    };
    let mut mismatches = Vec::new();
    for (second, cache, target) in [
        (second.clone(), cache.replace("column=\"5\"", "column=\"77\""), Some("Done")),
        (second.replace("name=\"Status\"", "name=\"Other\""), cache.replace("column=\"5\"", "column=\"77\""), None),
        (second.clone(), cache.replace("tableId=\"9\"", "tableId=\"77\""), None),
        (second.replace("name=\"Status\"", "name=\"Other\""), cache.replace("tableId=\"9\"", "tableId=\"invalid\""), None),
        (second.clone(), cache.replace(" tableId=\"9\"", ""), None),
        (second.replace("name=\"Status\"", "name=\"Other\""), cache.replace(" tableId=\"9\"", ""), Some("Open")),
    ] {
        let (wb, report) = read_xlsx(&package(&second, &cache))?;
        let actual = wb.sheets[0].slicers.first().and_then(|s| match &s.source {
            SlicerSource::Table { table, .. } => Some(table.as_str()),
            _ => None,
        });
        let warned = report.warnings.iter().any(|w| w.contains("table column could not be found"));
        if actual != target || warned != target.is_none() {
            mismatches.push(format!("expected {target:?}, got {actual:?} with warnings {:?}: {cache}", report.warnings));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    let file = package(&second, cache);
    let (wb, report) = read_xlsx(&file)?;
    assert!(report.warnings.iter().all(|w| !w.contains("slicer")), "{:?}", report.warnings);
    let sl = wb.sheets[0].slicers.first().ok_or("slicer")?;
    assert!(matches!(&sl.source, SlicerSource::Table { table, column, selected: None } if table == "Done" && column == "Status"), "{:?}", sl.source);
    assert_eq!((sl.name.as_str(), sl.imported_cache.name.as_str()), ("Status", "Slicer_Status"));

    let (bytes, warnings) = save(&wb)?;
    assert!(warnings.is_empty(), "{warnings:?}");
    let parts = unzip(&bytes)?;
    let book = parts.get("xl/workbook.xml").ok_or("workbook")?;
    assert_eq!(book.matches("name=\"Slicer_Status\"").count(), 1, "{book}");
    assert!(book.contains("<definedName name=\"Slicer_Status\" hidden=\"1\">#N/A</definedName>"), "{book}");
    let cache = parts.get("xl/slicerCaches/slicerCache1.xml").ok_or("cache")?;
    // "Done" is the second table written.
    assert!(cache.contains("name=\"Slicer_Status\" sourceName=\"Status\""), "{cache}");
    assert!(cache.contains("tableId=\"2\" column=\"1\" sortOrder=\"descending\" customListSort=\"0\" crossFilter=\"none\""), "{cache}");
    let (back, _) = read_xlsx(&bytes)?;
    let again = back.sheets[0].slicers.first().ok_or("slicer")?;
    assert_eq!(again.source, sl.source);
    assert_eq!(again.imported_cache.table_items, sl.imported_cache.table_items);
    Ok(())
}

const SHEET_TABLE_SLICERS: &str = "{3A4CF648-6AED-40f4-86FF-DC5316D8AED3}";
const WB_TABLE_SLICER_CACHES: &str = "{46BE6895-7355-4a93-B00E-2C351335B9C9}";

/// The read warnings that name dropped extensions.
fn dropped_extensions(warnings: &[String]) -> Vec<&String> {
    warnings.iter().filter(|w| w.contains("Excel extension")).collect()
}

/// The x15 table slicer lists are written from the model, so opening a file that has them reports
/// nothing dropped, and the slicer they list survives a save and a second open.
#[test]
fn table_slicer_lists_open_without_a_dropped_extension_warning() -> TestResult {
    let wb = workbook();
    let (bytes, _) = save(&wb)?;
    let parts = unzip(&bytes)?;
    assert!(parts.get("xl/worksheets/sheet2.xml").is_some_and(|x| x.contains(SHEET_TABLE_SLICERS)), "the sheet lists its table slicers");
    assert!(parts.get("xl/workbook.xml").is_some_and(|x| x.contains(WB_TABLE_SLICER_CACHES)), "the workbook lists the caches");
    let (back, report) = read_xlsx(&bytes)?;
    assert!(dropped_extensions(&report.warnings).is_empty(), "{:?}", report.warnings);
    assert_same_slicer(&wb.sheets[1].slicers[0], &back.sheets[1].slicers[0]);
    let (again, _) = save(&back)?;
    let (third, report) = read_xlsx(&again)?;
    assert!(dropped_extensions(&report.warnings).is_empty(), "{:?}", report.warnings);
    assert_eq!(third.sheets[1].slicers.len(), 1);
    assert_same_slicer(&wb.sheets[1].slicers[0], &third.sheets[1].slicers[0]);
    Ok(())
}

/// An unknown extension beside the table slicer lists still warns, naming only itself; so does a
/// table slicer list holding more or less than the slicer writer regenerates (other content,
/// another attribute, an id naming no slicer part or cache, or no ids), naming the list too.
#[test]
fn unknown_extensions_beside_table_slicer_lists_still_warn() -> TestResult {
    let mut parts = unzip(&save(&workbook())?.0)?;
    let unknown = "{00000000-1111-2222-3333-444444444444}";
    let other = format!(r#"<ext uri="{unknown}" xmlns:u="urn:example"><u:thing a="1"/></ext></extLst>"#);
    for part in ["xl/worksheets/sheet2.xml", "xl/workbook.xml"] {
        let x = parts.get_mut(part).ok_or(part)?;
        assert_eq!(x.matches("</extLst>").count(), 1, "{x}");
        *x = x.replace("</extLst>", &other);
    }
    let open = |parts: &BTreeMap<String, String>| read_xlsx(&make_zip(&parts.iter().map(|(k, v)| (k.as_str(), v.as_bytes())).collect::<Vec<_>>()));
    let (back, report) = open(&parts)?;
    let dropped = dropped_extensions(&report.warnings);
    assert_eq!(dropped.len(), 2, "one per owner: {:?}", report.warnings);
    for owner in ["sheet \"Dash\"", "the workbook"] {
        let w = format!("{owner}: 1 Excel extension GridCraft does not model was dropped ({unknown})");
        assert!(dropped.iter().any(|d| **d == w), "{w} in {:?}", report.warnings);
    }
    assert_eq!(back.sheets[1].slicers.len(), 1);

    // What the writer doesn't regenerate, in the lists themselves.
    let list_id = |x: &str, item: &str| -> Result<String, Box<dyn std::error::Error>> {
        let open = format!("<{item} r:id=\"");
        let start = x.find(&open).ok_or("list item")? + open.len();
        let end = start + x[start..].find('"').ok_or("id end")?;
        Ok(format!("{open}{}\"", &x[start..end]))
    };
    for (part, close, item, uri) in [
        ("xl/worksheets/sheet2.xml", "</x14:slicerList>", "x14:slicer", SHEET_TABLE_SLICERS),
        ("xl/workbook.xml", "</x15:slicerCaches>", "x14:slicerCache", WB_TABLE_SLICER_CACHES),
    ] {
        let x = parts.get(part).ok_or(part)?;
        let id = list_id(x, item)?;
        let ext = format!("<ext uri=\"{uri}\"");
        assert_eq!((x.matches(close).count(), x.matches(&id).count(), x.matches(&ext).count()), (1, 1, 1), "{x}");
        for changed in [
            x.replace(close, &format!("<x14:extra/>{close}")),
            x.replace(&ext, &format!("{ext} extra=\"1\"")),
            x.replace(&id, &format!("<{item} r:id=\"rIdMissing\"")),
            x.replace(&format!("{id}/>"), ""),
        ] {
            let mut changed_parts = parts.clone();
            changed_parts.insert(part.to_owned(), changed);
            let (_, report) = open(&changed_parts)?;
            assert!(
                report.warnings.iter().any(|w| w.contains("Excel extensions") && w.contains(uri) && w.contains(unknown)),
                "{:?}",
                report.warnings
            );
        }
    }
    Ok(())
}
