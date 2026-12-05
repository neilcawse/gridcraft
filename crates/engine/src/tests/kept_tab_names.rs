//! Kept chart, dialog and macro tabs share the worksheets' names (ISO/IEC 29500-1 §18.2.19,
//! [MS-OI29500] §18.2.19 d): a command refuses a name a kept tab holds, every name GridCraft makes
//! up skips them, and a worksheet rename reaches the chart formulas behind a kept chart sheet.

use std::io::Write;

use serde_json::{Value as Json, json};

use super::s;
use crate::Session;
use crate::io::{FileKind, base64_encode, save_bytes_reported};

const CT: &str = "application/vnd.openxmlformats-officedocument";
const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn rels(list: &[(&str, &str, &str)]) -> String {
    let body: String = list.iter().map(|(id, kind, target)| format!(r#"<Relationship Id="{id}" Type="{NS_R}/{kind}" Target="{target}"/>"#)).collect();
    format!(r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>"#)
}

/// The chart part behind the kept chart sheet, plotting `Data` through `<c:f>` (ECMA-376 Part 1
/// §21.2.2.65): a series name, categories through `cat` (the file quotes the sheet there), and
/// values. Excel takes no 3-D reference in a series.
fn chart_xml(data: &str, cat: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:barChart><c:ser><c:tx><c:strRef><c:f>{data}$B$1</c:f></c:strRef></c:tx><c:cat><c:numRef><c:f>{cat}$A$1:$A$3</c:f></c:numRef></c:cat><c:val><c:numRef><c:f>{data}$B$1:$B$3</c:f></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
    )
}

/// Worksheets Sheet1 and `source`, then a chart sheet named `kept` with the given chart part.
fn package(kept: &str, source: &str, chart: String) -> Vec<u8> {
    let types = format!(
        r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="{CT}.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{CT}.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{CT}.spreadsheetml.worksheet+xml"/><Override PartName="/xl/chartsheets/sheet1.xml" ContentType="{CT}.spreadsheetml.chartsheet+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="{CT}.drawing+xml"/><Override PartName="/xl/charts/chart1.xml" ContentType="{CT}.drawingml.chart+xml"/></Types>"#
    );
    let workbook = format!(
        r#"<?xml version="1.0"?><workbook xmlns="{NS_MAIN}" xmlns:r="{NS_R}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/><sheet name="{source}" sheetId="2" r:id="rId2"/><sheet name="{kept}" sheetId="3" r:id="rId3"/></sheets></workbook>"#
    );
    let sheet = |rows: &str| format!(r#"<?xml version="1.0"?><worksheet xmlns="{NS_MAIN}"><sheetData>{rows}</sheetData></worksheet>"#);
    let header = r#"<row r="1"><c r="A1" t="inlineStr"><is><t>K</t></is></c><c r="B1" t="inlineStr"><is><t>V</t></is></c></row>"#;
    let rows: String = (2..=3).map(|r| format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="B{r}"><v>{}</v></c></row>"#, r * 10)).collect();
    let data = format!("{header}{rows}");
    let chartsheet = format!(
        r#"<?xml version="1.0"?><chartsheet xmlns="{NS_MAIN}" xmlns:r="{NS_R}"><sheetViews><sheetView workbookViewId="0"/></sheetViews><drawing r:id="rId1"/></chartsheet>"#
    );
    let drawing = r#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"/>"#;
    let parts: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", types),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", workbook),
        (
            "xl/_rels/workbook.xml.rels",
            rels(&[
                ("rId1", "worksheet", "worksheets/sheet1.xml"),
                ("rId2", "worksheet", "worksheets/sheet2.xml"),
                ("rId3", "chartsheet", "chartsheets/sheet1.xml"),
            ]),
        ),
        ("xl/worksheets/sheet1.xml", sheet("")),
        ("xl/worksheets/sheet2.xml", sheet(&data)),
        ("xl/chartsheets/sheet1.xml", chartsheet),
        ("xl/chartsheets/_rels/sheet1.xml.rels", rels(&[("rId1", "drawing", "../drawings/drawing1.xml")])),
        ("xl/drawings/drawing1.xml", drawing.into()),
        ("xl/drawings/_rels/drawing1.xml.rels", rels(&[("rId1", "chart", "../charts/chart1.xml")])),
        ("xl/charts/chart1.xml", chart),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in &parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn opened(kept: &str) -> Session {
    let mut s = s();
    let bytes = package(kept, "Data", chart_xml("Data!", "'Data'!"));
    s.execute("file.open", json!({"name": "kept.xlsx", "base64": base64_encode(&bytes)})).unwrap();
    assert_eq!(names(&s), ["Sheet1", "Data"], "the chart sheet is kept, not a worksheet");
    s
}

fn names(s: &Session) -> Vec<String> {
    s.doc().unwrap().wb.sheets.iter().map(|sh| sh.name.clone()).collect()
}

/// Saves `s`'s workbook, asserting no warning, and returns the package's parts as text.
fn saved(s: &Session) -> std::collections::BTreeMap<String, String> {
    let (bytes, warnings) = save_bytes_reported(&s.doc().unwrap().wb, "kept.xlsx", FileKind::Xlsx).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut text = String::new();
            std::io::Read::read_to_string(&mut f, &mut text).unwrap();
            (f.name().unwrap().to_string(), text)
        })
        .collect()
}

/// The kept chart sheet is written under its name, and its chart part is one of the package's.
fn assert_kept(s: &Session, kept: &str, chart: &str) {
    let parts = saved(s);
    assert!(parts["xl/workbook.xml"].contains(&format!(r#"<sheet name="{kept}""#)), "{}", parts["xl/workbook.xml"]);
    assert!(parts.values().any(|text| text == chart), "{chart} in {:?}", parts.keys());
}

#[test]
fn creating_or_renaming_a_sheet_refuses_a_kept_tabs_name() {
    let mut s = opened("Kept");
    let taken = "That name is already taken. Try a different one.";
    for name in ["Kept", "KEPT"] {
        let err = s.execute("home.insertSheet", json!({"name": name})).unwrap_err().to_string();
        assert!(err.contains(taken), "insert {name}: {err}");
        let err = s.execute("sheet.rename", json!({"sheet": "Sheet1", "name": name})).unwrap_err().to_string();
        assert!(err.contains(taken), "rename {name}: {err}");
    }
    assert_eq!(names(&s), ["Sheet1", "Data"]);
    assert_kept(&s, "Kept", &chart_xml("Data!", "'Data'!"));
}

/// Each command that makes up a sheet name skips a kept tab holding the name it would take, so
/// the save keeps that tab instead of leaving it out with a warning.
#[test]
fn generated_sheet_names_skip_kept_tabs() {
    let made = |kept: &str, run: &dyn Fn(&mut Session) -> Json| {
        let mut s = opened(kept);
        run(&mut s);
        let mut added = names(&s);
        added.retain(|n| n != "Sheet1" && n != "Data");
        assert_kept(&s, kept, &chart_xml("Data!", "'Data'!"));
        added
    };
    // Default insert, and CSV import with no sheet name or with the kept tab's.
    assert_eq!(made("Sheet2", &|s| s.execute("home.insertSheet", json!({})).unwrap()), ["Sheet3"]);
    assert_eq!(made("Sheet2", &|s| s.execute("data.fromTextCsv", json!({"text": "a,b\n1,2\n"})).unwrap()), ["Sheet3"]);
    assert_eq!(made("Sheet2", &|s| s.execute("data.fromTextCsv", json!({"text": "a,b\n1,2\n", "sheet": "Sheet2"})).unwrap()), ["Sheet3"]);
    // A PivotTable on a new sheet, and an Analysis ToolPak report.
    assert_eq!(
        made("Sheet2", &|s| s.execute("insert.pivotTable", json!({"source": "Data!$A$1:$B$3", "rows": ["K"], "values": ["V"]})).unwrap()),
        ["Sheet3"]
    );
    assert_eq!(made("Sheet2", &|s| s.execute("data.analysisToolPak", json!({"tool": "histogram", "range": "Data!A2:A3"})).unwrap()), ["Sheet3"]);
    let forecast = |s: &mut Session| {
        let rows: Vec<_> = (1..=16).map(|t| json!([t, 2 * t + t % 4])).collect();
        s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
        s.execute("data.forecastSheet", json!({"range": "A1:B16", "periods": 2})).unwrap()
    };
    assert_eq!(made("Sheet2", &forecast), ["Sheet3"]);
    // A scenario summary and a solver report.
    let summary = |s: &mut Session| {
        s.execute("range.setValues", json!({"range": "Sheet1!B2", "values": [[1]]})).unwrap();
        s.execute("data.scenarioAdd", json!({"name": "Low", "changing": "B2"})).unwrap();
        s.execute("data.scenarioSummary", json!({"resultCells": "B2"})).unwrap()
    };
    assert_eq!(made("Scenario Summary", &summary), ["Scenario Summary 2"]);
    let solve = |s: &mut Session| {
        s.execute("range.setValues", json!({"range": "Sheet1!A1", "values": [[1, "=A1*2"]]})).unwrap();
        s.execute(
            "data.solver",
            json!({"objective": "B1", "variables": "A1", "constraints": ["A1 <= 5"], "method": "simplex", "reports": ["answer"]}),
        )
        .unwrap()
    };
    assert_eq!(made("Answer Report 1", &solve), ["Answer Report 2"]);
}

/// Renaming a worksheet a kept chart sheet plots patches that chart's sheet qualifiers in place
/// (quoted or not), so the save keeps the chart sheet and its chart reads the
/// renamed sheet; undo and redo follow, and the chart stays through save-and-reopen cycles.
#[test]
fn a_worksheet_rename_reaches_the_charts_behind_kept_tabs() {
    let mut s = opened("Kept");
    let renamed = chart_xml("'L''été &amp; &lt;𝄞&gt;'!", "'L''été &amp; &lt;𝄞&gt;'!");
    s.execute("sheet.rename", json!({"sheet": "Data", "name": "L'été & <𝄞>"})).unwrap();
    assert_kept(&s, "Kept", &renamed);
    s.execute("edit.undo", json!({})).unwrap();
    assert_kept(&s, "Kept", &chart_xml("Data!", "'Data'!"));
    s.execute("edit.redo", json!({})).unwrap();
    assert_kept(&s, "Kept", &renamed);
    for _ in 0..2 {
        let (bytes, _) = save_bytes_reported(&s.doc().unwrap().wb, "kept.xlsx", FileKind::Xlsx).unwrap();
        s.execute("file.open", json!({"name": "kept.xlsx", "base64": base64_encode(&bytes)})).unwrap();
        assert_kept(&s, "Kept", &renamed);
    }
    s.execute("sheet.rename", json!({"sheet": "L'été & <𝄞>", "name": "Plain"})).unwrap();
    assert_kept(&s, "Kept", &chart_xml("Plain!", "Plain!"));
    s.execute("sheet.rename", json!({"sheet": "Plain", "name": "plain"})).unwrap();
    assert_kept(&s, "Kept", &chart_xml("plain!", "plain!"));
}

#[test]
fn a_kept_chart_with_an_equals_prefix_follows_a_case_only_rename() {
    let mut s = s();
    let bytes = package("Kept", "Data", chart_xml("=Data!", "=Data!"));
    s.execute("file.open", json!({"name": "kept.xlsx", "base64": base64_encode(&bytes)})).unwrap();
    s.execute("sheet.rename", json!({"sheet": "Data", "name": "data"})).unwrap();
    assert_kept(&s, "Kept", &chart_xml("=data!", "=data!"));
}

#[test]
fn a_kept_chart_does_not_plot_a_sheet_name_only_repair_gave() {
    let mut s = s();
    let prefix = "'Sheet1 (2)'!";
    let chart = chart_xml(prefix, prefix);
    let bytes = package("Kept", "Sheet1", chart.clone());
    s.execute("file.open", json!({"name": "kept.xlsx", "base64": base64_encode(&bytes)})).unwrap();
    assert_eq!(names(&s), ["Sheet1", "Sheet1 (2)"]);
    let expected = chart.replace("'Sheet1 (2)'!$B$1:$B$3", "#REF!").replace("'Sheet1 (2)'!$A$1:$A$3", "#REF!").replace("'Sheet1 (2)'!$B$1", "#REF!");
    assert_kept(&s, "Kept", &expected);
}

/// Batch 18 cross-lane path: a worksheet holds a form control whose stored markers the writer
/// can't reproduce from its anchor (a `to` offset past its column, ECMA-376 Part 1 §20.5.2.34),
/// and a kept chart sheet named `Data (2)` plots it. Copying the sheet (the copy skips the kept
/// tab's name and carries the markers under its control's fresh id), renaming the original (the
/// kept chart follows; the control keeps its markers) and moving the copy save both controls with
/// the stored markers and the chart sheet with the renamed qualifier, and all of it reopens.
#[test]
fn copy_rename_and_move_keep_control_markers_beside_a_kept_chart() {
    use gridcraft_core::CellRef;
    use gridcraft_model::{Anchor, AnchorMode, ControlKind, FormControl};
    const STORED: &str = "<xdr:col>2</xdr:col><xdr:colOff>2000000</xdr:colOff>";
    let zipped = |parts: &std::collections::BTreeMap<String, String>| {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in parts {
            zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    };
    let control_markers = |parts: &std::collections::BTreeMap<String, String>| {
        parts.iter().filter(|(name, text)| name.starts_with("xl/worksheets/sheet") && text.contains(STORED)).count()
    };
    let markers_of = |s: &Session, sheet: &str| {
        let wb = &s.doc().unwrap().wb;
        let sh = wb.sheets.iter().find(|sh| sh.name == sheet).unwrap();
        let [c] = sh.controls.as_slice() else { panic!("{sheet}: one control expected") };
        (c.anchor, sh.control_placement(c.id, c.anchor).cloned())
    };

    // A button on Data, saved, then its far marker rewritten to overshoot column C.
    let mut s = opened("Data (2)");
    let mut wb = (*s.doc().unwrap().wb).clone();
    let anchor = Anchor { cell: CellRef::new(1, 1), dx: 3.0, dy: 4.0, width: 300.0, height: 40.0, mode: AnchorMode::MoveOnly };
    wb.sheet_mut(1).unwrap().controls.push(FormControl { id: 1, kind: ControlKind::Button, anchor, text: "Go".into(), ..Default::default() });
    let mut saving = Session::new();
    saving.add_document(crate::DocState::from_saved(wb, None, "kept".into(), crate::Trust::FromFile));
    let mut parts = saved(&saving);
    let sheet =
        parts.iter().find(|(name, text)| name.starts_with("xl/worksheets/sheet") && text.contains("<to>")).map(|(name, _)| name.clone()).unwrap();
    let text = &parts[&sheet];
    let at = text.find("<to>").unwrap() + "<to>".len();
    let end = at + text[at..].find("<xdr:row>").unwrap();
    let patched = format!("{}{STORED}{}", &text[..at], &text[end..]);
    parts.insert(sheet, patched);
    assert_eq!(control_markers(&parts), 1);
    s.execute("file.open", json!({"name": "kept.xlsx", "base64": base64_encode(&zipped(&parts))})).unwrap();
    assert_eq!(names(&s), ["Sheet1", "Data"]);
    let (stored_anchor, stored) = markers_of(&s, "Data");
    assert!(stored.is_some(), "the opened control holds its file markers");

    s.execute("sheet.move", json!({"sheet": "Data", "to": 2, "copy": true})).unwrap();
    s.execute("sheet.rename", json!({"sheet": "Data", "name": "Sales"})).unwrap();
    s.execute("sheet.move", json!({"sheet": "Data (3)", "to": 0})).unwrap();
    assert_eq!(names(&s), ["Data (3)", "Sheet1", "Sales"]);
    for sheet in ["Sales", "Data (3)"] {
        assert_eq!(markers_of(&s, sheet), (stored_anchor, stored.clone()), "{sheet} before save");
    }
    let parts = saved(&s);
    assert!(parts["xl/workbook.xml"].contains(r#"<sheet name="Data (2)""#), "{}", parts["xl/workbook.xml"]);
    assert!(parts.values().any(|text| *text == chart_xml("Sales!", "Sales!")), "the kept chart plots Sales");
    assert_eq!(control_markers(&parts), 2, "both controls save the stored markers");

    s.execute("file.open", json!({"name": "kept.xlsx", "base64": base64_encode(&zipped(&parts))})).unwrap();
    assert_eq!(names(&s), ["Data (3)", "Sheet1", "Sales"]);
    for sheet in ["Sales", "Data (3)"] {
        assert_eq!(markers_of(&s, sheet), (stored_anchor, stored.clone()), "{sheet} after reopen");
    }
    assert_kept(&s, "Data (2)", &chart_xml("Sales!", "Sales!"));
}
