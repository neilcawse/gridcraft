//! Hand-written packages exercising specific reader paths.

use gridcraft_core::{CellError, CellRef, DateSystem, RangeRef, Value};
use gridcraft_model::{AnchorMode, CalcMode, CfRule, Color, DrawingRef, HAlign, PatternType, StyleId, Underline, Visibility};

use super::{minimal, read_xlsx_legacy as read_xlsx};

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

#[test]
fn regional_date_builtins_roundtrip_as_ids_not_codes() {
    // Synthetic OOXML: the two implicit date formats and a literal with the same en-US spelling.
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
      <numFmts count="1"><numFmt numFmtId="164" formatCode="m/d/yyyy"/></numFmts>
      <cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="22"/><xf numFmtId="164"/></cellXfs>
    </styleSheet>"#;
    let body = r#"<sheetData><row r="1"><c r="A1" s="1"><v>36932</v></c><c r="B1" s="2"><v>37292.62013888889</v></c><c r="C1" s="3"><v>36932</v></c></row></sheetData>"#;
    let rel = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let (mut wb, _) = read_xlsx(&minimal(body, &[("xl/styles.xml", styles)], rel, "")).unwrap();
    let assert_ids = |wb: &gridcraft_model::Workbook| {
        let sh = wb.sheet(0).unwrap();
        for (cell, id) in [("A1", Some(14)), ("B1", Some(22)), ("C1", None)] {
            assert_eq!(wb.styles.get(sh.style_id(at(cell))).num_fmt.builtin_id(), id, "{cell}");
        }
        assert_eq!(wb.styles.get(sh.style_id(at("C1"))).num_fmt.as_str(), "m/d/yyyy");
    };
    assert_ids(&wb);
    wb.region = gridcraft_core::region::lookup("en-CA");
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&bytes).unwrap();
    let styles = String::from_utf8(pkg.read("xl/styles.xml").unwrap().unwrap()).unwrap();
    assert!(styles.contains("<xf numFmtId=\"14\"") && styles.contains("<xf numFmtId=\"22\""));
    assert!(!styles.contains("yyyy-mm-dd"));
    assert_ids(&read_xlsx(&bytes).unwrap().0);
}

#[test]
fn cell_number_format_roundtrips_an_escaped_nul() {
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="0.00E+00;\_x0000_"/></numFmts><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="164"/></cellXfs></styleSheet>"#;
    let body = r#"<sheetData><row r="1"><c r="A1" s="1"><v>2</v></c></row></sheetData>"#;
    let rel = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[("xl/styles.xml", styles)], rel, "")).unwrap();
    let code = |wb: &gridcraft_model::Workbook| wb.styles.get(wb.sheets[0].style_id(at("A1"))).num_fmt.clone();
    assert!(code(&wb).as_str().ends_with('\0'));
    let (back, _) = read_xlsx(&crate::write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(code(&wb), code(&back));
}

/// craft-xls reports an XLS cell format as its code only; its spelling of built-in 14 is the
/// built-in short date, which XLSX saves by ID (as before formats kept their IDs), not as a
/// custom code.
#[test]
fn an_xls_short_date_stays_built_in_through_xlsx() {
    let xls = craft_xls::testing::workbook(&[("Sheet1", vec![vec!["date:36932".to_owned()]])]).unwrap();
    let (wb, _) = crate::read_xls(&xls).unwrap();
    assert_eq!(wb.styles.get(wb.sheet(0).unwrap().style_id(at("A1"))).num_fmt.builtin_id(), Some(14));
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&bytes).unwrap();
    let styles = String::from_utf8(pkg.read("xl/styles.xml").unwrap().unwrap()).unwrap();
    assert!(styles.contains("<xf numFmtId=\"14\""), "{styles}");
}

// Synthetic style definitions shaped like the Excel for Mac 16.115.2 object-model measurements.
const BLANK_OVERRIDE_STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts><font><name val="Calibri"/><sz val="11"/></font><font><name val="Calibri"/><sz val="11"/><b/></font></fonts>
  <fills><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFAA00"/></patternFill></fill></fills>
  <cellXfs><xf fontId="0" fillId="0"/><xf fillId="1"/><xf numFmtId="49"/><xf fontId="1"/><xf fontId="0" fillId="0" xfId="0"/><xf numFmtId="2"/></cellXfs>
</styleSheet>"#;

fn blank_override_workbook(body: &str) -> Vec<u8> {
    let rel = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    minimal(body, &[("xl/styles.xml", BLANK_OVERRIDE_STYLES)], rel, "")
}

fn blank_override_round_trip(body: &str, explicit: &str, neighbor: &str) {
    let (wb, _) = read_xlsx(&blank_override_workbook(body)).unwrap();
    let assert_styles = |wb: &gridcraft_model::Workbook| {
        let sh = wb.sheet(0).unwrap();
        assert_eq!(sh.cells.get(at(explicit)).map(|c| c.style), Some(StyleId::DEFAULT));
        assert_eq!(sh.style_id(at(explicit)), StyleId::DEFAULT);
        assert_ne!(sh.style_id(at(neighbor)), StyleId::DEFAULT);
        assert!(sh.cells.get(at(neighbor)).is_none());
    };
    assert_styles(&wb);
    let saved = crate::write_xlsx(&wb).unwrap();
    let xml = crate::package::Package::open(&saved).unwrap().read("xl/worksheets/sheet1.xml").unwrap().unwrap();
    let xml = String::from_utf8(xml).unwrap();
    assert!(xml.contains(&format!(r#"<c r="{explicit}"/>"#)), "{xml}");
    assert_styles(&read_xlsx(&saved).unwrap().0);
}

#[test]
fn blank_override_masks_column_fill() {
    blank_override_round_trip(
        r#"<cols><col min="1" max="1" style="1"/></cols><sheetData><row r="22"><c r="A22" s="4"/></row></sheetData>"#,
        "A22",
        "A23",
    );
}

#[test]
fn blank_override_masks_column_text_number_format() {
    blank_override_round_trip(
        r#"<cols><col min="2" max="2" style="2"/></cols><sheetData><row r="3"><c r="B3" s="4"/></row></sheetData>"#,
        "B3",
        "B4",
    );
}

#[test]
fn blank_override_without_s_masks_column_font() {
    blank_override_round_trip(r#"<cols><col min="2" max="2" style="3"/></cols><sheetData><row r="3"><c r="B3"/></row></sheetData>"#, "B3", "B4");
}

#[test]
fn blank_override_without_s_masks_custom_row_before_column() {
    blank_override_round_trip(
        r#"<cols><col min="1" max="1" style="1"/></cols><sheetData><row r="1" s="3" customFormat="1"><c r="A1"/></row></sheetData>"#,
        "A1",
        "B1",
    );
}

#[test]
fn redundant_blanks_do_not_expand_the_store_under_a_whole_width_style() {
    use std::fmt::Write;

    let mut body = format!(r#"<cols><col min="1" max="{}" style="3"/></cols><sheetData>"#, gridcraft_core::MAX_COLS);
    for row in 1..=1024 {
        // A custom Normal row wins over the column style; these explicit Normal cells are redundant.
        write!(body, r#"<row r="{row}" s="0" customFormat="1">"#).unwrap();
        for col in 0..64 {
            let cell = CellRef::new(row - 1, col).a1();
            write!(body, r#"<c r="{cell}" s="4"/>"#).unwrap();
        }
        body.push_str("</row>");
    }
    body.push_str(r#"<row r="1025"><c r="A1025" s="4"/><c r="B1025" s="3"/></row></sheetData>"#);
    let (wb, _) = read_xlsx(&blank_override_workbook(&body)).unwrap();
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.cells.len(), 1);
    assert_eq!(sh.style_id(at("A1025")), StyleId::DEFAULT);
    assert_ne!(sh.style_id(at("B1025")), StyleId::DEFAULT);
}

#[test]
fn array_cache_follower_keeps_its_inherited_number_format_when_saved() {
    let body = r#"<cols><col min="2" max="2" style="2"/></cols><sheetData>
        <row r="1"><c r="A1"><f t="array" ref="A1:B1">{1,2}</f><v>1</v></c><c r="B1" s="2"><v>2</v></c></row>
        <row r="2" s="5" customFormat="1"><c r="A2"><f t="array" ref="A2:B2">{1,2}</f><v>1</v></c><c r="B2" s="5"><v>2</v></c></row>
    </sheetData>"#;
    let (mut wb, _) = read_xlsx(&blank_override_workbook(body)).unwrap();
    let assert_followers = |wb: &gridcraft_model::Workbook| {
        let sheet = &wb.sheets[0];
        for (address, format) in [("B1", "@"), ("B2", "0.00")] {
            let follower = at(address);
            assert!(sheet.cells.get(follower).is_none(), "{address}");
            assert_eq!(wb.styles.get(sheet.style_id(follower)).num_fmt.as_str(), format, "{address}");
        }
    };
    assert_followers(&wb);
    // Populate the same calculated-cache maps that a workbook recalculation fills.
    let sheet = wb.sheet_mut(0).unwrap();
    for row in 0..2 {
        let anchor = CellRef::new(row, 0);
        let follower = CellRef::new(row, 1);
        sheet.spill_ranges.insert(anchor, RangeRef::new(anchor, follower));
        sheet.spill.insert(follower, Value::Number(2.0));
    }
    let saved = crate::write_xlsx(&wb).unwrap();
    assert_followers(&read_xlsx(&saved).unwrap().0);
}

#[test]
fn shared_formulas_and_value_types() {
    let body = r#"<sheetData>
        <row r="1"><c r="A1"><v>1</v></c><c r="B1"><f t="shared" ref="B1:B3" si="0">A1*2+$A$1</f><v>3</v></c></row>
        <row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" si="0"/><v>5</v></c></row>
        <row r="3"><c r="A3" t="inlineStr"><is><r><t>rich </t></r><r><rPr><b/></rPr><t>text</t></r><rPh><t>ignored</t></rPh></is></c><c r="B3"><f t="shared" si="0"/></c></row>
        <row r="4"><c r="A4" t="b"><v>1</v></c><c r="B4" t="e"><v>#DIV/0!</v></c><c r="C4" t="str"><f>_xlfn.CONCAT("a","b")</f><v>ab</v></c><c r="D4" t="d"><v>2024-01-01T12:00:00</v></c></row>
        <row r="5"><c r="A5"><f t="array" ref="A5:B6">A1:B2*2</f><v>2</v></c><c r="B5"><v>6</v></c><c r="C5" cm="1"><f t="array" ref="C5:C7">_xlfn.SEQUENCE(3)</f><v>1</v></c></row>
        <row r="6"><c r="A6"><v>4</v></c><c r="C6"><v>2</v></c></row>
        <row><c><v>9</v></c><c><v>10</v></c></row>
    </sheetData>"#;
    let (wb, rep) = read_xlsx(&minimal(body, &[], "", "")).unwrap();
    let s = wb.sheet(0).unwrap();
    assert_eq!(s.name, "Data");
    assert_eq!(s.cell(at("B2")).unwrap().formula.as_ref().unwrap().text(), "A2*2+$A$1");
    assert_eq!(s.cell(at("B3")).unwrap().formula.as_ref().unwrap().text(), "A3*2+$A$1");
    assert_eq!(s.value(at("B2")), Value::Number(5.0));
    assert_eq!(s.value(at("A3")), Value::text("rich text"));
    assert_eq!(s.value(at("A4")), Value::Bool(true));
    assert_eq!(s.value(at("B4")), Value::Error(CellError::Div0));
    assert_eq!(s.cell(at("C4")).unwrap().formula.as_ref().unwrap().text(), "CONCAT(\"a\",\"b\")");
    assert_eq!(s.value(at("C4")), Value::text("ab"));
    assert_eq!(s.value(at("D4")), Value::Number(45292.5));
    let a5 = s.cell(at("A5")).unwrap().formula.clone().unwrap();
    assert_eq!(a5.array, Some(RangeRef::parse("A5:B6").unwrap()));
    assert!(s.cell(at("B5")).is_none() && s.cell(at("A6")).is_none(), "a legacy array's cached values are dropped too");
    let c5 = s.cell(at("C5")).unwrap().formula.clone().unwrap();
    assert_eq!(c5.array, None, "dynamic arrays are not legacy CSE arrays");
    assert_eq!(c5.text(), "SEQUENCE(3)");
    assert!(s.cell(at("C6")).is_none(), "spilled cached values are dropped so the formula can spill");
    // Rows/cells without r continue from the previous position.
    assert_eq!(s.value(at("A7")), Value::Number(9.0));
    assert_eq!(s.value(at("B7")), Value::Number(10.0));
    assert!(rep.warnings.iter().any(|w| w.contains("styles")));
}

#[test]
fn workbook_settings_names_and_states() {
    let wb_extra = r#"<workbookPr date1904="1"/><workbookProtection workbookPassword="83AF" lockStructure="1"/><bookViews><workbookView activeTab="0"/></bookViews>"#;
    // Defined names must come after <sheets>; build the workbook by hand.
    let wbx = format!(
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{wb_extra}<sheets><sheet name="A" sheetId="1" r:id="rId1"/><sheet name="B" sheetId="2" state="veryHidden" r:id="rId2"/><sheet name="Chart" sheetId="3" r:id="rId3"/><sheet name="C" sheetId="4" state="hidden" r:id="rId4"/></sheets>
        <definedNames><definedName name="_xlnm.Print_Area" localSheetId="0">A!$A$1:$C$10</definedName><definedName name="_xlnm.Print_Titles" localSheetId="0">A!$A:$B,A!$1:$2</definedName><definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">A!$A$1:$B$2</definedName><definedName name="Rate" comment="tax">0.07</definedName><definedName name="Local" localSheetId="3">C!$A$1</definedName><definedName name="Fut">_xlfn.XLOOKUP(1,A!A:A,A!B:B)</definedName></definedNames><calcPr calcMode="manual" iterate="1" iterateCount="50" iterateDelta="0.01"/></workbook>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet3.xml"/></Relationships>"#;
    let ws = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData></worksheet>"#;
    let bytes = super::make_zip(&[
        ("[Content_Types].xml", super::CT.as_bytes()),
        ("_rels/.rels", super::ROOT_RELS.as_bytes()),
        ("xl/workbook.xml", wbx.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", ws.as_bytes()),
        ("xl/worksheets/sheet2.xml", ws.as_bytes()),
        ("xl/worksheets/sheet3.xml", ws.as_bytes()),
    ]);
    let (wb, rep) = read_xlsx(&bytes).unwrap();
    assert_eq!(wb.sheets.len(), 3);
    assert_eq!(wb.date_system, DateSystem::D1904);
    assert!(wb.protected_structure);
    // The legacy structure password ("password" hashes to 83AF) is kept and really verifies.
    let pw = wb.structure_password.as_ref().unwrap();
    assert!(pw.verify("password").unwrap() && !pw.verify("Password").unwrap());
    assert_eq!(wb.calc.mode, CalcMode::Manual);
    assert!(wb.calc.iterative);
    assert_eq!(wb.calc.max_iterations, 50);
    assert_eq!(wb.sheet(1).unwrap().visibility, Visibility::VeryHidden);
    assert_eq!(wb.sheet(2).unwrap().visibility, Visibility::Hidden);
    let p = &wb.sheet(0).unwrap().print;
    assert_eq!(p.print_area, RangeRef::parse("A1:C10"));
    assert_eq!(p.title_rows, Some((0, 1)));
    assert_eq!(p.title_cols, Some((0, 1)));
    assert_eq!(wb.names.len(), 3);
    let local = wb.names.iter().find(|n| n.name == "Local").unwrap();
    assert_eq!(local.scope, Some(2), "localSheetId maps past the skipped chart sheet");
    assert_eq!(wb.names.iter().find(|n| n.name == "Rate").unwrap().comment, "tax");
    assert_eq!(wb.names.iter().find(|n| n.name == "Fut").unwrap().formula, "XLOOKUP(1,A!A:A,A!B:B)");
    assert!(rep.warnings.iter().any(|w| w.contains("chartsheet")));
}

#[test]
fn styles_theme_and_sizes() {
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
      <numFmts count="1"><numFmt numFmtId="164" formatCode="0.000&quot;kg&quot;"/></numFmts>
      <fonts count="3"><font><sz val="11"/><color theme="1"/><name val="Calibri"/></font>
        <font><b/><i/><u val="double"/><strike/><vertAlign val="superscript"/><sz val="14"/><color rgb="FFFF0000"/><name val="Arial"/></font>
        <font><sz val="11"/><color theme="4" tint="-0.249977111117893"/><name val="Calibri"/></font></fonts>
      <fills count="5"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
        <fill><patternFill patternType="solid"><fgColor indexed="10"/><bgColor indexed="64"/></patternFill></fill>
        <fill><gradientFill degree="90"><stop position="0"><color rgb="FF00FF00"/></stop><stop position="1"><color rgb="FF0000FF"/></stop></gradientFill></fill>
        <fill><patternFill patternType="darkGrid"><fgColor theme="5"/><bgColor rgb="FF123456"/></patternFill></fill></fills>
      <borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border>
        <border diagonalUp="1"><left style="thin"><color auto="1"/></left><right style="mediumDashDot"/><top style="double"><color rgb="FF0000FF"/></top><bottom style="thick"/><diagonal style="hair"/></border></borders>
      <cellXfs count="5"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
        <xf numFmtId="164" fontId="1" fillId="2" borderId="1" applyAlignment="1"><alignment horizontal="centerContinuous" vertical="top" wrapText="1" indent="2" textRotation="135"/><protection locked="0" hidden="1"/></xf>
        <xf numFmtId="14" fontId="2" fillId="3" borderId="0"/>
        <xf numFmtId="10" fontId="0" fillId="4" borderId="0"/>
        <xf numFmtId="30" fontId="0" fillId="0" borderId="0"/></cellXfs>
      <dxfs count="1"><dxf><font><b/><color rgb="FF9C0006"/></font><fill><patternFill><bgColor rgb="FFFFC7CE"/></patternFill></fill></dxf></dxfs>
    </styleSheet>"#;
    let theme = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"><a:themeElements><a:clrScheme name="x">
      <a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>
      <a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1>
      <a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4>
      <a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink>
      </a:clrScheme><a:fontScheme name="f"><a:majorFont><a:latin typeface="Calibri Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
    let rels = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>"#;
    let body = r#"<sheetPr><tabColor rgb="FF00B050"/><pageSetUpPr fitToPage="1"/></sheetPr><dimension ref="A1:XFD1048576"/>
      <sheetViews><sheetView tabSelected="1" showGridLines="0" showRowColHeaders="0" zoomScale="150" rightToLeft="1" workbookViewId="0"><pane xSplit="1" ySplit="2" topLeftCell="B3" activePane="bottomRight" state="frozen"/><selection pane="bottomRight" activeCell="C5" sqref="C5"/></sheetView></sheetViews>
      <sheetFormatPr defaultRowHeight="15"/>
      <cols><col min="1" max="2" width="9.140625" customWidth="1"/><col min="3" max="3" width="20.7109375" customWidth="1" hidden="1" outlineLevel="1"/><col min="4" max="4" width="9.140625" style="1"/></cols>
      <sheetData><row r="1" ht="30" customHeight="1"><c r="A1" s="1"><v>1</v></c><c r="B1" s="2"><v>45000</v></c><c r="C1" s="3"><v>0.5</v></c><c r="D1" s="4"><v>1</v></c></row>
      <row r="2" hidden="1" outlineLevel="2" s="1" customFormat="1"/></sheetData>
      <conditionalFormatting sqref="A1:A10"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>5</formula></cfRule></conditionalFormatting>
      <pageSetup paperSize="9" orientation="landscape" fitToWidth="1" fitToHeight="0"/>"#;
    let bytes = minimal(body, &[("xl/styles.xml", styles), ("xl/theme/theme1.xml", theme)], rels, "");
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let s = wb.sheet(0).unwrap();
    assert_style_definitions(&wb, s);
    assert_theme(&wb);
    assert_sheet_settings(s);
}

fn assert_style_definitions(wb: &gridcraft_model::Workbook, s: &gridcraft_model::Sheet) {
    let st1 = wb.styles.get(s.cell(at("A1")).unwrap().style);
    assert_eq!(st1.num_fmt.as_str(), "0.000\"kg\"");
    assert!(st1.font.bold && st1.font.italic && st1.font.strike);
    assert_eq!(st1.font.underline, Underline::Double);
    assert_eq!(st1.font.name, "Arial");
    assert_eq!(st1.font.size, 14.0);
    assert_eq!(st1.font.color, Color::Rgb(0xFF0000));
    assert_eq!(st1.fill.pattern, PatternType::Solid);
    assert_eq!(st1.fill.fg, Color::Rgb(0xFF0000), "indexed 10 is red");
    assert_eq!(st1.align.h, HAlign::CenterAcross);
    assert!(st1.align.wrap);
    assert_eq!(st1.align.indent, 2);
    assert_eq!(st1.align.rotation, -45);
    assert!(!st1.protection.locked && st1.protection.hidden);
    assert!(!st1.borders.diag_up.is_none() && st1.borders.diag_down.is_none());
    assert_eq!(st1.borders.top.color, Color::Rgb(0x0000FF));
    let st2 = wb.styles.get(s.cell(at("B1")).unwrap().style);
    assert_eq!(st2.num_fmt.as_str(), "m/d/yyyy");
    assert_eq!(st2.font.color, Color::Theme(4, -250));
    assert_eq!(st2.fill.fg, Color::Rgb(0x00FF00), "gradient approximated by first stop");
    let st3 = wb.styles.get(s.cell(at("C1")).unwrap().style);
    assert_eq!(st3.num_fmt.as_str(), "0.00%");
    assert_eq!(st3.fill.pattern, PatternType::DarkGrid);
    assert_eq!(st3.fill.fg, Color::Theme(5, 0));
    assert!(st2.fill.gradient && !st1.fill.gradient && !st3.fill.gradient);
    assert_eq!(wb.styles.get(s.cell(at("D1")).unwrap().style).num_fmt.as_str(), "General");
}

fn assert_theme(wb: &gridcraft_model::Workbook) {
    // Theme: file order dk1, lt1… maps to lt1, dk1… in the model.
    assert_eq!(wb.theme.colors[0], 0xFFFFFF);
    assert_eq!(wb.theme.colors[1], 0x000000);
    assert_eq!(wb.theme.colors[2], 0xE7E6E6);
    assert_eq!(wb.theme.colors[3], 0x44546A);
    assert_eq!(wb.theme.colors[4], 0x4472C4);
    assert_eq!(wb.theme.major_font, "Calibri Light");
}

fn assert_sheet_settings(s: &gridcraft_model::Sheet) {
    // Sheet settings.
    assert_eq!(s.tab_color, Some(Color::Rgb(0x00B050)));
    assert_eq!(s.freeze, Some((2, 1)));
    assert!(!s.show_gridlines && !s.show_headings && s.right_to_left);
    assert_eq!(s.zoom, 150);
    assert_eq!(s.view_active, at("C5"));
    assert_eq!(s.col_width(0), 64.0);
    assert!(s.cols.get(&2).unwrap().hidden);
    assert_eq!(s.cols.get(&2).unwrap().size, Some(145.0));
    assert_eq!(s.cols.get(&2).unwrap().outline, 1);
    assert!(s.cols.get(&2).unwrap().custom, "customWidth: a width set by hand");
    assert_ne!(s.cols.get(&3).unwrap().style, None);
    assert!(!s.cols.get(&3).unwrap().custom, "no customWidth: not set by hand");
    assert_eq!(s.rows.get(&0).unwrap().size, Some(40.0));
    let r2 = s.rows.get(&1).unwrap();
    assert!(r2.hidden);
    assert_eq!(r2.outline, 2);
    assert!(r2.style.is_some_and(|x| x != StyleId::DEFAULT));
    // Dxf with bgColor-only fill.
    match &s.cond_formats[0].rule {
        CfRule::CellIs { style, a, .. } => {
            assert_eq!(a, "5");
            assert!(style.font.bold);
            assert_eq!(style.fill.pattern, PatternType::Solid);
            assert_eq!(style.fill.fg, Color::Rgb(0xFFC7CE));
        }
        r => panic!("{r:?}"),
    }
    assert_eq!(s.print.paper, "A4");
    assert_eq!(s.print.fit_to, Some((1, 0)));
}

/// A differential format's face, size and scheme survive a save, and so do the parts it states at
/// their default value: a bold, italic or underline turned off, a protection (#1209). Read as
/// unset, a header dxf that turns bold off lost it and the table style made the header bold again.
#[test]
fn dxf_font_and_parts_stated_at_their_defaults_survive_save() {
    let dxfs = concat!(
        r#"<dxf><font><b val="0"/><i val="0"/><strike val="0"/><u val="none"/><sz val="11"/><name val="Calibri"/><scheme val="minor"/></font></dxf>"#,
        r#"<dxf><protection locked="1" hidden="0"/></dxf>"#,
        r#"<dxf><font><b/></font><protection locked="0" hidden="1"/></dxf>"#,
        r#"<dxf><font><sz val="9"/><name val="Arial"/><family val="3"/><charset val="1"/></font><numFmt numFmtId="164" formatCode="0.00E+00;\_x0000_"/></dxf>"#,
        r#"<dxf><font><sz val="10"/><name val="Arial"/><family val="2"/><charset val="1"/></font></dxf>"#,
    );
    let styles = format!(
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
      <fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
      <fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
      <borders count="1"><border/></borders>
      <cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs>
      <dxfs count="5">{dxfs}</dxfs>
    </styleSheet>"#
    );
    let rels = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let body = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>
      <conditionalFormatting sqref="A1"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>
      <conditionalFormatting sqref="A2"><cfRule type="cellIs" dxfId="1" priority="2" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>
      <conditionalFormatting sqref="A3"><cfRule type="cellIs" dxfId="2" priority="3" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>
      <conditionalFormatting sqref="A4"><cfRule type="cellIs" dxfId="3" priority="4" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>
      <conditionalFormatting sqref="A5"><cfRule type="cellIs" dxfId="4" priority="5" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>"#;
    let bytes = minimal(body, &[("xl/styles.xml", &styles)], rels, "");
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let out = crate::write_xlsx(&wb).unwrap();
    let st = crate::package::Package::open(&out).unwrap().read("xl/styles.xml").unwrap().unwrap();
    let st = String::from_utf8(st).unwrap();
    let written = st.split_once("<dxfs").and_then(|(_, r)| r.split_once("</dxfs>")).map(|(d, _)| d);
    assert_eq!(written, Some(format!(r#" count="5">{dxfs}"#).as_str()));
    let (again, _) = read_xlsx(&out).unwrap();
    for (before, after) in wb.sheets[0].cond_formats.iter().zip(&again.sheets[0].cond_formats) {
        assert_eq!(before.rule, after.rule);
    }
}

#[test]
fn defined_name_xstring_roundtrip_keeps_controls_and_literal_escapes() {
    let (mut wb, _) = read_xlsx(&minimal("<sheetData/>", &[], "", "")).unwrap();
    for name in ["A\u{15}\0B", "Keep_x0041_"] {
        wb.names.push(gridcraft_model::DefinedName {
            name: name.into(),
            formula: "1".into(),
            scope: None,
            comment: String::new(),
            hidden: false,
            uid: Default::default(),
            legacy_grid: false,
        });
    }
    let saved = crate::write_xlsx(&wb).unwrap();
    let (back, _) = read_xlsx(&saved).unwrap();
    assert_eq!(wb.names.iter().map(|n| &n.name).collect::<Vec<_>>(), back.names.iter().map(|n| &n.name).collect::<Vec<_>>());
}

/// Differential fonts that turn outlined letters on, or state them off (alone, or after strike),
/// keep it on save, like strike.
#[test]
fn dxf_outline_font_survives_save() {
    let dxfs = concat!(
        r#"<dxf><font><outline/></font></dxf>"#,
        r#"<dxf><font><strike val="0"/><outline val="0"/></font></dxf>"#,
        r#"<dxf><font><outline val="0"/></font></dxf>"#,
    );
    let styles = format!(
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
      <fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
      <fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
      <borders count="1"><border/></borders>
      <cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs>
      <dxfs count="3">{dxfs}</dxfs>
    </styleSheet>"#
    );
    let rels = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let body = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>
      <conditionalFormatting sqref="A1"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>
      <conditionalFormatting sqref="A2"><cfRule type="cellIs" dxfId="1" priority="2" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>
      <conditionalFormatting sqref="A3"><cfRule type="cellIs" dxfId="2" priority="3" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>"#;
    let bytes = minimal(body, &[("xl/styles.xml", &styles)], rels, "");
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let out = crate::write_xlsx(&wb).unwrap();
    let st = crate::package::Package::open(&out).unwrap().read("xl/styles.xml").unwrap().unwrap();
    let st = String::from_utf8(st).unwrap();
    let written = st.split_once("<dxfs").and_then(|(_, r)| r.split_once("</dxfs>")).map(|(d, _)| d);
    assert_eq!(written, Some(format!(r#" count="3">{dxfs}"#).as_str()));
}

/// An explicit `"General"` differential number format (`<numFmt numFmtId="0" formatCode="General"/>`)
/// round-trips through `write_xlsx` -> `read_xlsx` with `dxf_stated.num_fmt == true`, distinct from
/// a dxf that leaves `numFmt` unset, so it continues to override a numeric/percent base cell format.
#[test]
fn explicit_general_dxf_num_fmt_roundtrips_through_xlsx() {
    use gridcraft_model::{CfOperator, CondFormat, NumFmt, Style, Workbook};

    let mut wb = Workbook::new();
    let pct_style = wb.styles.intern(Style { num_fmt: NumFmt::new("0.00%"), ..Style::default() });
    let mut explicit_general = Style::default();
    explicit_general.dxf_stated.num_fmt = true;
    let mut bold_only = Style::default();
    bold_only.font.bold = true;

    {
        let sh = wb.sheet_mut(0).unwrap();
        for row in 0..2 {
            let c = CellRef::new(row, 0);
            sh.set_value(c, Value::Number(0.25));
            sh.set_style(c, pct_style);
        }
        sh.cond_formats.push(CondFormat {
            ranges: vec![RangeRef::cell(at("A1"))],
            priority: 1,
            stop_if_true: false,
            rule: CfRule::CellIs { op: CfOperator::Greater, a: "0".into(), b: None, style: Box::new(explicit_general) },
        });
        sh.cond_formats.push(CondFormat {
            ranges: vec![RangeRef::cell(at("A2"))],
            priority: 2,
            stop_if_true: false,
            rule: CfRule::CellIs { op: CfOperator::Greater, a: "0".into(), b: None, style: Box::new(bold_only) },
        });
    }

    let bytes = crate::write_xlsx(&wb).unwrap();
    let styles_xml = String::from_utf8(crate::package::Package::open(&bytes).unwrap().read("xl/styles.xml").unwrap().unwrap()).unwrap();
    assert!(
        styles_xml.contains(r#"<dxf><numFmt numFmtId="0" formatCode="General"/></dxf>"#),
        "expected explicit General numFmt in styles.xml dxfs, got: {styles_xml}"
    );

    let (reopened, _) = read_xlsx(&bytes).unwrap();
    let sh = reopened.sheet(0).unwrap();
    assert_eq!(reopened.styles.get(sh.style_id(at("A1"))).num_fmt.as_str(), "0.00%");
    assert_eq!(reopened.styles.get(sh.style_id(at("A2"))).num_fmt.as_str(), "0.00%");
    assert_eq!(sh.cond_formats.len(), 2);

    let st1 = sh.cond_formats[0].rule.style().expect("explicit General rule style");
    assert_eq!(st1.num_fmt.as_str(), "General");
    assert!(st1.dxf_stated.num_fmt, "explicit General dxf numFmt must survive write_xlsx -> read_xlsx");

    let st2 = sh.cond_formats[1].rule.style().expect("bold-only rule style");
    assert_eq!(st2.num_fmt.as_str(), "General");
    assert!(!st2.dxf_stated.num_fmt, "unset dxf numFmt must stay unstated across round-trip");
}

/// A dxf writes its parts in schema order: the border comes before the protection.
#[test]
fn dxf_border_is_written_before_protection() {
    let dxfs = r#"<dxf><border><left style="thin"><color rgb="FF000000"/></left></border><protection locked="0" hidden="1"/></dxf>"#;
    let styles = format!(
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
      <fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
      <fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
      <borders count="1"><border/></borders>
      <cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs>
      <dxfs count="1">{dxfs}</dxfs>
    </styleSheet>"#
    );
    let rels = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let body = r#"<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>
      <conditionalFormatting sqref="A1"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>0</formula></cfRule></conditionalFormatting>"#;
    let bytes = minimal(body, &[("xl/styles.xml", &styles)], rels, "");
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let out = crate::write_xlsx(&wb).unwrap();
    let st = crate::package::Package::open(&out).unwrap().read("xl/styles.xml").unwrap().unwrap();
    let st = String::from_utf8(st).unwrap();
    let dx = st.split_once("<dxfs").and_then(|(_, r)| r.split_once("</dxfs>")).map(|(d, _)| d).unwrap_or_default();
    let (b, p) = (dx.find("<border"), dx.find("<protection"));
    assert!(b.is_some() && p.is_some() && b < p, "{dx}");
}

/// Which stored widths were set by hand, as Excel 16.0 treats them when a number format makes a
/// number wider (#1077): only customWidth without bestFit keeps its width; the others widen.
#[test]
fn column_widths_set_by_hand() {
    let body = r#"<cols><col min="1" max="1" width="15"/><col min="2" max="2" width="15" customWidth="1"/>
      <col min="3" max="3" width="15" bestFit="1"/><col min="4" max="4" width="15" bestFit="1" customWidth="1"/>
      <col min="5" max="5" width="9.140625" customWidth="1"/></cols><sheetData/>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[], "", "")).unwrap();
    let s = wb.sheet(0).unwrap();
    let custom: Vec<bool> = (0..5).map(|c| s.cols.get(&c).is_some_and(|i| i.custom)).collect();
    assert_eq!(custom, [false, true, false, false, true]);
    assert_eq!(s.col_width(4), s.default_col_width, "E: the default width, but set by hand");
    // Written back the way Excel writes them.
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&bytes).unwrap();
    let sheet = pkg.read_xml("xl/worksheets/sheet1.xml").unwrap().unwrap();
    let flags: Vec<(bool, bool)> =
        sheet.child("cols").unwrap().kids("col").map(|c| (c.flag("customWidth", false), c.flag("bestFit", false))).collect();
    assert_eq!(flags, [(true, true), (true, false), (true, true), (true, false)], "C and D are one run");
}

#[test]
fn strict_namespace_and_shared_strings() {
    let ct = super::CT;
    let root = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wbx = r#"<x:workbook xmlns:x="http://purl.oclc.org/ooxml/spreadsheetml/main" xmlns:r="http://purl.oclc.org/ooxml/officeDocument/relationships"><x:sheets><x:sheet name="S" sheetId="1" r:id="rId1"/></x:sheets></x:workbook>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://purl.oclc.org/ooxml/officeDocument/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#;
    let sst = r#"<x:sst xmlns:x="http://purl.oclc.org/ooxml/spreadsheetml/main"><x:si><x:t xml:space="preserve"> lead &amp; trail </x:t></x:si><x:si><x:r><x:t>a</x:t></x:r><x:r><x:t>b_x000D_c</x:t></x:r></x:si></x:sst>"#;
    let ws = r#"<x:worksheet xmlns:x="http://purl.oclc.org/ooxml/spreadsheetml/main"><x:sheetData><x:row r="1"><x:c r="A1" t="s"><x:v>0</x:v></x:c><x:c r="B1" t="s"><x:v>1</x:v></x:c><x:c r="C1" t="s"><x:v>99</x:v></x:c></x:row></x:sheetData></x:worksheet>"#;
    let bytes = super::make_zip(&[
        ("[Content_Types].xml", ct.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("xl/workbook.xml", wbx.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/sharedStrings.xml", sst.as_bytes()),
        ("xl/worksheets/sheet1.xml", ws.as_bytes()),
    ]);
    let (wb, rep) = read_xlsx(&bytes).unwrap();
    let s = wb.sheet(0).unwrap();
    assert_eq!(s.value(at("A1")), Value::text(" lead & trail "));
    assert_eq!(s.value(at("B1")), Value::text("ab\rc"));
    assert_eq!(s.value(at("C1")), Value::Empty);
    assert!(rep.warnings.iter().any(|w| w.contains("shared strings")));
}

#[test]
fn early_shared_string_items_are_rewritten_without_losing_cell_text() {
    let rel = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#;
    let table = r#"<sst xmlns="http://schemas.microsoft.com/office/excel/2006/2"><sstItem><t>legacy text</t></sstItem></sst>"#;
    let body = r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData>"#;
    let source = minimal(body, &[("xl/sharedStrings.xml", table)], rel, "");
    let (wb, report) = read_xlsx(&source).unwrap();
    let text = Value::text("legacy text");
    assert_eq!(wb.sheets[0].value(at("A1")), text, "{:?}", report.warnings);
    let (back, _) = read_xlsx(&crate::write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(back.sheets[0].value(at("A1")), wb.sheets[0].value(at("A1")));
}

#[test]
fn hyperlinks_comments_tables_validation_filters() {
    let body = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>H</t></is></c></row></sheetData>
      <autoFilter ref="E1:F9"><filterColumn colId="0"><filters blank="1"><filter val="x"/><filter val="y"/></filters></filterColumn><filterColumn colId="1"><customFilters and="1"><customFilter operator="greaterThan" val="5"/><customFilter operator="lessThan" val="9"/></customFilters></filterColumn></autoFilter>
      <dataValidations count="2"><dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="1" sqref="B1:B5 D1"><formula1>"a,b,c"</formula1></dataValidation>
        <dataValidation type="whole" operator="between" errorStyle="warning" showDropDown="1" sqref="C1" prompt="p" promptTitle="pt" error="e" errorTitle="et"><formula1>1</formula1><formula2>10</formula2></dataValidation></dataValidations>
      <hyperlinks><hyperlink ref="A1" r:id="rId1" tooltip="tip"/><hyperlink ref="A2" location="Data!B2"/></hyperlinks>
      <printOptions gridLines="1" horizontalCentered="1"/><pageMargins left="0.5" right="0.5" top="1" bottom="1" header="0.4" footer="0.4"/>
      <headerFooter><oddHeader>&amp;CTitle</oddHeader><oddFooter>Page &amp;P</oddFooter></headerFooter>
      <rowBreaks count="1"><brk id="10" max="16383" man="1"/></rowBreaks>
      <sheetProtection sheet="1" formatCells="0" sort="0" password="CBEB"/>
      <tableParts count="1"><tablePart r:id="rId2"/></tableParts>
      <extLst><ext uri="{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}"><x14:dataValidations xmlns:x14="x" xmlns:xm="m" count="1"><x14:dataValidation type="list"><x14:formula1><xm:f>Other!$A$1:$A$3</xm:f></x14:formula1><xm:sqref>G1:G4</xm:sqref></x14:dataValidation></x14:dataValidations></ext>
        <ext uri="{05C60535-1F16-4fd2-B633-F4F36F0B64E0}"><x14:sparklineGroups xmlns:x14="x" xmlns:xm="m"><x14:sparklineGroup type="column" markers="1"><x14:colorSeries rgb="FF376092"/><x14:sparklines><x14:sparkline><xm:f>Data!A1:E1</xm:f><xm:sqref>F1</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext></extLst>"#;
    let sheet_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/a?b=1&amp;c=2" TargetMode="External"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/></Relationships>"#;
    let table = r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="7" name="T1" displayName="Sales" ref="A10:C14" totalsRowCount="1"><autoFilter ref="A10:C13"/><tableColumns count="3"><tableColumn id="1" name="Region" totalsRowLabel="Total"/><tableColumn id="2" name="Amount" totalsRowFunction="sum"/><tableColumn id="3" name="Tax" totalsRowFunction="custom"><calculatedColumnFormula>Sales[[#This Row],[Amount]]*0.1</calculatedColumnFormula><totalsRowFormula>SUBTOTAL(109,[Tax])</totalsRowFormula></tableColumn></tableColumns><tableStyleInfo name="TableStyleMedium9" showFirstColumn="0" showLastColumn="1" showRowStripes="1" showColumnStripes="0"/></table>"#;
    let comments = r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>Ann</author></authors><commentList><comment ref="B2" authorId="0"><text><r><rPr><b/></rPr><t>Ann:</t></r><r><t xml:space="preserve">
Check this</t></r></text></comment></commentList></comments>"#;
    let bytes = minimal(
        body,
        &[("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels), ("xl/tables/table1.xml", table), ("xl/comments1.xml", comments)],
        "",
        "",
    );
    let (wb, rep) = read_xlsx(&bytes).unwrap();
    let s = wb.sheet(0).unwrap();
    let h = s.hyperlinks.get(&at("A1")).unwrap();
    assert_eq!(h.target, "https://example.com/a?b=1&c=2");
    assert_eq!(h.tooltip.as_deref(), Some("tip"));
    assert_eq!(s.hyperlinks.get(&at("A2")).unwrap().target, "Data!B2");
    let c = s.comments.get(&at("B2")).unwrap();
    assert_eq!(c.author, "Ann");
    assert_eq!(c.text, "Check this");
    let t = &s.tables[0];
    assert_eq!(t.name, "Sales");
    assert!(t.totals_row && t.header_row && t.filter_button && t.last_col && t.banded_rows);
    assert_eq!(t.columns[0].totals_label.as_deref(), Some("Total"));
    assert_eq!(t.columns[1].totals, gridcraft_model::TotalsFn::Sum);
    assert_eq!(t.columns[2].totals_label.as_deref(), Some("SUBTOTAL(109,[Tax])"));
    assert!(t.columns[2].formula.is_some());
    assert_eq!(t.style, "TableStyleMedium9");
    assert_eq!(s.validations.len(), 3);
    assert_eq!(s.validations[0].f1, "\"a,b,c\"");
    assert_eq!(s.validations[0].ranges.len(), 2);
    let v2 = &s.validations[1];
    assert!(!v2.in_cell_dropdown);
    assert_eq!(v2.f2.as_deref(), Some("10"));
    assert_eq!(v2.error_style, gridcraft_model::ErrorStyle::Warning);
    assert_eq!(s.validations[2].f1, "=Other!$A$1:$A$3");
    let af = s.autofilter.as_ref().unwrap();
    assert_eq!(af.criteria.len(), 2);
    assert!(s.print.gridlines && s.print.center_h);
    assert_eq!(s.print.margins, [0.5, 0.5, 1.0, 1.0, 0.4, 0.4]);
    assert_eq!(s.print.header, "&CTitle");
    assert_eq!(s.print.row_breaks, vec![10]);
    let p = s.protection.as_ref().unwrap();
    assert!(p.format_cells && p.sort && !p.insert_rows && p.select_locked);
    // The legacy sheet password is imported (CBEB is the hash of "test") and verifies.
    let pw = p.password.as_ref().unwrap();
    assert!(pw.verify("test").unwrap() && !pw.verify("Test").unwrap());
    assert!(!rep.warnings.iter().any(|w| w.contains("password")), "{:?}", rep.warnings);
    assert_eq!(s.sparklines.len(), 1);
    assert_eq!(s.sparklines[0].kind, gridcraft_model::SparklineKind::Column);
}

#[test]
fn split_table_names_round_trip_without_changing_the_formula_name() {
    // Synthetic package based on the separate names in ECMA-376 Part 1 §18.5.1.2.
    let body = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Qty</t></is></c><c r="C1"><f>SUM(Sales_Data[Qty])</f></c></row><row r="2"><c r="A2"><v>7</v></c></row></sheetData><tableParts count="1"><tablePart r:id="rId1"/></tableParts>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/></Relationships>"#;
    let table = r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Sales-Data" displayName="Sales_Data" ref="A1:A2"><tableColumns count="1"><tableColumn id="1" name="Qty"/></tableColumns></table>"#;
    let source = minimal(body, &[("xl/worksheets/_rels/sheet1.xml.rels", rels), ("xl/tables/table1.xml", table)], "", "");
    let names = |bytes: &[u8]| {
        let mut pkg = crate::package::Package::open(bytes).unwrap();
        let xml = pkg.read_xml("xl/tables/table1.xml").unwrap().unwrap();
        (xml.attr("name").unwrap().to_owned(), xml.attr("displayName").unwrap().to_owned())
    };
    let check_formula = |bytes: &[u8]| {
        let (wb, _) = crate::read_xlsx(bytes).unwrap();
        let text = wb.sheets[0].cell(at("C1")).unwrap().formula.as_ref().unwrap().text();
        assert_eq!(text, "SUM(Sales_Data[Qty])");
        assert_eq!(wb.table("Sales_Data"), Some((0, 0)));
        assert_eq!(wb.table("Sales-Data"), None);
        wb
    };
    let mut wb = check_formula(&source);
    let saved = crate::write_xlsx(&wb).unwrap();
    assert_eq!(names(&saved), names(&source));
    check_formula(&saved);

    wb.rename_table(0, 0, "Revenue");
    let (name, display_name) = names(&crate::write_xlsx(&wb).unwrap());
    assert_eq!(name, display_name);
    assert_eq!(display_name, wb.sheets[0].tables[0].name);

    // An empty or whitespace-only object name names nothing: it reads as missing.
    for blank in ["", " ", "&#9; "] {
        let blank_name = table.replace("name=\"Sales-Data\"", &format!("name=\"{blank}\""));
        let source = minimal(body, &[("xl/worksheets/_rels/sheet1.xml.rels", rels), ("xl/tables/table1.xml", &blank_name)], "", "");
        let wb = check_formula(&source);
        assert_eq!(wb.sheets[0].tables[0].xlsx_name, None, "{blank:?}");
        let (name, display_name) = names(&crate::write_xlsx(&wb).unwrap());
        assert_eq!(name, display_name);
        assert_eq!(display_name, names(&source).1);
    }
}

/// The sheet's hyperlinks as written: cell, relationship target (external only), location.
fn written_links(bytes: &[u8]) -> Vec<(String, Option<String>, Option<String>)> {
    let mut pkg = crate::package::Package::open(bytes).unwrap();
    let rels = pkg.rels("xl/worksheets/sheet1.xml").unwrap();
    let sheet = pkg.read_xml("xl/worksheets/sheet1.xml").unwrap().unwrap();
    let Some(links) = sheet.child("hyperlinks") else { return vec![] };
    links
        .kids("hyperlink")
        .map(|h| {
            let rel = h.attr("id").map(|id| rels.iter().find(|r| r.id == id).unwrap());
            let target = rel.map(|r| {
                assert!(r.external && r.kind == "hyperlink", "{r:?}");
                r.target.clone()
            });
            (h.attr("ref").unwrap().to_string(), target, h.attr("location").map(str::to_string))
        })
        .collect()
}

/// A link to another file is a relationship (`TargetMode="External"`) in the file, with the place in
/// it as `location`. Saved as a bare `location`, Excel takes it for a place in this workbook and the
/// link no longer opens the file (#800). C16 is Apache POI's `WithMoreVariousData.xlsx`.
#[test]
fn hyperlink_to_another_file_stays_external() {
    let body = r#"<sheetData/><hyperlinks><hyperlink ref="C16" r:id="rId2"/><hyperlink ref="C17" r:id="rId3" location="Sheet1!A2"/>
      <hyperlink ref="C18" r:id="rId4"/><hyperlink ref="C19" location="Data!B2"/><hyperlink ref="C20" r:id="rId5"/></hyperlinks>"#;
    let rel = |id: &str, target: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{target}" TargetMode="External"/>"#
        )
    };
    let sheet_rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}{}{}{}</Relationships>"#,
        rel("rId2", "WithVariousData.xlsx"),
        rel("rId3", "Source.xlsx"),
        rel("rId4", r"..\Reports\Q1.xlsx"),
        rel("rId5", "https://example.com/a.xlsx"),
    );
    let bytes = minimal(body, &[("xl/worksheets/_rels/sheet1.xml.rels", &sheet_rels)], "", "");
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let s = wb.sheet(0).unwrap();
    assert!(s.hyperlinks[&at("C16")].external && !s.hyperlinks[&at("C19")].external);

    let some = |s: &str| Some(s.to_string());
    let links = written_links(&crate::write_xlsx(&wb).unwrap());
    assert_eq!(
        links,
        vec![
            ("C16".into(), some("WithVariousData.xlsx"), None),
            ("C17".into(), some("Source.xlsx"), some("Sheet1!A2")),
            ("C18".into(), some(r"..\Reports\Q1.xlsx"), None),
            ("C19".into(), None, some("Data!B2")),
            ("C20".into(), some("https://example.com/a.xlsx"), None),
        ]
    );
}

/// The file's structure, not the target text, decides a link's kind: a relationship is external and
/// a bare `location` is a place in this workbook even when it reads like a URL. Saving follows the
/// model's flag only, so neither kind turns into the other through a save and reopen.
#[test]
fn hyperlink_kind_follows_the_file_structure_not_the_text() {
    let body = r###"<sheetData/><hyperlinks><hyperlink ref="C1" location="http://a.example"/><hyperlink ref="C2" location="#http://a.example"/>
      <hyperlink ref="C3" r:id="rId1"/><hyperlink ref="C4" r:id="rId2" location="Sheet1!A2"/><hyperlink ref="C5" r:id="rId3"/>
      <hyperlink ref="C6" location="Data!B2"/><hyperlink ref="C7" location="mailto:me@a.example"/>
      <hyperlink ref="C9" location="file:report.xlsx"/><hyperlink ref="C10" location="##"/><hyperlink ref="C11" location="#'#Data'!A1"/>
      <hyperlink ref="C12" location="##NAME?"/><hyperlink ref="C13" r:id="rId4"/><hyperlink ref="C14" r:id="missing" location="Data!B2"/>
      <hyperlink ref="C15" r:id="missing"/></hyperlinks>"###;
    let rel = |id: &str, target: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{target}" TargetMode="External"/>"#
        )
    };
    let sheet_rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}{}{}{}</Relationships>"#,
        rel("rId1", "https://a.example/x"),
        rel("rId2", "https://a.example/book.xlsx"),
        rel("rId3", "mailto:me@a.example"),
        rel("rId4", "https://a.example/path#first#second"),
    );
    let mut wb = read_xlsx(&minimal(body, &[("xl/worksheets/_rels/sheet1.xml.rels", &sheet_rels)], "", "")).unwrap().0;
    // Built in the model too: an internal target that reads like a URL keeps its one marker.
    let link = gridcraft_model::Hyperlink { target: "#http://a.example".into(), tooltip: None, external: false };
    std::sync::Arc::make_mut(&mut wb.sheets[0]).hyperlinks.insert(at("C8"), link);
    let model = [
        ("C1", "#http://a.example", false),
        ("C2", "#http://a.example", false),
        ("C3", "https://a.example/x", true),
        ("C4", "https://a.example/book.xlsx#Sheet1!A2", true),
        ("C5", "mailto:me@a.example", true),
        ("C6", "Data!B2", false),
        ("C7", "#mailto:me@a.example", false),
        ("C8", "#http://a.example", false),
        ("C9", "#file:report.xlsx", false),
        ("C10", "##", false),
        ("C11", "'#Data'!A1", false),
        ("C12", "#NAME?", false),
        ("C13", "https://a.example/path#first#second", true),
        ("C14", "Data!B2", false),
    ];
    let some = |s: &str| Some(s.to_string());
    let written = vec![
        ("C1".to_string(), None, some("http://a.example")),
        ("C2".into(), None, some("http://a.example")),
        ("C3".into(), some("https://a.example/x"), None),
        ("C4".into(), some("https://a.example/book.xlsx"), some("Sheet1!A2")),
        ("C5".into(), some("mailto:me@a.example"), None),
        ("C6".into(), None, some("Data!B2")),
        ("C7".into(), None, some("mailto:me@a.example")),
        ("C8".into(), None, some("http://a.example")),
        ("C9".into(), None, some("file:report.xlsx")),
        ("C10".into(), None, some("##")),
        ("C11".into(), None, some("'#Data'!A1")),
        ("C12".into(), None, some("#NAME?")),
        ("C13".into(), some("https://a.example/path"), some("first#second")),
        ("C14".into(), None, some("Data!B2")),
    ];
    for cycle in 0..2 {
        let links = &wb.sheet(0).unwrap().hyperlinks;
        assert_eq!(links.len(), model.len());
        for (cell, target, external) in model {
            let h = &links[&at(cell)];
            assert_eq!((h.target.as_str(), h.external), (target, external), "{cell}, cycle {cycle}");
        }
        let saved = crate::write_xlsx(&wb).unwrap();
        assert_eq!(written_links(&saved), written, "cycle {cycle}");
        wb = read_xlsx(&saved).unwrap().0;
    }
}

/// MS-OI29500 §18.3.1.47 allows zero-length locations. An empty location is not the
/// same as no destination attributes, even though neither can be followed to a cell.
#[test]
fn an_empty_hyperlink_location_survives_xlsx_round_trips() {
    let sheet = r#"<sheetData/><hyperlinks><hyperlink ref="C1" location="" tooltip="Empty"/><hyperlink ref="C2"/></hyperlinks>"#;
    let mut wb = read_xlsx(&minimal(sheet, &[], "", "")).unwrap().0;
    for _ in 0..2 {
        let links = &wb.sheet(0).unwrap().hyperlinks;
        assert_eq!(links.len(), 1);
        let link = &links[&at("C1")];
        assert_eq!((link.target.as_str(), link.external, link.tooltip.as_deref()), ("", false, Some("Empty")));
        let saved = crate::write_xlsx(&wb).unwrap();
        assert_eq!(written_links(&saved), [("C1".into(), None, Some(String::new()))]);
        wb = read_xlsx(&saved).unwrap().0;
    }
}

#[test]
fn drawing_with_picture_and_chart() {
    let png: &[u8] = b"\x89PNG\r\n\x1a\nfakeimagedata";
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>95250</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>7</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="P" descr="logo"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/></xdr:blipFill><xdr:spPr/></xdr:pic><xdr:clientData/></xdr:twoCellAnchor>
      <xdr:oneCellAnchor><xdr:from><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="4572000" cy="2743200"/>
        <xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="3" name="C"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId2"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor>
      <xdr:twoCellAnchor editAs="absolute"><xdr:from><xdr:col>7</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:sp><xdr:nvSpPr><xdr:cNvPr id="4" name="S"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let chart = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea>
      <c:barChart><c:barDir val="bar"/><c:grouping val="stacked"/><c:ser><c:idx val="0"/><c:tx><c:strRef><c:f>Data!$B$1</c:f></c:strRef></c:tx><c:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></c:spPr><c:cat><c:strRef><c:f>Data!$A$2:$A$5</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>Data!$B$2:$B$5</c:f></c:numRef></c:val></c:ser><c:dLbls><c:showVal val="1"/></c:dLbls><c:axId val="1"/><c:axId val="2"/></c:barChart>
      <c:lineChart><c:grouping val="standard"/><c:ser><c:idx val="1"/><c:tx><c:v>Lit</c:v></c:tx><c:val><c:numRef><c:f>Data!$C$2:$C$5</c:f></c:numRef></c:val></c:ser><c:axId val="3"/><c:axId val="4"/></c:lineChart>
      <c:catAx><c:axId val="1"/><c:title><c:tx><c:rich><a:p><a:r><a:t>Region</a:t></a:r></a:p></c:rich></c:tx></c:title></c:catAx><c:valAx><c:axId val="2"/><c:majorGridlines/></c:valAx></c:plotArea><c:legend><c:legendPos val="t"/></c:legend></c:chart></c:chartSpace>"#;
    let drels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/></Relationships>"#;
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let body = r#"<sheetData/><drawing r:id="rId1"/>"#;
    let mut bytes = minimal(
        body,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", srels),
            ("xl/drawings/drawing1.xml", drawing),
            ("xl/drawings/_rels/drawing1.xml.rels", drels),
            ("xl/charts/chart1.xml", chart),
        ],
        "",
        "",
    );
    // Add the binary image by rebuilding with it.
    {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
        let mut parts: Vec<(String, Vec<u8>)> = vec![];
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut d = vec![];
            std::io::Read::read_to_end(&mut f, &mut d).unwrap();
            parts.push((f.name().unwrap().to_string(), d));
        }
        parts.push(("xl/media/image1.png".into(), png.to_vec()));
        let refs: Vec<(&str, &[u8])> = parts.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        bytes = super::make_zip(&refs);
    }
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let s = wb.sheet(0).unwrap();
    let img = &s.images[0];
    assert_eq!(*img.data, png);
    assert_eq!(img.mime, "image/png");
    assert_eq!(img.alt, "logo");
    assert_eq!(img.anchor.cell, at("B3"));
    assert_eq!(img.anchor.dx, 10.0);
    assert_eq!(img.anchor.width, 118.0);
    assert_eq!(img.anchor.height, 100.0);
    // A plain twoCellAnchor is "Move and size with cells".
    assert_eq!(img.anchor.mode, gridcraft_model::AnchorMode::MoveAndSize);
    let ch = &s.charts[0];
    assert_eq!(ch.kind, gridcraft_model::ChartKind::Combo);
    assert_eq!(ch.title.as_deref(), Some("Sales"));
    assert_eq!(ch.anchor.width, 480.0);
    // A oneCellAnchor is "Move but don't size with cells".
    assert_eq!(ch.anchor.mode, gridcraft_model::AnchorMode::MoveOnly);
    assert_eq!(ch.series.len(), 2);
    assert_eq!(ch.series[0].name.as_deref(), Some("Data!$B$1"));
    assert_eq!(ch.series[0].categories.as_deref(), Some("Data!$A$2:$A$5"));
    assert_eq!(ch.series[0].color, Some(Color::Rgb(0xFF0000)));
    assert_eq!(ch.series[1].name.as_deref(), Some("Lit"));
    assert!(ch.series[1].secondary);
    assert_eq!(ch.series[1].kind, Some(gridcraft_model::ChartKind::LineMarkers));
    assert!(ch.data_labels && ch.gridlines);
    assert_eq!(ch.legend, gridcraft_model::LegendPos::Top);
    assert_eq!(ch.x_title.as_deref(), Some("Region"));
    // A twoCellAnchor with editAs="absolute" is "Don't move or size with cells".
    let sp = &s.shapes[0];
    assert_eq!(sp.kind, gridcraft_model::ShapeKind::Ellipse);
    assert_eq!(sp.anchor.mode, gridcraft_model::AnchorMode::Absolute);
}

const DIAGRAM_DATA: &str = r#"<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram"><dgm:extLst><dgm:ext uri="test"><dsp:dataModelExt relId='rId1' /></dgm:ext></dgm:extLst></dgm:dataModel>"#;
const DIAGRAM_PAYLOAD: &str = r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm='rId9' r:lo='rId10' r:qs='rId11' r:cs='rId12' /></a:graphicData>"#;
const DIAGRAM_CACHE: &str = r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><dsp:spTree><dsp:pic r:embed="rId1"/></dsp:spTree></dsp:drawing>"#;

fn diagram_fixture(drawing: &str, chart: Option<&str>) -> Vec<u8> {
    let drawing = drawing.replace("DIAGRAM_PAYLOAD", DIAGRAM_PAYLOAD);
    let model = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
        <Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2007/relationships/diagramDrawing" Target="../diagrams/cache.xml"/>
        <Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramData" Target="../diagrams/data.xml"/>
        <Relationship Id="rId10" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramLayout" Target="../diagrams/layout.xml"/>
        <Relationship Id="rId11" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramQuickStyle" Target="../diagrams/style.xml"/>
        <Relationship Id="rId12" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/diagramColors" Target="../diagrams/colors.xml"/>"#;
    let others = if chart.is_some() {
        r#"<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/>"#
    } else {
        ""
    };
    let drels = format!("{model}{others}</Relationships>");
    let cache_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="image.xml"/></Relationships>"#;
    let data_rels = r##"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="location" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="#Data!A1"/></Relationships>"##;
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let mut parts: Vec<(&str, &str)> = vec![
        ("xl/worksheets/_rels/sheet1.xml.rels", srels),
        ("xl/drawings/drawing1.xml", &drawing),
        ("xl/drawings/_rels/drawing1.xml.rels", &drels),
        ("xl/diagrams/data.xml", DIAGRAM_DATA),
        ("xl/diagrams/layout.xml", "<layout/>"),
        ("xl/diagrams/style.xml", "<style/>"),
        ("xl/diagrams/colors.xml", "<colors/>"),
        ("xl/diagrams/cache.xml", DIAGRAM_CACHE),
        ("xl/diagrams/_rels/cache.xml.rels", cache_rels),
        ("xl/diagrams/_rels/data.xml.rels", data_rels),
        ("xl/diagrams/image.xml", "cached image bytes"),
    ];
    if let Some(chart) = chart {
        parts.extend([("xl/charts/chart1.xml", chart), ("xl/media/image1.png", "fake image data")]);
    }
    minimal(r#"<sheetData/><drawing r:id="rId1"/>"#, &parts, "", "")
}

fn drawing_part(pkg: &mut crate::package::Package<'_>) -> String {
    let wb = pkg.rels("").unwrap().into_iter().find(|r| r.kind == "officeDocument").unwrap().target;
    let sh = pkg.rels(&wb).unwrap().into_iter().find(|r| r.kind == "worksheet").unwrap().target;
    pkg.rels(&sh).unwrap().into_iter().find(|r| r.kind == "drawing").unwrap().target
}

#[test]
fn grouped_objects_import_as_groups_through_nested_group_transforms() {
    // Columns are 64 px and rows 20 px. The anchor spans B2:F12 (x 64, y 20, 256 × 200 px). The
    // outer group's child box (offset 100,50 px, extent 512 × 400 px) fills it at half scale; the
    // nested group sits at child 356,250 (256 × 200) → sheet 192,120 (128 × 100) and maps its own
    // child box (0,0, 1280 × 1000 px) at a further tenth. The opaque diagram is at the back.
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Outer"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="952500" y="476250"/><a:chExt cx="4876800" cy="3810000"/></a:xfrm></xdr:grpSpPr>
          <xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="7" name="D"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="952500" y="476250"/><a:ext cx="952500" cy="952500"/></xdr:xfrm>
            <a:graphic>DIAGRAM_PAYLOAD</a:graphic></xdr:graphicFrame>
          <xdr:pic><xdr:nvPicPr><xdr:cNvPr id="3" name="P" descr="banner"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId3"/></xdr:blipFill>
            <xdr:spPr><a:xfrm><a:off x="1333500" y="952500"/><a:ext cx="1219200" cy="762000"/></a:xfrm></xdr:spPr></xdr:pic>
          <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="4" name="Inner"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
            <xdr:grpSpPr><a:xfrm><a:off x="3390900" y="2381250"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="0" y="0"/><a:chExt cx="12192000" cy="9525000"/></a:xfrm></xdr:grpSpPr>
            <xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="5" name="C"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="3048000" y="2381250"/><a:ext cx="6096000" cy="4762500"/></xdr:xfrm>
              <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId2"/></a:graphicData></a:graphic></xdr:graphicFrame>
            <xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="6" name="T"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="6096000" cy="2381250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr>
              <xdr:txBody><a:bodyPr/><a:p><a:r><a:t>Label</a:t></a:r></a:p></xdr:txBody></xdr:sp>
          </xdr:grpSp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let chart = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:val><c:numRef><c:f>Data!$A$1:$A$3</c:f></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#;
    let (wb, rep) = read_xlsx(&diagram_fixture(drawing, Some(chart))).unwrap();
    let s = wb.sheet(0).unwrap();
    assert!(rep.warnings.iter().all(|w| w == "no styles part"), "{:?}", rep.warnings);
    assert_eq!(s.opaque_drawings.len(), 1);
    assert_eq!(s.opaque_drawings[0].anchor.cell, at("B2"));
    assert!(s.object_ref(s.opaque_drawings[0].id).is_none());
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert_eq!(s.images.len(), 1);
    let img = &s.images[0].anchor;
    assert_eq!(s.images[0].alt, "banner");
    assert_eq!(img.cell, at("B3"));
    assert!(near(img.dx, 20.0) && near(img.dy, 5.0) && near(img.width, 64.0) && near(img.height, 40.0), "{img:?}");
    assert_eq!(img.mode, AnchorMode::MoveOnly);
    assert_eq!(s.charts.len(), 1);
    let ch = &s.charts[0].anchor;
    assert_eq!(ch.cell, at("D8"));
    assert!(near(ch.dx, 32.0) && near(ch.dy, 5.0) && near(ch.width, 64.0) && near(ch.height, 50.0), "{ch:?}");
    assert_eq!(ch.mode, AnchorMode::MoveOnly);
    assert_eq!(s.shapes.len(), 1);
    let sp = &s.shapes[0].anchor;
    assert_eq!((sp.cell, s.shapes[0].text.as_str()), (at("D7"), "Label"));
    assert!(near(sp.dx, 0.0) && near(sp.dy, 0.0) && near(sp.width, 64.0) && near(sp.height, 25.0), "{sp:?}");

    // The outer group holds the diagram, picture and nested group in drawing order.
    let structure = |s: &gridcraft_model::Sheet| {
        let outer = s.groups.iter().find(|g| g.name == "Outer").unwrap().clone();
        let inner = s.groups.iter().find(|g| g.name == "Inner").unwrap().clone();
        assert_eq!(s.groups.len(), 2);
        assert_eq!(outer.members, vec![DrawingRef::Opaque(s.opaque_drawings[0].id), DrawingRef::Image(s.images[0].id), DrawingRef::Group(inner.id)]);
        assert_eq!(inner.members, vec![DrawingRef::Chart(s.charts[0].id), DrawingRef::Shape(s.shapes[0].id)]);
        assert_eq!((outer.anchor.mode, inner.anchor.mode), (AnchorMode::MoveOnly, AnchorMode::MoveOnly));
        assert_eq!(s.outer_group(DrawingRef::Shape(s.shapes[0].id)), Some(outer.id));
        (outer, inner)
    };
    let (outer, inner) = structure(s);
    assert_eq!(outer.anchor.cell, at("B2"));
    assert!(near(outer.anchor.width, 256.0) && near(outer.anchor.height, 200.0), "{:?}", outer.anchor);
    assert_eq!((outer.child_offset, outer.child_extent), ((952500, 476250), (4876800, 3810000)));
    assert_eq!(inner.anchor.cell, at("D7"));
    assert!(near(inner.anchor.width, 128.0) && near(inner.anchor.height, 100.0), "{:?}", inner.anchor);
    assert_eq!((inner.child_offset, inner.child_extent), ((0, 0), (12192000, 9525000)));

    // The diagram's graph, original payload and group geometry survive repeated saves.
    let saved = crate::write_xlsx(&wb).unwrap();
    assert_saved_group_drawing(&saved);
    assert_diagram_graph(&saved);
    // Reopened: the same groups and members in the same places.
    let (back, rep) = read_xlsx(&saved).unwrap();
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    let b = back.sheet(0).unwrap();
    let (bo, _) = structure(b);
    let same = |x: &gridcraft_model::Anchor, y: &gridcraft_model::Anchor| {
        x.cell == y.cell && near(x.dx, y.dx) && near(x.dy, y.dy) && near(x.width, y.width) && near(x.height, y.height) && x.mode == y.mode
    };
    assert!(same(&b.images[0].anchor, img), "{:?}", b.images[0].anchor);
    assert!(same(&b.charts[0].anchor, ch), "{:?}", b.charts[0].anchor);
    assert!(same(&b.shapes[0].anchor, sp), "{:?}", b.shapes[0].anchor);
    assert!(same(&b.opaque_drawings[0].anchor, &s.opaque_drawings[0].anchor));
    assert!(same(&bo.anchor, &outer.anchor));
    assert_eq!((bo.child_offset, bo.child_extent), (outer.child_offset, outer.child_extent));
    let again = crate::write_xlsx(&back).unwrap();
    assert_saved_group_drawing(&again);
    assert_diagram_graph(&again);
}

fn assert_saved_group_drawing(saved: &[u8]) {
    let mut pkg = crate::package::Package::open(saved).unwrap();
    let drawing = drawing_part(&mut pkg);
    let x = pkg.read_xml(&drawing).unwrap().unwrap();
    assert_eq!(x.children.len(), 1);
    let anchor = &x.children[0];
    assert_eq!(anchor.attr("editAs"), Some("oneCell"));
    let g = anchor.child("grpSp").unwrap();
    assert_eq!(g.path(&["nvGrpSpPr", "cNvPr"]).and_then(|c| c.attr("name")), Some("Outer"));
    let kinds = |g: &crate::xml::El| g.children.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    assert_eq!(kinds(g), vec!["nvGrpSpPr", "grpSpPr", "graphicFrame", "pic", "grpSp"]);
    let pair = |e: Option<&crate::xml::El>, a: &str, b: &str| e.map(|e| (e.attr_i64(a).unwrap(), e.attr_i64(b).unwrap())).unwrap();
    let close = |(a, b): (i64, i64), (c, d): (i64, i64)| (a - c).abs() <= 2 && (b - d).abs() <= 2;
    let pic_xf = g.path(&["pic", "spPr", "xfrm"]);
    assert!(close(pair(pic_xf.and_then(|x| x.child("off")), "x", "y"), (1333500, 952500)));
    assert!(close(pair(pic_xf.and_then(|x| x.child("ext")), "cx", "cy"), (1219200, 762000)));
    let ig = g.child("grpSp").unwrap();
    assert_eq!(kinds(ig), vec!["nvGrpSpPr", "grpSpPr", "graphicFrame", "sp"]);
    let ch_xf = ig.path(&["graphicFrame", "xfrm"]);
    assert!(close(pair(ch_xf.and_then(|x| x.child("off")), "x", "y"), (3048000, 2381250)));
    assert!(close(pair(ch_xf.and_then(|x| x.child("ext")), "cx", "cy"), (6096000, 4762500)));
    let sp_xf = ig.path(&["sp", "spPr", "xfrm"]);
    assert!(close(pair(sp_xf.and_then(|x| x.child("off")), "x", "y"), (0, 0)));
}

fn assert_diagram_graph(saved: &[u8]) {
    let mut pkg = crate::package::Package::open(saved).unwrap();
    let drawing = drawing_part(&mut pkg);
    let xml = String::from_utf8(pkg.read(&drawing).unwrap().unwrap()).unwrap();
    assert!(xml.contains(DIAGRAM_PAYLOAD));
    let rels = pkg.rels(&drawing).unwrap();
    let want = |id: &str, kind: &str| {
        let mut selected = rels.iter().filter(|r| r.id == id);
        let r = selected.next().unwrap();
        assert_eq!(r.kind, kind);
        assert!(!r.external && selected.next().is_none());
        r.target.as_str()
    };
    let data = want("rId9", "diagramData");
    let cache = want("rId1", "diagramDrawing");
    assert_eq!(pkg.read(data).unwrap().unwrap(), DIAGRAM_DATA.as_bytes());
    assert_eq!(pkg.read(cache).unwrap().unwrap(), DIAGRAM_CACHE.as_bytes());
    for (id, kind, expected) in
        [("rId10", "diagramLayout", "<layout/>"), ("rId11", "diagramQuickStyle", "<style/>"), ("rId12", "diagramColors", "<colors/>")]
    {
        assert_eq!(pkg.read(want(id, kind)).unwrap().unwrap(), expected.as_bytes());
    }
    let cache_rels = pkg.rels(cache).unwrap();
    let image = cache_rels.iter().find(|r| r.id == "rId1" && r.kind == "image").unwrap();
    assert_eq!(pkg.read(&image.target).unwrap().unwrap(), b"cached image bytes");
    let model_image = rels.iter().find(|r| r.kind == "image").unwrap();
    assert_ne!(model_image.id, "rId1");
    assert!(xml.contains(&format!("r:embed=\"{}\"", model_image.id)));
    let data_rels = pkg.read_xml(&craft_opc::rels_path(data)).unwrap().unwrap();
    let local = data_rels.child("Relationship").unwrap();
    assert_eq!(local.attr("Target"), Some("#Data!A1"));
    assert!(local.attr("TargetMode").is_none());
}

#[test]
fn link_only_picture_keeps_qualified_payload_and_external_target() {
    // Exercise inherited namespace bindings, escaped target text and a non-rId identifier.
    let pic = r#"<p:pic macro=''><p:nvPicPr><p:cNvPr id='12' name='Link'><a:hlinkClick q:id='local-link'/></p:cNvPr><p:cNvPicPr/></p:nvPicPr><p:blipFill><a:blip q:link='external-image' /><!-- untouched --></p:blipFill><p:spPr/></p:pic>"#;
    let drawing = format!(
        r#"<p:wsDr xmlns:p="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:oneCellAnchor xmlns:q="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:from><p:col>2</p:col><p:colOff>10</p:colOff><p:row>4</p:row><p:rowOff>30</p:rowOff></p:from><p:ext cx="12345" cy="56789"/>{pic}<p:clientData/></p:oneCellAnchor></p:wsDr>"#
    );
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/source.xml"/></Relationships>"#;
    let drels = r##"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="external-image" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="https://example.invalid/a?x=1&amp;y=%20" TargetMode="External"/><Relationship Id="local-link" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="#Sheet1!A1"/></Relationships>"##;
    let input = minimal(
        r#"<sheetData/><drawing r:id="rId1"/>"#,
        &[("xl/worksheets/_rels/sheet1.xml.rels", srels), ("xl/drawings/source.xml", &drawing), ("xl/drawings/_rels/source.xml.rels", drels)],
        "",
        "",
    );
    let strict = super::passthrough_tests::strict_kept::strict_copy(&input);
    for input in [&input, &strict] {
        let (wb, rep) = read_xlsx(input).unwrap();
        assert!(rep.warnings.iter().all(|w| w == "no styles part"), "{:?}", rep.warnings);
        let s = wb.sheet(0).unwrap();
        assert!(s.images.is_empty());
        let o = &s.opaque_drawings[0];
        assert_eq!(o.anchor.cell, at("C5"));
        assert_eq!(o.anchor.mode, AnchorMode::MoveOnly);
        assert!(o.package.parts.is_empty());
        let saved = crate::write_xlsx(&wb).unwrap();
        let mut pkg = crate::package::Package::open(&saved).unwrap();
        let name = drawing_part(&mut pkg);
        let xml = String::from_utf8(pkg.read(&name).unwrap().unwrap()).unwrap();
        assert!(xml.contains(pic.split_once(" macro").unwrap().1));
        assert!(!xml.contains("http://purl.oclc.org/ooxml"));
        let rel_xml = pkg.read_xml(&craft_opc::rels_path(&name)).unwrap().unwrap();
        let local = rel_xml.kids("Relationship").find(|r| r.attr("Id") == Some("local-link")).unwrap();
        assert_eq!(local.attr("Type"), Some("http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink"));
        assert_eq!(local.attr("Target"), Some("#Sheet1!A1"));
        assert!(local.attr("TargetMode").is_none());
        assert!(rel_xml.kids("Relationship").all(|r| r.attr("Type").is_some_and(|t| !t.contains("http://purl.oclc.org/ooxml"))));
        let rels = pkg.rels(&name).unwrap();
        assert_eq!(rels.len(), 2);
        let image = rels.iter().find(|r| r.id == "external-image").unwrap();
        assert_eq!((image.kind.as_str(), image.target.as_str(), image.external), ("image", "https://example.invalid/a?x=1&y=%20", true));
        let (back, rep) = read_xlsx(&saved).unwrap();
        let s = back.sheet(0).unwrap();
        assert!(rep.warnings.is_empty() && s.images.is_empty());
        assert_eq!(s.opaque_drawings[0].anchor, o.anchor);
    }
}

#[test]
fn edited_nested_group_keeps_member_scale_on_roundtrip() {
    use gridcraft_model::DrawingRef;

    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Outer"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="952500" y="476250"/><a:chExt cx="4876800" cy="3810000"/></a:xfrm></xdr:grpSpPr>
          <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="4" name="Inner"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
            <xdr:grpSpPr><a:xfrm><a:off x="3390900" y="2381250"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="0" y="0"/><a:chExt cx="12192000" cy="9525000"/></a:xfrm></xdr:grpSpPr>
            <xdr:sp><xdr:nvSpPr><xdr:cNvPr id="5" name="Keep"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="3048000" y="2381250"/><a:ext cx="6096000" cy="4762500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>Keep</a:t></a:r></a:p></xdr:txBody></xdr:sp>
            <xdr:sp><xdr:nvSpPr><xdr:cNvPr id="6" name="Erase"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="6096000" cy="2381250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>Erase</a:t></a:r></a:p></xdr:txBody></xdr:sp>
          </xdr:grpSp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let (mut wb, _) = read_xlsx(&with_drawing(drawing)).unwrap();
    let before = {
        let s = wb.sheet(0).unwrap();
        shape_box(s, "Keep")
    };
    let (outer_scale, inner_scale) = {
        let s = wb.sheet(0).unwrap();
        let outer = s.groups.iter().find(|g| g.name == "Outer").unwrap();
        let inner = s.groups.iter().find(|g| g.name == "Inner").unwrap();
        (outer.child_extent.0 as f64 / outer.anchor.width as f64, inner.child_extent.0 as f64 / inner.anchor.width as f64)
    };
    {
        let s = wb.sheet_mut(0).unwrap();
        let erased = s.shapes.iter().find(|sh| sh.text == "Erase").unwrap().id;
        s.remove_from_group(DrawingRef::Shape(erased));
        s.shapes.retain(|sh| sh.id != erased);
    }
    let saved = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&saved).unwrap();
    let x = pkg.read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
    let outer = x.children[0].child("grpSp").unwrap();
    let inner = outer.child("grpSp").unwrap();
    let outer_xf = outer.path(&["grpSpPr", "xfrm"]).unwrap();
    let inner_xf = inner.path(&["grpSpPr", "xfrm"]).unwrap();
    let inner_ext = xfrm_at(inner_xf, "ext");
    let inner_child_ext = xfrm_at(inner_xf, "chExt");
    let actual_scale = inner_ext.0 as f64 / inner_child_ext.0 as f64;
    let expected_scale = outer_scale / inner_scale;
    assert!((actual_scale - expected_scale).abs() < 1e-9, "nested scale {actual_scale} != {expected_scale}");
    assert!(xfrm_at(outer_xf, "ext").0 > 0);
    let (back, _) = read_xlsx(&saved).unwrap();
    assert!(near_box(shape_box(back.sheet(0).unwrap(), "Keep"), before));
}

/// A package whose one sheet has the drawing part `drawing`.
fn with_drawing(drawing: &str) -> Vec<u8> {
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    minimal(r#"<sheetData/><drawing r:id="rId1"/>"#, &[("xl/worksheets/_rels/sheet1.xml.rels", srels), ("xl/drawings/drawing1.xml", drawing)], "", "")
}

#[test]
fn drawing_anchor_spelling_survives_metric_changes_and_two_saves() {
    use crate::XlsxKind;
    use gridcraft_model::{ObjKind, ObjRef};
    const NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
    let marker = |tag, col, col_off, row, row_off| {
        format!(
            "<xdr:{tag}><xdr:col>{col}</xdr:col><xdr:colOff>{col_off}</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>{row_off}</xdr:rowOff></xdr:{tag}>"
        )
    };
    let from = marker("from", 2, -125987, 3, 990077);
    let to = marker("to", 9, 2990011, 10, -313117);
    let placements = [
        ("twoCellAnchor", "", format!("{from}{to}")),
        ("twoCellAnchor", " editAs=\"twoCell\"", format!("{from}{to}")),
        ("twoCellAnchor", " editAs=\"oneCell\"", format!("{from}{to}")),
        ("twoCellAnchor", " editAs=\"absolute\"", format!("{from}{to}")),
        ("oneCellAnchor", "", format!("{from}<xdr:ext cx=\"1990333\" cy=\"1770111\"/>")),
        ("absoluteAnchor", "", "<xdr:pos x=\"-113987\" y=\"2990199\"/><xdr:ext cx=\"1990333\" cy=\"1770111\"/>".into()),
    ];
    let mut drawing = format!(r#"<xdr:wsDr xmlns:xdr="{NS}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">"#);
    for (i, (tag, attrs, fields)) in placements.iter().enumerate() {
        let id = 90 - i;
        drawing.push_str(&format!(r#"<xdr:{tag}{attrs}>{fields}<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{id}" name="Fixture &amp; {i}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"/></xdr:spPr></xdr:sp><xdr:clientData/></xdr:{tag}>"#));
    }
    drawing.push_str("</xdr:wsDr>");
    let original = with_drawing(&drawing);
    for kind in [XlsxKind::Workbook, XlsxKind::MacroWorkbook] {
        let (mut wb, _) = read_xlsx(&original).unwrap();
        let sh = wb.sheet_mut(0).unwrap();
        sh.default_col_width = 113.0;
        sh.default_row_height = 31.0;
        let read_part = |bytes: &[u8]| crate::package::Package::open(bytes).unwrap().read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
        let source = read_part(&original);
        let verify = |bytes: &[u8]| {
            let part = read_part(bytes);
            assert_eq!(part.children.len(), placements.len());
            for (i, (src, out)) in source.children.iter().zip(&part.children).enumerate() {
                assert_eq!(out.name, src.name);
                assert_eq!(out.attr("editAs"), src.attr("editAs"));
                for tag in ["from", "to"] {
                    for field in ["col", "colOff", "row", "rowOff"] {
                        let field = |a: &crate::xml::El| a.path(&[tag, field]).map(|e| e.text.clone());
                        assert_eq!(field(out), field(src));
                    }
                }
                for (tag, attrs) in [("pos", ["x", "y"]), ("ext", ["cx", "cy"])] {
                    for attr in attrs {
                        assert_eq!(out.child(tag).and_then(|e| e.attr(attr)), src.child(tag).and_then(|e| e.attr(attr)));
                    }
                }
                let nv = out.path(&["sp", "nvSpPr", "cNvPr"]).unwrap();
                assert_eq!(nv.attr("id").unwrap().parse::<usize>().unwrap(), 90 - i);
                assert_eq!(nv.attr("name").unwrap(), format!("Fixture & {i}"));
            }
        };
        let saved = crate::write_xlsx_as(&wb, kind).unwrap();
        verify(&saved);
        let (mut wb, _) = read_xlsx(&saved).unwrap();
        verify(&crate::write_xlsx_as(&wb, kind).unwrap());

        let sh = wb.sheet_mut(0).unwrap();
        let object = ObjRef::new(ObjKind::Shape, sh.shapes[4].id);
        let original = sh.object_anchor(object).unwrap();
        sh.object_anchor_mut(object).unwrap().width += 20.0;
        *sh.object_anchor_mut(object).unwrap() = original;
        let edited = read_part(&crate::write_xlsx_as(&wb, kind).unwrap());
        assert_eq!(edited.children[4].name, "twoCellAnchor", "an edit must not revive the old one-cell encoding");
        assert_eq!(edited.children[5].name, "absoluteAnchor", "the unrelated object was not edited");
    }
}

#[test]
fn drawing_anchor_preserves_nested_transform_presence_and_precision() {
    use gridcraft_model::{ObjKind, ObjRef};
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:oneCellAnchor><xdr:from><xdr:col>2</xdr:col><xdr:colOff>-117</xdr:colOff><xdr:row>4</xdr:row><xdr:rowOff>771113</xdr:rowOff></xdr:from><xdr:ext cx="1990333" cy="1770111"/>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="8" name="Outer"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm><a:off x="-3" y="75"/><a:ext cx="1990333" cy="1770111"/></a:xfrm></xdr:grpSpPr>
          <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="21" name="Inner"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
            <xdr:grpSpPr><a:xfrm><a:off x="1234" y="5678"/><a:ext cx="1340000" cy="989911"/><a:chOff x="-9007199254740993" y="-147"/><a:chExt cx="9007199254740993" cy="2325011"/></a:xfrm></xdr:grpSpPr>
            <xdr:sp><xdr:nvSpPr><xdr:cNvPr id="9" name="Leaf"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="-8507199254740993" y="100"/><a:ext cx="3000000000000000" cy="1000011"/></a:xfrm><a:prstGeom prst="rect"/></xdr:spPr></xdr:sp>
          </xdr:grpSp>
        </xdr:grpSp><xdr:clientData/></xdr:oneCellAnchor>
    </xdr:wsDr>"#;
    let read_part = |bytes: &[u8]| crate::package::Package::open(bytes).unwrap().read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
    let bytes = with_drawing(drawing);
    let source = read_part(&bytes);
    let exact = |bytes: &[u8]| {
        let part = read_part(bytes);
        assert_eq!(part.children[0].name, "oneCellAnchor");
        let mut want = source.children[0].child("grpSp").unwrap();
        let mut actual = part.children[0].child("grpSp").unwrap();
        for depth in 0..2 {
            let wx = want.path(&["grpSpPr", "xfrm"]).unwrap();
            let ax = actual.path(&["grpSpPr", "xfrm"]).unwrap();
            for tag in ["off", "ext", "chOff", "chExt"] {
                assert_eq!(ax.child(tag).map(|_| xfrm_at(ax, tag)), wx.child(tag).map(|_| xfrm_at(wx, tag)), "{tag}");
            }
            let nv = |e: &crate::xml::El| e.path(&["nvGrpSpPr", "cNvPr"]).unwrap().attr_u32("id");
            assert_eq!(nv(actual), nv(want));
            if depth == 0 {
                (want, actual) = (want.child("grpSp").unwrap(), actual.child("grpSp").unwrap());
            }
        }
    };
    let (mut wb, _) = read_xlsx(&bytes).unwrap();
    wb.sheet_mut(0).unwrap().default_row_height = 31.0;
    let saved = crate::write_xlsx(&wb).unwrap();
    exact(&saved);
    let (mut back, _) = read_xlsx(&saved).unwrap();
    exact(&crate::write_xlsx(&back).unwrap());

    // A direct edit to the effective default child space also invalidates placement.
    let mut edited = back.clone();
    edited.sheet_mut(0).unwrap().groups.iter_mut().find(|g| g.name == "Outer").unwrap().child_offset.0 += 1;
    assert_eq!(read_part(&crate::write_xlsx(&edited).unwrap()).children[0].name, "twoCellAnchor");

    let sh = back.sheet_mut(0).unwrap();
    let member = ObjRef::new(ObjKind::Shape, sh.shapes[0].id);
    sh.object_anchor_mut(member).unwrap().width += 12.0;
    let edited = read_part(&crate::write_xlsx(&back).unwrap());
    assert_eq!(edited.children[0].name, "twoCellAnchor");
    let group = edited.children[0].child("grpSp").unwrap().child("grpSp").unwrap();
    assert_ne!(xfrm_at(group.path(&["grpSpPr", "xfrm"]).unwrap(), "ext"), (1340000, 989911));
}

/// A shape whose nonvisual ID is the placeholder 0 keeps its name (macros and the Selection
/// Pane find shapes by name) and gets a fresh, unique ID.
#[test]
fn drawing_name_survives_a_placeholder_nonvisual_id() {
    let shape = |id: u32, name: &str, row: u32| {
        format!(
            r#"<xdr:oneCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="381000" cy="381000"/><xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{id}" name="{name}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"/></xdr:spPr></xdr:sp><xdr:clientData/></xdr:oneCellAnchor>"#
        )
    };
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">{}{}</xdr:wsDr>"#,
        shape(0, "InputBox", 1),
        shape(2, "Other", 5)
    );
    let (wb, _) = read_xlsx(&with_drawing(&drawing)).unwrap();
    let part = crate::package::Package::open(&crate::write_xlsx(&wb).unwrap()).unwrap().read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
    let nv: Vec<_> = part.children.iter().map(|a| a.path(&["sp", "nvSpPr", "cNvPr"]).unwrap()).collect();
    assert_eq!(nv.iter().map(|e| e.attr("name").unwrap()).collect::<Vec<_>>(), ["InputBox", "Other"]);
    let ids: Vec<u32> = nv.iter().map(|e| e.attr_u32("id").unwrap()).collect();
    assert_eq!(ids[1], 2);
    assert!(ids[0] != 0 && ids[0] != ids[1], "{ids:?}");
}

/// The box of the shape with text `text`.
fn shape_box(s: &gridcraft_model::Sheet, text: &str) -> (f64, f64, f64, f64) {
    let id = s.shapes.iter().find(|sh| sh.text == text).unwrap().id;
    let r = s.drawing_rect(DrawingRef::Shape(id)).unwrap();
    (r.x, r.y, r.w, r.h)
}

fn near_box(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01 && (a.3 - b.3).abs() < 0.01
}

#[test]
fn grouped_shapes_preserve_source_transform_across_sheet_metric_mismatch() {
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:twoCellAnchor><xdr:from><xdr:col>2</xdr:col><xdr:colOff>254000</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>127000</xdr:rowOff></xdr:from><xdr:to><xdr:col>6</xdr:col><xdr:colOff>254000</xdr:colOff><xdr:row>14</xdr:row><xdr:rowOff>139700</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="7" name="Metric mismatch"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm><a:off x="1905000" y="127000"/><a:ext cx="3302000" cy="2857500"/><a:chOff x="1905000" y="127000"/><a:chExt cx="3302000" cy="2857500"/></a:xfrm></xdr:grpSpPr>
          <xdr:sp><xdr:nvSpPr><xdr:cNvPr id="3" name="Box"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="1905000" y="2349500"/><a:ext cx="1524000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>Box</a:t></a:r></a:p></xdr:txBody></xdr:sp>
          <xdr:sp><xdr:nvSpPr><xdr:cNvPr id="4" name="Oval"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="3683000" y="2349500"/><a:ext cx="1524000" cy="635000"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>Oval</a:t></a:r></a:p></xdr:txBody></xdr:sp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let body = r#"<sheetFormatPr baseColWidth="10" defaultRowHeight="16"/><sheetData/><drawing r:id="rId1"/>"#;
    let bytes = minimal(body, &[("xl/worksheets/_rels/sheet1.xml.rels", rels), ("xl/drawings/drawing1.xml", drawing)], "", "");
    let (mut wb, _) = read_xlsx(&bytes).unwrap();
    let saved = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&saved).unwrap();
    let x = pkg.read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
    let g = x.children[0].child("grpSp").unwrap();
    let xf = g.path(&["grpSpPr", "xfrm"]).unwrap();
    assert_eq!(xfrm_at(xf, "off"), (1905000, 127000));
    assert_eq!(xfrm_at(xf, "ext"), (3302000, 2857500));
    assert_eq!(xfrm_at(xf, "chOff"), (1905000, 127000));
    assert_eq!(xfrm_at(xf, "chExt"), (3302000, 2857500));
    assert_eq!(xfrm_at(sp_named(g, "Box").path(&["spPr", "xfrm"]).unwrap(), "off"), (1905000, 2349500));
    assert_eq!(xfrm_at(sp_named(g, "Oval").path(&["spPr", "xfrm"]).unwrap(), "off"), (3683000, 2349500));

    // Moved down three rows (the group and its members), the group is recomputed but keeps the
    // file's scale from child space to sheet, so Excel doesn't squeeze its members.
    let s = wb.sheet_mut(0).unwrap();
    s.groups[0].anchor.cell.row += 3;
    for sh in &mut s.shapes {
        sh.anchor.cell.row += 3;
    }
    let saved = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&saved).unwrap();
    let x = pkg.read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
    let xf = x.children[0].child("grpSp").unwrap().path(&["grpSpPr", "xfrm"]).unwrap();
    let (ext, ch_ext) = (xfrm_at(xf, "ext"), xfrm_at(xf, "chExt"));
    assert!((ext.0 - ch_ext.0).abs() <= 1 && (ext.1 - ch_ext.1).abs() <= 1, "{ext:?} vs {ch_ext:?}");
    assert_eq!(ext.0, 3302000);
}

#[test]
fn a_group_of_horizontal_lines_maps_each_axis_on_its_own() {
    // The anchor at B2 is 200 px wide and 0 high. The group's child box is 3810000 EMUs wide
    // (200 px: 1 px per 19050 EMUs) and 0 high, and starts at chOff, not at the group's off.
    let line = |name: &str, x: i64| {
        format!(
            r#"<xdr:cxnSp macro=""><xdr:nvCxnSpPr><xdr:cNvPr id="3" name="L"/><xdr:cNvCxnSpPr/></xdr:nvCxnSpPr><xdr:spPr><a:xfrm><a:off x="{x}" y="476250"/><a:ext cx="1905000" cy="0"/></a:xfrm><a:prstGeom prst="line"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>{name}</a:t></a:r></a:p></xdr:txBody></xdr:cxnSp>"#
        )
    };
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>4</xdr:col><xdr:colOff>76200</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Lines"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm><a:off x="609600" y="190500"/><a:ext cx="1905000" cy="0"/><a:chOff x="952500" y="476250"/><a:chExt cx="3810000" cy="0"/></a:xfrm></xdr:grpSpPr>
          {}{}
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#,
        line("first", 952500),
        line("second", 2857500)
    );
    let (wb, _) = read_xlsx(&with_drawing(&drawing)).unwrap();
    let s = wb.sheet(0).unwrap();
    assert!(near_box(shape_box(s, "first"), (64.0, 20.0, 100.0, 0.0)), "{:?}", shape_box(s, "first"));
    assert!(near_box(shape_box(s, "second"), (164.0, 20.0, 100.0, 0.0)), "{:?}", shape_box(s, "second"));

    let (back, _) = read_xlsx(&crate::write_xlsx(&wb).unwrap()).unwrap();
    let b = back.sheet(0).unwrap();
    assert_eq!(b.groups.len(), 1);
    assert!(near_box(shape_box(b, "first"), shape_box(s, "first")), "{:?}", shape_box(b, "first"));
    assert!(near_box(shape_box(b, "second"), shape_box(s, "second")), "{:?}", shape_box(b, "second"));
}

#[test]
fn a_flipped_group_mirrors_its_members_and_keeps_its_transform() {
    // B2:F12 is the turned box (x 64, y 20, 256 × 200 px). Mirror in the unturned
    // 200 × 256 px frame, then turn about its centre. The nested group has no flip
    // of its own but is mirrored with its parent.
    let rect = |name: &str, x: i64, y: i64, cx: i64, cy: i64| {
        format!(
            r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="3" name="R"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>{name}</a:t></a:r></a:p></xdr:txBody></xdr:sp>"#
        )
    };
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Flipped"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm rot="5400000" flipH="1"><a:off x="0" y="0"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="0" y="0"/><a:chExt cx="2438400" cy="1905000"/></a:xfrm></xdr:grpSpPr>
          {}{}
          <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="4" name="Inner"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
            <xdr:grpSpPr><a:xfrm><a:off x="952500" y="1428750"/><a:ext cx="952500" cy="476250"/><a:chOff x="0" y="0"/><a:chExt cx="952500" cy="476250"/></a:xfrm></xdr:grpSpPr>
            {}
          </xdr:grpSp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#,
        rect("A", 0, 0, 476250, 381000),
        rect("B", 1866900, 952500, 571500, 190500),
        rect("C", 0, 0, 285750, 476250)
    );
    let (wb, rep) = read_xlsx(&with_drawing(&drawing)).unwrap();
    let s = wb.sheet(0).unwrap();
    assert!(near_box(shape_box(s, "A"), (268.8, 180.9375, 51.2, 39.0625)), "{:?}", shape_box(s, "A"));
    assert!(near_box(shape_box(s, "B"), (166.4, 20.0, 25.6, 46.875)), "{:?}", shape_box(s, "B"));
    assert!(near_box(shape_box(s, "C"), (64.0, 118.4375, 64.0, 23.4375)), "{:?}", shape_box(s, "C"));
    // The quarter turn affects layout, but the unturned and unmirrored content is reported.
    let content = ["aren't drawn rotated", "aren't drawn mirrored"];
    assert!(content.iter().all(|c| rep.warnings.iter().any(|w| w.contains(c))), "{:?}", rep.warnings);
    assert!(!rep.warnings.iter().any(|w| w.contains("without its rotation")), "{:?}", rep.warnings);
    let outer = s.groups.iter().find(|g| g.name == "Flipped").unwrap();
    assert_eq!((outer.flip, outer.rotation), ((true, false), 5400000));

    // Saved with its transform, and with the members in the file's child coordinates.
    let saved = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&saved).unwrap();
    let x = pkg.read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
    let g = x.children[0].child("grpSp").unwrap();
    let xf = g.path(&["grpSpPr", "xfrm"]).unwrap();
    assert_eq!((xf.attr("rot"), xf.flag("flipH", false), xf.flag("flipV", false)), (Some("5400000"), true, false));
    let off = |name: &str| {
        let sp = g.kids("sp").find(|sp| sp.path(&["txBody", "p", "r", "t"]).is_some_and(|t| t.text == name)).unwrap();
        let o = sp.path(&["spPr", "xfrm", "off"]).unwrap();
        (o.attr_i64("x").unwrap(), o.attr_i64("y").unwrap())
    };
    let close = |(a, b): (i64, i64), (c, d): (i64, i64)| (a - c).abs() <= 2 && (b - d).abs() <= 2;
    assert!(close(off("A"), (0, 0)), "{:?}", off("A"));
    assert!(close(off("B"), (1866900, 952500)), "{:?}", off("B"));

    // Reopened: the same places and the same transform.
    let (back, _) = read_xlsx(&saved).unwrap();
    let b = back.sheet(0).unwrap();
    for name in ["A", "B", "C"] {
        assert!(near_box(shape_box(b, name), shape_box(s, name)), "{name}: {:?}", shape_box(b, name));
    }
    let bo = b.groups.iter().find(|g| g.name == "Flipped").unwrap();
    assert_eq!((bo.flip, bo.rotation), ((true, false), 5400000));
}

/// The `a:xfrm` point or size `name` (`off`/`chOff` with `x`/`y`, `ext`/`chExt` with `cx`/`cy`).
fn xfrm_at(xf: &crate::xml::El, name: &str) -> (i64, i64) {
    let (a, b) = if name.ends_with("xt") { ("cx", "cy") } else { ("x", "y") };
    let e = xf.child(name).unwrap();
    (e.attr_i64(a).unwrap(), e.attr_i64(b).unwrap())
}

fn close_emu((a, b): (i64, i64), (c, d): (i64, i64)) -> bool {
    (a - c).abs() <= 2 && (b - d).abs() <= 2
}

/// The `xdr:sp` with text `text` in `g`.
fn sp_named<'a>(g: &'a crate::xml::El, text: &str) -> &'a crate::xml::El {
    g.kids("sp").find(|sp| sp.path(&["txBody", "p", "r", "t"]).is_some_and(|t| t.text == text)).unwrap()
}

#[test]
fn a_rotated_group_keeps_the_diagram_and_its_transform() {
    // A group turned a quarter over B2:F12 holds a kept diagram at the left and a rectangle
    // at the right. Both must stay in the group's child coordinate space on save and move.
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Turned"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm rot="5400000"><a:off x="609600" y="190500"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="0" y="0"/><a:chExt cx="2438400" cy="1905000"/></a:xfrm></xdr:grpSpPr>
          <xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="3" name="D"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="1219200" cy="1905000"/></xdr:xfrm>
            <a:graphic>DIAGRAM_PAYLOAD</a:graphic></xdr:graphicFrame>
          <xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="4" name="R"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="1219200" y="0"/><a:ext cx="1219200" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>A</a:t></a:r></a:p></xdr:txBody></xdr:sp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let (mut wb, _) = read_xlsx(&diagram_fixture(drawing, None)).unwrap();
    let saved_group = |wb: &gridcraft_model::Workbook| {
        let saved = crate::write_xlsx(wb).unwrap();
        let mut pkg = crate::package::Package::open(&saved).unwrap();
        let drawing = drawing_part(&mut pkg);
        let x = pkg.read_xml(&drawing).unwrap().unwrap();
        let anchor = x.children[0].clone();
        let g = anchor.child("grpSp").unwrap().clone();
        let xf = g.path(&["grpSpPr", "xfrm"]).unwrap().clone();
        assert_eq!(xf.attr("rot"), Some("5400000"));
        let a = xfrm_at(sp_named(&g, "A").path(&["spPr", "xfrm"]).unwrap(), "off");
        let diagram = g.child("graphicFrame").unwrap();
        assert!(close_emu(xfrm_at(diagram.child("xfrm").unwrap(), "off"), (0, 0)));
        let from = anchor.child("from").unwrap().clone();
        let num = |n: &str| from.child(n).unwrap().text.parse::<i64>().unwrap();
        (
            (num("col"), num("colOff"), num("row"), num("rowOff")),
            xfrm_at(&xf, "off"),
            xfrm_at(&xf, "ext"),
            xfrm_at(&xf, "chOff"),
            xfrm_at(&xf, "chExt"),
            a,
        )
    };
    let (from, off, ext, ch_off, ch_ext, a) = saved_group(&wb);
    assert_eq!(from, (1, 0, 1, 0));
    assert!(close_emu(off, (609600, 190500)) && close_emu(ext, (2438400, 1905000)), "{off:?} {ext:?}");
    assert!(close_emu(ch_off, (0, 0)) && close_emu(ch_ext, (2438400, 1905000)), "{ch_off:?} {ch_ext:?}");
    assert!(close_emu(a, (1219200, 0)), "{a:?}");

    // Moved a column to the right, the group's box moves with it; its child box stays.
    let s = wb.sheet_mut(0).unwrap();
    let gid = s.groups[0].id;
    let r = s.drawing_rect(DrawingRef::Group(gid)).unwrap();
    s.transform_group(gid, r, gridcraft_model::ObjectRect { x: r.x + 64.0, ..r });
    let (from, off, ext, ch_off, ch_ext, a) = saved_group(&wb);
    assert_eq!(from, (2, 0, 1, 0));
    assert!(close_emu(off, (1485900, -76200)) && close_emu(ext, (2438400, 1905000)), "{off:?} {ext:?}");
    assert!(close_emu(ch_off, (0, 0)) && close_emu(ch_ext, (2438400, 1905000)), "{ch_off:?} {ch_ext:?}");
    assert!(close_emu(a, (1219200, 0)), "{a:?}");
}

#[test]
fn a_relaid_group_rewrites_only_the_diagram_child_transform() {
    // The diagram fills the left half of an unturned group, the rectangle the right half. A line
    // edit moves the diagram one cell right and down inside its group, so the file's group
    // transforms no longer hold: the diagram lands in its new place only through its rewritten
    // `xdr:xfrm`, and nothing else in its payload changes.
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Plain"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm><a:off x="609600" y="190500"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="0" y="0"/><a:chExt cx="2438400" cy="1905000"/></a:xfrm></xdr:grpSpPr>
          <xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="3" name="D"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="1219200" cy="1905000"/></xdr:xfrm>
            <a:graphic>DIAGRAM_PAYLOAD</a:graphic></xdr:graphicFrame>
          <xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="4" name="R"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="1219200" y="0"/><a:ext cx="1219200" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>A</a:t></a:r></a:p></xdr:txBody></xdr:sp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let (mut wb, _) = read_xlsx(&diagram_fixture(drawing, None)).unwrap();
    let s = wb.sheet_mut(0).unwrap();
    s.opaque_drawings[0].anchor.cell = at("C3");
    let diagram = s.anchor_rect(&s.opaque_drawings[0].anchor);
    let saved = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&saved).unwrap();
    let part = drawing_part(&mut pkg);
    let xml = String::from_utf8(pkg.read(&part).unwrap().unwrap()).unwrap();
    let frame = &xml[xml.find("<xdr:graphicFrame").unwrap()..xml.find("</xdr:graphicFrame>").unwrap()];
    assert!(!frame.contains(r#"<a:off x="0" y="0"/>"#), "the diagram's child offset follows it: {frame}");
    assert!(frame.contains(DIAGRAM_PAYLOAD), "{frame}");
    let (back, rep) = read_xlsx(&saved).unwrap();
    assert!(rep.warnings.iter().all(|w| w == "no styles part"), "{:?}", rep.warnings);
    let b = back.sheet(0).unwrap();
    let r = b.anchor_rect(&b.opaque_drawings[0].anchor);
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    assert!(near(r.x, diagram.x) && near(r.y, diagram.y) && near(r.w, diagram.w) && near(r.h, diagram.h), "{r:?} {diagram:?}");
}

#[test]
fn a_strict_diagram_is_kept_as_transitional() {
    // GridCraft writes Transitional packages, so a Strict package's kept drawing object is
    // renamed like its other kept content: fragment, parts and relationship types.
    let s = "http://purl.oclc.org/ooxml";
    let rel =
        |id: &str, kind: &str, target: &str| format!(r#"<Relationship Id="{id}" Type="{s}/officeDocument/relationships/{kind}" Target="{target}"/>"#);
    let rels = |items: &[String]| {
        format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#, items.concat())
    };
    let root = rels(&[rel("rId1", "officeDocument", "xl/workbook.xml")]);
    let wbx = format!(
        r#"<x:workbook xmlns:x="{s}/spreadsheetml/main" xmlns:r="{s}/officeDocument/relationships"><x:sheets><x:sheet name="S" sheetId="1" r:id="rId1"/></x:sheets></x:workbook>"#
    );
    let wb_rels = rels(&[rel("rId1", "worksheet", "worksheets/sheet1.xml")]);
    let ws = format!(
        r#"<x:worksheet xmlns:x="{s}/spreadsheetml/main" xmlns:r="{s}/officeDocument/relationships"><x:sheetData/><x:drawing r:id="rId1"/></x:worksheet>"#
    );
    let ws_rels = rels(&[rel("rId1", "drawing", "../drawings/drawing1.xml")]);
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="{s}/drawingml/spreadsheetDrawing" xmlns:a="{s}/drawingml/main" xmlns:r="{s}/officeDocument/relationships"><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="D"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="1" cy="1"/></xdr:xfrm><a:graphic><a:graphicData uri="{s}/drawingml/diagram"><dgm:relIds xmlns:dgm="{s}/drawingml/diagram" r:dm="rId1" r:lo="rId2" r:qs="rId3" r:cs="rId4"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    );
    let drawing_rels = rels(&[
        rel("rId1", "diagramData", "../diagrams/data1.xml"),
        rel("rId2", "diagramLayout", "../diagrams/layout1.xml"),
        rel("rId3", "diagramQuickStyle", "../diagrams/quickStyle1.xml"),
        rel("rId4", "diagramColors", "../diagrams/colors1.xml"),
    ]);
    let data = format!(r#"<dgm:dataModel xmlns:dgm="{s}/drawingml/diagram" xmlns:a="{s}/drawingml/main"/>"#);
    let def = |name: &str| format!(r#"<dgm:{name} xmlns:dgm="{s}/drawingml/diagram"/>"#);
    let (layout, style, colors) = (def("layoutDef"), def("styleDef"), def("colorsDef"));
    let bytes = super::make_zip(&[
        ("[Content_Types].xml", super::CT.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("xl/workbook.xml", wbx.as_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", ws.as_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", ws_rels.as_bytes()),
        ("xl/drawings/drawing1.xml", drawing.as_bytes()),
        ("xl/drawings/_rels/drawing1.xml.rels", drawing_rels.as_bytes()),
        ("xl/diagrams/data1.xml", data.as_bytes()),
        ("xl/diagrams/layout1.xml", layout.as_bytes()),
        ("xl/diagrams/quickStyle1.xml", style.as_bytes()),
        ("xl/diagrams/colors1.xml", colors.as_bytes()),
    ]);
    let (wb, rep) = read_xlsx(&bytes).unwrap();
    assert!(rep.warnings.iter().all(|w| w == "no styles part"), "{:?}", rep.warnings);
    assert_eq!(wb.sheet(0).unwrap().opaque_drawings.len(), 1);
    let saved = crate::write_xlsx(&wb).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&saved)).unwrap();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut f, &mut text).unwrap();
        assert!(!text.contains(s), "{:?} keeps a Strict name: {text}", f.name());
    }
    let mut pkg = crate::package::Package::open(&saved).unwrap();
    let part = drawing_part(&mut pkg);
    let kinds: Vec<String> = pkg.rels(&part).unwrap().into_iter().map(|r| r.kind).collect();
    assert_eq!(kinds, ["diagramData", "diagramLayout", "diagramQuickStyle", "diagramColors"]);
    let xml = String::from_utf8(pkg.read(&part).unwrap().unwrap()).unwrap();
    assert!(xml.contains(r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram">"#), "{xml}");
    let (back, rep) = read_xlsx(&saved).unwrap();
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    assert_eq!(back.sheet(0).unwrap().opaque_drawings.len(), 1);
}

#[test]
fn a_dropped_diagram_gives_back_the_part_allowance_it_used() {
    use std::fmt::Write as _;
    // The first diagram reaches every part the package may keep through its layout, then fails
    // on a missing quick style part. It keeps nothing, so the second diagram still fits.
    let frame = |col: u32, first: u32| {
        format!(
            r#"<xdr:twoCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>{col}</xdr:col><xdr:colOff>9525</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="{col}" name="D{col}"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="1" cy="1"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm="rId{}" r:lo="rId{}" r:qs="rId{}" r:cs="rId{}"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>"#,
            first,
            first + 1,
            first + 2,
            first + 3
        )
    };
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{}{}</xdr:wsDr>"#,
        frame(2, 1),
        frame(3, 5)
    );
    let ns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut drels = String::from(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
    for (n, kind) in ["diagramData", "diagramLayout", "diagramQuickStyle", "diagramColors"].iter().enumerate() {
        for (first, prefix) in [(1, "a"), (5, "b")] {
            let _ = write!(drels, r#"<Relationship Id="rId{}" Type="{ns}/{kind}" Target="../diagrams/{prefix}{kind}.xml"/>"#, first + n);
        }
    }
    drels.push_str("</Relationships>");
    // The first data part, its layout and the layout's parts leave too few parts for another
    // diagram's four.
    let fill = crate::passthrough::MAX_KEPT_PARTS - 4;
    let mut layout_rels = String::from(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
    for i in 0..fill {
        let _ = write!(layout_rels, r#"<Relationship Id="p{i}" Type="{ns}/image" Target="p{i}.xml"/>"#);
    }
    layout_rels.push_str("</Relationships>");
    let names: Vec<String> = (0..fill).map(|i| format!("xl/diagrams/p{i}.xml")).collect();
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let mut parts: Vec<(&str, &str)> = vec![
        ("xl/worksheets/_rels/sheet1.xml.rels", srels),
        ("xl/drawings/drawing1.xml", &drawing),
        ("xl/drawings/_rels/drawing1.xml.rels", &drels),
        ("xl/diagrams/adiagramData.xml", "<a/>"),
        ("xl/diagrams/adiagramLayout.xml", "<a/>"),
        ("xl/diagrams/_rels/adiagramLayout.xml.rels", &layout_rels),
        ("xl/diagrams/adiagramColors.xml", "<a/>"),
        ("xl/diagrams/bdiagramData.xml", "<b/>"),
        ("xl/diagrams/bdiagramLayout.xml", "<b/>"),
        ("xl/diagrams/bdiagramQuickStyle.xml", "<b/>"),
        ("xl/diagrams/bdiagramColors.xml", "<b/>"),
    ];
    parts.extend(names.iter().map(|n| (n.as_str(), "<p/>")));
    let (wb, rep) = read_xlsx(&minimal(r#"<sheetData/><drawing r:id="rId1"/>"#, &parts, "", "")).unwrap();
    let s = wb.sheet(0).unwrap();
    assert!(rep.warnings.iter().any(|w| w.contains("object 1") && w.contains("adiagramQuickStyle.xml is missing")), "{:?}", rep.warnings);
    assert_eq!(s.opaque_drawings.len(), 1, "{:?}", rep.warnings);
    assert_eq!(s.opaque_drawings[0].anchor.cell, at("D2"));
}

#[test]
fn equivalent_quarter_turn_angles_read_the_root_anchor_as_the_turned_box() {
    // B2:F12 is the on-screen box (x 64, y 20, 256 × 200 px); its unturned frame is
    // (92, -8, 200 × 256). Rectangle A fills the child box's top right quarter, which turns
    // into the lower right (90°) or upper left (270°) quarter of the on-screen box, however the
    // angle is written. The angle goes back to the file as written.
    for (rot, expected) in [
        ("5400000", (192.0, 120.0, 128.0, 100.0)),
        ("27000000", (192.0, 120.0, 128.0, 100.0)),
        ("-16200000", (192.0, 120.0, 128.0, 100.0)),
        ("16200000", (64.0, 20.0, 128.0, 100.0)),
        ("-5400000", (64.0, 20.0, 128.0, 100.0)),
    ] {
        let drawing = format!(
            r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Turned"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm rot="{rot}"><a:off x="876300" y="-76200"/><a:ext cx="1905000" cy="2438400"/><a:chOff x="0" y="0"/><a:chExt cx="2438400" cy="1905000"/></a:xfrm></xdr:grpSpPr>
          <xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="4" name="R"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="1219200" y="0"/><a:ext cx="1219200" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>A</a:t></a:r></a:p></xdr:txBody></xdr:sp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#
        );
        let (wb, _) = read_xlsx(&with_drawing(&drawing)).unwrap();
        let s = wb.sheet(0).unwrap();
        assert!(near_box(shape_box(s, "A"), expected), "rot {rot}: {:?}", shape_box(s, "A"));
        let saved = crate::write_xlsx(&wb).unwrap();
        let mut pkg = crate::package::Package::open(&saved).unwrap();
        let x = pkg.read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
        let xf = x.children[0].child("grpSp").unwrap().path(&["grpSpPr", "xfrm"]).unwrap().clone();
        assert_eq!(xf.attr("rot"), Some(rot));
        let (back, _) = read_xlsx(&saved).unwrap();
        assert!(near_box(shape_box(back.sheet(0).unwrap(), "A"), expected), "rot {rot} reopened");
    }
}

#[test]
fn a_member_turned_a_quarter_is_placed_at_its_turned_box_and_keeps_its_rotation() {
    // The anchor starts 16 px into column A (152400 EMUs) at row 2 and is 256 × 200 px; the
    // group maps its child box 1:1. Text box T is turned 270°: its own box starts left of the
    // group (and of column A), but Excel sizes the group by its turned box, which is inside.
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
      <xdr:twoCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>152400</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>4</xdr:col><xdr:colOff>152400</xdr:colOff><xdr:row>11</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="2" name="Labelled"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
          <xdr:grpSpPr><a:xfrm><a:off x="152400" y="190500"/><a:ext cx="2438400" cy="1905000"/><a:chOff x="152400" y="190500"/><a:chExt cx="2438400" cy="1905000"/></a:xfrm></xdr:grpSpPr>
          <xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="3" name="R"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="152400" y="190500"/><a:ext cx="2438400" cy="1905000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>R</a:t></a:r></a:p></xdr:txBody></xdr:sp>
          <xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="4" name="T"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:xfrm rot="16200000"><a:off x="-304800" y="762000"/><a:ext cx="1381125" cy="257175"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:p><a:r><a:t>T</a:t></a:r></a:p></xdr:txBody></xdr:sp>
        </xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let (wb, rep) = read_xlsx(&with_drawing(drawing)).unwrap();
    let s = wb.sheet(0).unwrap();
    // T's turned box: child x -304800 + (1381125 - 257175) / 2 = 257175 (27 px), 27 × 145 px.
    assert!(near_box(shape_box(s, "T"), (27.0, 21.0, 27.0, 145.0)), "{:?}", shape_box(s, "T"));
    assert_eq!(
        rep.warnings.iter().filter(|w| w.contains("rotated")).collect::<Vec<_>>(),
        vec!["a rotated picture or shape in a group is drawn without its rotation"]
    );
    let t = s.shapes.iter().find(|sh| sh.text == "T").unwrap().id;
    assert_eq!(s.groups[0].member_rotations, vec![(DrawingRef::Shape(t), 16200000)]);

    // Saved: the group keeps its anchor, box and child box, and T its own box and rotation.
    let saved = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&saved).unwrap();
    let x = pkg.read_xml("xl/drawings/drawing1.xml").unwrap().unwrap();
    let from = x.children[0].child("from").unwrap();
    let num = |n: &str| from.child(n).unwrap().text.parse::<i64>().unwrap();
    assert_eq!((num("col"), num("colOff"), num("row"), num("rowOff")), (0, 152400, 1, 0));
    let g = x.children[0].child("grpSp").unwrap();
    let xf = g.path(&["grpSpPr", "xfrm"]).unwrap();
    assert!(close_emu(xfrm_at(xf, "off"), (152400, 190500)) && close_emu(xfrm_at(xf, "ext"), (2438400, 1905000)), "{:?}", xfrm_at(xf, "off"));
    assert!(close_emu(xfrm_at(xf, "chOff"), (152400, 190500)) && close_emu(xfrm_at(xf, "chExt"), (2438400, 1905000)), "{:?}", xfrm_at(xf, "chOff"));
    let txf = sp_named(g, "T").path(&["spPr", "xfrm"]).unwrap();
    assert_eq!(txf.attr("rot"), Some("16200000"));
    assert!(close_emu(xfrm_at(txf, "off"), (-304800, 762000)) && close_emu(xfrm_at(txf, "ext"), (1381125, 257175)), "{:?}", xfrm_at(txf, "off"));

    // Reopened: T in the same place, with its rotation.
    let (back, _) = read_xlsx(&saved).unwrap();
    let b = back.sheet(0).unwrap();
    assert!(near_box(shape_box(b, "T"), shape_box(s, "T")), "{:?}", shape_box(b, "T"));
    let bt = b.shapes.iter().find(|sh| sh.text == "T").unwrap().id;
    assert_eq!(b.groups[0].member_rotations, vec![(DrawingRef::Shape(bt), 16200000)]);
}

#[test]
fn drawing_with_chartex_in_alternate_content() {
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <xdr:twoCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>10</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>15</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
        <mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:cx1="http://schemas.microsoft.com/office/drawing/2015/9/8/chartex" Requires="cx1">
          <xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/drawing/2014/chartex"><cx:chart xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex" r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame>
        </mc:Choice><mc:Fallback><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp></mc:Fallback></mc:AlternateContent>
        <xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
    let chartex = r#"<cx:chartSpace xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex">
      <cx:chartData><cx:data id="0"><cx:strDim type="cat"><cx:f>_xlchart.v1.0</cx:f></cx:strDim><cx:numDim type="val"><cx:f>_xlchart.v1.2</cx:f></cx:numDim></cx:data></cx:chartData>
      <cx:chart><cx:title pos="t" align="ctr" overlay="0"><cx:tx><cx:txData><cx:v>Bridge</cx:v></cx:txData></cx:tx></cx:title>
        <cx:plotArea><cx:plotAreaRegion><cx:series layoutId="waterfall" uniqueId="{1}"><cx:tx><cx:txData><cx:f>_xlchart.v1.1</cx:f><cx:v>Amount</cx:v></cx:txData></cx:tx><cx:dataLabels pos="outEnd"><cx:visibility seriesName="0" categoryName="0" value="1"/></cx:dataLabels><cx:dataId val="0"/><cx:layoutPr><cx:subtotals><cx:idx val="3"/></cx:subtotals></cx:layoutPr></cx:series></cx:plotAreaRegion>
        <cx:axis id="0"><cx:catScaling gapWidth="0.5"/><cx:tickLabels/></cx:axis><cx:axis id="1"><cx:valScaling/><cx:majorGridlines/><cx:tickLabels/></cx:axis></cx:plotArea>
        <cx:legend pos="t" align="ctr" overlay="0"/></cx:chart></cx:chartSpace>"#;
    let drels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2014/relationships/chartEx" Target="../charts/chartEx1.xml"/></Relationships>"#;
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let bytes = super::minimal(
        r#"<sheetData/><drawing r:id="rId1"/>"#,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", srels),
            ("xl/drawings/drawing1.xml", drawing),
            ("xl/drawings/_rels/drawing1.xml.rels", drels),
            ("xl/charts/chartEx1.xml", chartex),
        ],
        "",
        // Chartex data goes through hidden names.
        r#"<definedNames><definedName name="_xlchart.v1.0" hidden="1">Data!$A$2:$A$5</definedName><definedName name="_xlchart.v1.1" hidden="1">Data!$B$1</definedName><definedName name="_xlchart.v1.2" hidden="1">Data!$B$2:$B$5</definedName></definedNames>"#,
    );
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let s = wb.sheet(0).unwrap();
    assert_eq!(s.charts.len(), 1);
    assert!(s.shapes.is_empty(), "the fallback isn't read as well");
    assert!(wb.names.is_empty(), "the chart's names aren't workbook names");
    let ch = &s.charts[0];
    assert_eq!(ch.kind, gridcraft_model::ChartKind::Waterfall);
    assert_eq!(ch.title.as_deref(), Some("Bridge"));
    assert_eq!(ch.anchor.cell, at("E2"));
    assert_eq!(ch.series.len(), 1);
    assert_eq!(ch.series[0].name.as_deref(), Some("Data!$B$1"));
    assert_eq!(ch.series[0].categories.as_deref(), Some("Data!$A$2:$A$5"));
    assert_eq!(ch.series[0].values, "Data!$B$2:$B$5");
    assert!(ch.data_labels && ch.gridlines);
    assert_eq!(ch.legend, gridcraft_model::LegendPos::Top);
}

#[test]
fn chartex_parts_as_excel_expects_them() {
    use gridcraft_model::{Chart, ChartKind, LegendPos, Series};
    let mut wb = gridcraft_model::Workbook::new();
    let mut sheet = gridcraft_model::Sheet::new("Data");
    sheet.charts.push(Chart {
        id: 1,
        kind: ChartKind::Waterfall,
        anchor: Default::default(),
        title: None,
        series: vec![Series {
            name: Some("Data!$B$1".into()),
            categories: Some("Data!$A$2:$A$5".into()),
            values: "Data!$B$2:$B$5".into(),
            ..Default::default()
        }],
        legend: LegendPos::Bottom,
        data_labels: false,
        data_table: None,
        gridlines: true,
        style: 2,
        hole_size: 75,
        first_slice_angle: 0,
        x_title: None,
        y_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        axis_number_formats: Default::default(),
        pivot_label_formats: Vec::new(),
        area_style: Default::default(),
        user_shapes: Vec::new(),
    });
    wb.sheets = vec![std::sync::Arc::new(sheet)];
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let mut part = |n: &str| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name(n).unwrap_or_else(|_| panic!("{n}")), &mut s).unwrap();
        s
    };
    // Data through hidden `_xlchart` names, with style and colour parts.
    let cx = part("xl/charts/chartEx1.xml");
    assert!(cx.contains("<cx:f>_xlchart.v1.2</cx:f>") && !cx.contains("Data!"), "{cx}");
    // Fills are spelled out, not left to the style part.
    assert!(cx.contains(r#"<cx:spPr><a:solidFill><a:schemeClr val="accent1"/></a:solidFill></cx:spPr>"#), "{cx}");
    assert!(cx.contains(r#"</cx:chart><cx:spPr><a:solidFill><a:schemeClr val="bg1"/>"#), "{cx}");
    let book = part("xl/workbook.xml");
    assert!(book.contains(r#"<definedName name="_xlchart.v1.1" hidden="1">Data!$B$2:$B$5</definedName>"#), "{book}");
    let rels = part("xl/charts/_rels/chartEx1.xml.rels");
    assert!(rels.contains("relationships/chartStyle") && rels.contains("relationships/chartColorStyle"));
    assert!(part("xl/charts/style1.xml").contains("<cs:chartStyle"));
    assert!(part("xl/charts/colors1.xml").contains("<cs:colorStyle"));
    let types = part("[Content_Types].xml");
    assert!(types.contains("chartstyle+xml") && types.contains("chartcolorstyle+xml") && types.contains("chartex+xml"));
    // Reading resolves the names and doesn't keep them.
    let (back, _) = read_xlsx(&bytes).unwrap();
    assert!(back.names.is_empty());
    let s = &back.sheet(0).unwrap().charts[0].series[0];
    assert_eq!((s.name.as_deref(), s.categories.as_deref(), s.values.as_str()), (Some("Data!$B$1"), Some("Data!$A$2:$A$5"), "Data!$B$2:$B$5"));
}

#[test]
fn doughnut_writes_every_series_as_a_ring_with_hole_and_angle() {
    use gridcraft_model::{Chart, ChartKind, LegendPos, Series};
    let ser = |name: &str, values: &str| Series {
        name: Some(name.into()),
        categories: Some("Data!$A$2:$A$4".into()),
        values: values.into(),
        ..Default::default()
    };
    let mut wb = gridcraft_model::Workbook::new();
    let mut sheet = gridcraft_model::Sheet::new("Data");
    sheet.charts.push(Chart {
        id: 1,
        kind: ChartKind::Doughnut,
        anchor: Default::default(),
        title: None,
        series: vec![ser("Outer", "Data!$B$2:$B$4"), ser("Inner", "Data!$C$2:$C$4")],
        legend: LegendPos::Right,
        data_labels: false,
        data_table: None,
        gridlines: false,
        style: 2,
        hole_size: 25,
        first_slice_angle: 180,
        x_title: None,
        y_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        axis_number_formats: Default::default(),
        pivot_label_formats: Vec::new(),
        area_style: Default::default(),
        user_shapes: Vec::new(),
    });
    wb.sheets = vec![std::sync::Arc::new(sheet)];
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let mut cx = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/charts/chart1.xml").unwrap(), &mut cx).unwrap();
    assert!(cx.contains("<c:doughnutChart>"), "{cx}");
    assert_eq!(cx.matches("<c:ser>").count(), 2, "one series per ring: {cx}");
    assert!(cx.contains("<c:holeSize val=\"25\"/>"), "{cx}");
    assert!(cx.contains("<c:firstSliceAng val=\"180\"/>"), "{cx}");
    let (back, _) = crate::read_xlsx(&bytes).unwrap();
    let ch = &back.sheet(0).unwrap().charts[0];
    assert_eq!((ch.kind, ch.series.len(), ch.hole_size, ch.first_slice_angle), (ChartKind::Doughnut, 2, 25, 180));
}

#[test]
fn text_box_formatting_is_read_and_written() {
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:twoCellAnchor>
      <xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>7</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
      <xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="TextBox 1"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr>
      <xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="bg1"/></a:solidFill><a:ln w="9525" cmpd="sng"><a:noFill/></a:ln></xdr:spPr>
      <xdr:txBody><a:bodyPr vertOverflow="clip" horzOverflow="clip" wrap="square" rtlCol="0" anchor="ctr"/><a:lstStyle/>
      <a:p><a:pPr algn="ctr"/><a:r><a:rPr lang="en-US" sz="5400" b="1"><a:ln w="19050"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill></a:ln><a:solidFill><a:schemeClr val="bg1"/></a:solidFill><a:latin typeface="Arial Black"/></a:rPr><a:t>DRAFT</a:t></a:r></a:p></xdr:txBody></xdr:sp><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#;
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let bytes = minimal(
        r#"<sheetData/><drawing r:id="rId1"/>"#,
        &[("xl/worksheets/_rels/sheet1.xml.rels", srels), ("xl/drawings/drawing1.xml", drawing)],
        "",
        "",
    );
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let sp = &wb.sheet(0).unwrap().shapes[0];
    assert_eq!(sp.kind, gridcraft_model::ShapeKind::TextBox);
    assert_eq!(sp.text, "DRAFT");
    let f = &sp.format;
    assert!(f.no_line, "a:ln/a:noFill: no border");
    assert_eq!(f.font_size, Some(54.0));
    assert!(f.bold && !f.italic);
    assert_eq!(f.font.as_deref(), Some("Arial Black"));
    assert_eq!(f.text_color, Some(Color::Theme(0, 0)));
    assert_eq!(f.text_outline, Some((Color::Theme(1, 0), 1.5)));
    assert_eq!(f.align, Some(gridcraft_model::ShapeTextAlign::Center));
    assert_eq!(f.anchor, Some(gridcraft_model::ShapeTextAnchor::Middle));

    let (back, _) = read_xlsx(&crate::write_xlsx(&wb).unwrap()).unwrap();
    let g = &back.sheet(0).unwrap().shapes[0].format;
    let rgb = |c: Option<Color>| c.and_then(|c| c.resolve(&wb.theme));
    assert_eq!((g.no_line, g.font_size, g.bold, g.font.as_deref()), (true, Some(54.0), true, Some("Arial Black")));
    assert_eq!((g.align, g.anchor), (f.align, f.anchor));
    assert_eq!(rgb(g.text_color), rgb(f.text_color));
    assert_eq!(rgb(g.text_outline.map(|o| o.0)), rgb(f.text_outline.map(|o| o.0)));
    assert_eq!(g.text_outline.map(|o| o.1), Some(1.5));
}

/// #1013: cell format 0 is the workbook's Normal cell format. A file that gives it a number
/// format, fill, alignment or protection must keep all of it for cells that omit their style (or
/// say s="0"), not only the font.
#[test]
fn the_default_cell_format_keeps_every_property_of_xf_zero() {
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
      <fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>
      <fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF00B050"/><bgColor indexed="64"/></patternFill></fill></fills>
      <borders count="1"><border/></borders>
      <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
      <cellXfs count="2"><xf numFmtId="2" fontId="0" fillId="1" borderId="0" applyNumberFormat="1" applyFill="1" applyAlignment="1" applyProtection="1"><alignment horizontal="center"/><protection locked="0"/></xf><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs>
    </styleSheet>"#;
    let rels = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let body = r#"<sheetData><row r="1"><c r="A1"><v>5</v></c><c r="B1" s="0"><v>5</v></c></row></sheetData>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[("xl/styles.xml", styles)], rels, "")).unwrap();
    let s = wb.sheet(0).unwrap();
    let check = |st: &gridcraft_model::Style, when: &str| {
        assert_eq!(st.num_fmt.as_str(), "0.00", "number format {when}");
        assert_eq!(st.fill.pattern, PatternType::Solid, "fill {when}");
        assert_eq!(st.fill.fg, Color::Rgb(0x00B050), "fill colour {when}");
        assert_eq!(st.align.h, HAlign::Center, "alignment {when}");
        assert!(!st.protection.locked, "protection {when}");
    };
    check(wb.styles.get(StyleId::DEFAULT), "after reading");
    assert_eq!(s.cell(at("A1")).unwrap().style, StyleId::DEFAULT);
    assert_eq!(s.cell(at("B1")).unwrap().style, StyleId::DEFAULT);
    let (back, _) = read_xlsx(&crate::write_xlsx(&wb).unwrap()).unwrap();
    check(back.styles.get(StyleId::DEFAULT), "after saving");
}

/// `_xludf.` marks a user-defined call even when a built-in has the same name; dropping it turns
/// the call into the built-in, and `_xludf.EOMONTH()` into a call Excel repairs away (#726).
#[test]
fn user_defined_function_prefix_round_trips() {
    let cases =
        [("A1", "_xludf.EOMONTH()"), ("A2", "_xludf.CONCAT(\"a\",\"b\")"), ("A3", "_xludf.SUM(1,2)"), ("A4", "MYUDF(1)"), ("A5", "_xludf.MYUDF(1)")];
    let rows: String = cases
        .iter()
        .enumerate()
        .map(|(i, (a, f))| format!(r#"<row r="{}"><c r="{a}"><f>{}</f></c></row>"#, i + 1, f.replace('"', "&quot;")))
        .collect();
    let (wb, _) = read_xlsx(&minimal(&format!("<sheetData>{rows}</sheetData>"), &[], "", "")).unwrap();
    let s = wb.sheet(0).unwrap();
    for (a, f) in cases {
        assert_eq!(s.cell(at(a)).unwrap().formula.as_ref().unwrap().text(), f, "read {a}");
    }
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&bytes).unwrap();
    let sheet = pkg.read_xml("xl/worksheets/sheet1.xml").unwrap().unwrap();
    for (a, f) in cases {
        let cell = sheet.child("sheetData").unwrap().kids("row").flat_map(|r| r.kids("c")).find(|c| c.attr("r") == Some(a)).unwrap();
        assert_eq!(cell.child("f").unwrap().text, f, "written {a}");
    }
}

/// A formula saved without dynamic-array metadata is a legacy formula: Excel intersects a range
/// given where one value is expected with the formula's row or column, and shows the formula with
/// `@` there. Dynamic-array formulas (`cm`) and Ctrl+Shift+Enter arrays are read as written.
#[test]
fn legacy_formulas_read_with_implicit_intersection() {
    let body = r#"<sheetData>
      <row r="1"><c r="A1"><v>1</v></c></row>
      <row r="2"><c r="A2"><v>2</v></c><c r="B2"><f>TANH(A1:A3)</f><v>0.96</v></c><c r="C2" cm="1"><f t="array" ref="C2:C4">TANH(A1:A3)</f><v>0.76</v></c><c r="D2"><f t="array" ref="D2:D4">TANH(A1:A3)</f><v>0.76</v></c></row>
      <row r="3"><c r="A3"><v>3</v></c><c r="B3"><f>SUM(A1:A3)</f><v>6</v></c><c r="E3"><f>SUMPRODUCT(A1:A3*A1:A3)</f><v>14</v></c></row>
      <row r="4"><c r="B4"><f>A1:A3+Vals*2</f></c><c r="E4"><f>INDEX(A1:C3,0,1)</f></c><c r="F4"><f>IF(A1&gt;0,A1:A3,0)</f></c><c r="G4"><f>SUM(IF(A1:A3&gt;1,A1:A3))</f></c></row>
      <row r="5"><c r="A5"><v>4</v></c><c r="B5"><v>5</v></c><c r="C5"><v>6</v></c></row>
      <row r="7"><c r="B7"><f>TANH(A5:C5)</f></c><c r="C7"><f>COUNTIF(A1:A3,"&gt;1")+ROWS(A1:A3)</f></c><c r="D7"><f>ROW(A1:A3)</f></c><c r="E7"><f>T(A5:C5)</f></c></row>
    </sheetData>"#;
    let names = r#"<definedNames><definedName name="Vals">Data!$A$1:$A$3</definedName></definedNames>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[], "", names)).unwrap();
    let s = wb.sheet(0).unwrap();
    let f = |a: &str| s.cell(at(a)).and_then(|c| c.formula.as_ref()).map(|f| (f.text().into_owned(), f.array)).unwrap();
    let cases = [
        ("B2", "TANH(@A1:A3)"),
        ("C2", "TANH(A1:A3)"),
        ("B3", "SUM(A1:A3)"),
        ("E3", "SUMPRODUCT(A1:A3*A1:A3)"),
        ("B4", "@A1:A3+@Vals*2"),
        ("E4", "@INDEX(A1:C3,0,1)"),
        ("F4", "IF(A1>0,@A1:A3,0)"),
        ("G4", "SUM(IF(@A1:A3>1,A1:A3))"),
        ("B7", "TANH(@A5:C5)"),
        ("C7", "COUNTIF(A1:A3,\">1\")+ROWS(A1:A3)"),
        ("D7", "@ROW(A1:A3)"),
        // T reads a reference's top-left cell rather than intersecting it.
        ("E7", "@T(A5:C5)"),
    ];
    for (a, text) in cases {
        assert_eq!(f(a), (text.to_string(), None), "{a}");
    }
    assert_eq!(f("D2"), ("TANH(A1:A3)".to_string(), RangeRef::parse("D2:D4")));
}

/// The caller's function facts decide what a legacy formula means: an add-in function takes the
/// range whole and its result is intersected; a parameter the library says takes an array is not
/// intersected. Saving the intersected add-in call writes it back as the legacy formula it was.
#[test]
fn legacy_formulas_use_the_callers_function_facts() {
    let body = r#"<sheetData>
      <row r="1"><c r="A1"><v>1</v></c></row>
      <row r="2"><c r="A2"><v>2</v></c><c r="B2"><f>MYUDF(A1:A3)</f></c><c r="C2"><f>TANH(A1:A3)</f></c></row>
      <row r="3"><c r="A3"><v>3</v></c></row>
    </sheetData>"#;
    let bytes = minimal(body, &[], "", "");
    let library = crate::FunctionInfo { is_builtin: |n| n != "MYUDF", is_scalar_arg: |n, _| n != "TANH" };
    let text = |wb: &gridcraft_model::Workbook, a: &str| {
        wb.sheet(0).unwrap().cell(at(a)).and_then(|c| c.formula.as_ref()).map(|f| f.text().into_owned()).unwrap()
    };
    let (plain, _) = read_xlsx(&bytes).unwrap();
    assert_eq!(text(&plain, "B2"), "MYUDF(@A1:A3)", "without facts every function is built in");
    assert_eq!(text(&plain, "C2"), "TANH(@A1:A3)");
    let (wb, _) = crate::read_xlsx_with(&bytes, library).unwrap();
    assert_eq!(text(&wb, "B2"), "@MYUDF(A1:A3)");
    assert_eq!(text(&wb, "C2"), "TANH(A1:A3)");
    let out = crate::write_xlsx_with(&wb, crate::XlsxKind::Workbook, library).unwrap();
    let mut pkg = crate::package::Package::open(&out).unwrap();
    let sheet = pkg.read_xml("xl/worksheets/sheet1.xml").unwrap().unwrap();
    let b2 = sheet.child("sheetData").unwrap().kids("row").flat_map(|r| r.kids("c")).find(|c| c.attr("r") == Some("B2")).unwrap();
    assert_eq!(b2.attr("cm"), None);
    assert_eq!(b2.child("f").map(|f| f.text.as_str()), Some("MYUDF(A1:A3)"));
    let (back, _) = crate::read_xlsx_with(&out, library).unwrap();
    assert_eq!(text(&back, "B2"), "@MYUDF(A1:A3)");
}

/// Legacy IF does not evaluate its condition as an array inside SUMPRODUCT, nor IFERROR and IFNA
/// their arguments (that needs Ctrl+Shift+Enter): they are intersected there, while IF's results
/// stay arrays.
#[test]
fn legacy_if_and_iferror_arguments_are_intersected_inside_array_functions() {
    let body = r#"<sheetData>
      <row r="1"><c r="A1"><v>1</v></c></row>
      <row r="2"><c r="A2"><v>2</v></c><c r="D2"><f>SUMPRODUCT(IFERROR(A1:A3/A1:A3,0))</f></c><c r="E2"><f>SUMPRODUCT(IFNA(A1:A3,0),A1:A3)</f></c></row>
      <row r="3"><c r="A3"><v>3</v></c></row>
      <row r="4"><c r="D4"><f>SUMPRODUCT(IF(A1:A3&gt;1,1,0))</f></c><c r="E4"><f>SUMPRODUCT(IF(A1&gt;1,A1:A3,0))</f></c></row>
    </sheetData>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[], "", "")).unwrap();
    let text = |a: &str| wb.sheet(0).unwrap().cell(at(a)).and_then(|c| c.formula.as_ref()).map(|f| f.text().into_owned()).unwrap();
    assert_eq!(text("D2"), "SUMPRODUCT(IFERROR(@A1:A3/@A1:A3,0))");
    assert_eq!(text("E2"), "SUMPRODUCT(IFNA(@A1:A3,0),A1:A3)");
    assert_eq!(text("D4"), "SUMPRODUCT(IF(@A1:A3>1,1,0))");
    assert_eq!(text("E4"), "SUMPRODUCT(IF(A1>1,A1:A3,0))");
}
/// `customWidth="1"` pins a column even when its width rounds to the default: Standard Width does not
/// move it, and a save must keep its `<col>` (openpyxl writes 9.08 for Excel's 8.43, #1607).
#[test]
fn custom_widths_equal_to_the_default_round_trip() {
    let body = r#"<sheetFormatPr baseColWidth="8" defaultRowHeight="15"/>
      <cols><col min="4" max="5" width="9.08" customWidth="1"/><col min="6" max="6" width="9.140625" customWidth="1"/><col min="7" max="7" width="9.2" customWidth="1"/><col min="8" max="8" width="9.140625"/></cols>
      <sheetData/>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[], "", "")).unwrap();
    let s = wb.sheet(0).unwrap();
    assert_eq!(s.default_col_width, 64.0);
    for c in 3..=6 {
        assert_eq!(s.cols.get(&c).and_then(|i| i.size), Some(64.0), "read col {c}");
    }
    assert_eq!(s.cols.get(&7).and_then(|i| i.size), None, "a width without customWidth equal to the default stays inherited for layout");
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut pkg = crate::package::Package::open(&bytes).unwrap();
    let sheet = pkg.read_xml("xl/worksheets/sheet1.xml").unwrap().unwrap();
    let cols: Vec<_> = sheet
        .child("cols")
        .unwrap()
        .kids("col")
        .map(|c| (c.attr_u32("min"), c.attr_u32("max"), c.attr("width").unwrap().parse::<f64>().unwrap(), c.flag("customWidth", false)))
        .collect();
    assert_eq!(
        cols,
        [(Some(4), Some(5), 9.08, true), (Some(6), Some(6), 9.140625, true), (Some(7), Some(7), 9.2, true), (Some(8), Some(8), 9.140625, false)]
    );
}

#[test]
fn pareto_chartex_parts() {
    use gridcraft_model::{Chart, ChartKind, LegendPos, Series};
    let mut wb = gridcraft_model::Workbook::new();
    let mut sheet = gridcraft_model::Sheet::new("Data");
    sheet.charts.push(Chart {
        id: 1,
        kind: ChartKind::Pareto,
        anchor: Default::default(),
        title: None,
        series: vec![Series {
            name: Some("Data!$B$1".into()),
            categories: Some("Data!$A$2:$A$5".into()),
            values: "Data!$B$2:$B$5".into(),
            ..Default::default()
        }],
        legend: LegendPos::None,
        data_labels: false,
        data_table: None,
        gridlines: true,
        style: 2,
        hole_size: 75,
        first_slice_angle: 0,
        x_title: None,
        y_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        axis_number_formats: Default::default(),
        pivot_label_formats: vec![],
        area_style: Default::default(),
        user_shapes: vec![],
    });
    wb.sheets = vec![std::sync::Arc::new(sheet)];
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let mut cx = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/charts/chartEx1.xml").unwrap(), &mut cx).unwrap();
    assert!(cx.contains("layoutId=\"clusteredColumn\""), "{cx}");
    assert!(cx.contains("<cx:aggregation />") || cx.contains("<cx:aggregation/>"), "{cx}");
    assert!(cx.contains("layoutId=\"paretoLine\" ownerIdx=\"0\""), "{cx}");
    assert!(cx.contains("<cx:axisId val=\"1\"/>") && cx.contains("<cx:axisId val=\"2\"/>"), "{cx}");
    assert!(cx.contains("<cx:units unit=\"percentage\"/>"), "{cx}");
    assert!(cx.contains("<cx:valScaling max=\"1\" min=\"0\"/>"), "{cx}");
    let (back, _) = crate::read_xlsx(&bytes).unwrap();
    assert_eq!(back.sheet(0).unwrap().charts[0].kind, ChartKind::Pareto);
}

#[test]
fn every_skipped_drawing_object_is_reported() {
    let frame = |row: u32, rid: &str| {
        format!(
            r#"<xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="C"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/drawing/2014/chartex">{rid}</a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>"#,
            row + 5
        )
    };
    let missing = r#"<c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId9"/>"#;
    let gone = r#"<c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId1"/>"#;
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{}{}{}{}{}</xdr:wsDr>"#,
        frame(0, ""),
        frame(10, ""),
        frame(20, ""),
        frame(30, missing),
        frame(40, gone)
    );
    let drels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart9.xml"/></Relationships>"#;
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let bytes = super::minimal(
        r#"<sheetData/><drawing r:id="rId1"/>"#,
        &[("xl/worksheets/_rels/sheet1.xml.rels", srels), ("xl/drawings/drawing1.xml", &drawing), ("xl/drawings/_rels/drawing1.xml.rels", drels)],
        "",
        "",
    );
    let (_, rep) = read_xlsx(&bytes).unwrap();
    for n in 1..=5 {
        let tag = format!("object {n})");
        let hits = rep.warnings.iter().filter(|w| w.contains("skipped") && w.contains("drawing1.xml") && w.contains(&tag)).count();
        assert_eq!(hits, 1, "object {n}: {:?}", rep.warnings);
    }
}

/// A number format code repeated by many differential formats is read into one allocation.
#[test]
fn inline_dxf_number_formats_are_shared() {
    let code = format!("0.00{}", " \"x\"".repeat(50));
    let dxfs: String = (0..3).map(|_| format!(r#"<dxf><numFmt numFmtId="170" formatCode="{}"/></dxf>"#, code.replace('"', "&quot;"))).collect();
    let styles =
        format!(r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dxfs count="3">{dxfs}</dxfs></styleSheet>"#);
    let root = crate::xml::parse(styles.as_bytes()).unwrap();
    let read = crate::styles::read_styles(&root, &[], &Default::default());
    assert_eq!(read.dxfs.len(), 3);
    assert_eq!(read.dxfs[0].num_fmt.as_str(), code);
    let gridcraft_model::NumFmt::Code(first) = &read.dxfs[0].num_fmt else { panic!("expected literal code") };
    assert!(read.dxfs.iter().all(|d| matches!(&d.num_fmt, gridcraft_model::NumFmt::Code(code) if std::sync::Arc::ptr_eq(code, first))));
}

#[test]
fn differential_number_formats_keep_regional_identity_without_overriding_literals() {
    let styles = br#"<styleSheet><numFmts count="1"><numFmt numFmtId="15" formatCode="0.0000"/></numFmts><dxfs>
        <dxf><numFmt numFmtId="14"/></dxf>
        <dxf><numFmt numFmtId="22" formatCode="m/d/yyyy h:mm"/></dxf>
        <dxf><numFmt numFmtId="14" formatCode="0.00%"/></dxf>
        <dxf><numFmt numFmtId="15"/></dxf>
    </dxfs></styleSheet>"#;
    let input = crate::styles::read_styles(&crate::xml::parse(styles).unwrap(), &[], &Default::default());
    let mut wb = gridcraft_model::Workbook::new();
    wb.region = gridcraft_core::region::lookup("en-CA");
    let (saved, _) = crate::styles::write_styles(&wb, &input.dxfs, &[], Default::default());
    assert!(saved.contains("numFmtId=\"14\" formatCode=\"m/d/yyyy\""));
    assert!(saved.contains("numFmtId=\"22\" formatCode=\"m/d/yyyy h:mm\""));
    let output = crate::styles::read_styles(&crate::xml::parse(saved.as_bytes()).unwrap(), &[], &Default::default());
    let formats: Vec<_> = output.dxfs.iter().map(|d| (d.num_fmt.builtin_id(), d.num_fmt.display_code(wb.region))).collect();
    assert_eq!(formats, [(Some(14), "yyyy-mm-dd"), (Some(22), "yyyy-mm-dd h:mm"), (None, "0.00%"), (None, "0.0000")]);
}

#[test]
fn two_column_groups_on_different_axes_preserve_secondary_and_kind() {
    let drawing = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <xdr:twoCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>15</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:graphicFrame><xdr:nvGraphicFramePr><xdr:cNvPr id="2" name="Chart 1"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>
    </xdr:wsDr>"#;
    let chart = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea>
      <c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="0"/><c:tx><c:v>Primary</c:v></c:tx><c:val><c:numRef><c:f>Data!$B$2:$B$5</c:f></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart>
      <c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="1"/><c:tx><c:v>Secondary</c:v></c:tx><c:val><c:numRef><c:f>Data!$C$2:$C$5</c:f></c:numRef></c:val></c:ser><c:axId val="3"/><c:axId val="4"/></c:barChart>
      <c:catAx><c:axId val="1"/></c:catAx><c:valAx><c:axId val="2"/></c:valAx><c:catAx><c:axId val="3"/></c:catAx><c:valAx><c:axId val="4"/></c:valAx>
    </c:plotArea></c:chart></c:chartSpace>"#;
    let drels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="../charts/chart1.xml"/></Relationships>"#;
    let srels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let bytes = minimal(
        r#"<sheetData/><drawing r:id="rId1"/>"#,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", srels),
            ("xl/drawings/drawing1.xml", drawing),
            ("xl/drawings/_rels/drawing1.xml.rels", drels),
            ("xl/charts/chart1.xml", chart),
        ],
        "",
        "",
    );
    let (wb, _) = read_xlsx(&bytes).unwrap();
    let ch = &wb.sheet(0).unwrap().charts[0];
    // Series of one kind are one chart, a column chart with a secondary-axis series.
    assert_eq!(ch.kind, gridcraft_model::ChartKind::ColumnClustered);
    assert!(!ch.series[0].secondary);
    assert!(ch.series[1].secondary);
    assert_eq!(ch.series_kinds(), vec![gridcraft_model::ChartKind::ColumnClustered; 2]);

    let out = crate::write_xlsx(&wb).unwrap();
    let (wb2, _) = read_xlsx(&out).unwrap();
    let ch2 = &wb2.sheet(0).unwrap().charts[0];
    assert_eq!(ch2.kind, gridcraft_model::ChartKind::ColumnClustered);
    assert!(!ch2.series[0].secondary);
    assert!(ch2.series[1].secondary);
    assert_eq!(ch2.series_kinds(), vec![gridcraft_model::ChartKind::ColumnClustered; 2]);
}

#[test]
fn pareto_multi_series_keeps_one_hidden_column_per_extra_series() {
    use gridcraft_model::{Chart, ChartKind, LegendPos, Series};
    // Excel 365 keeps the second value column as a hidden clusteredColumn plus its own
    // paretoLine (observed by opening and re-saving such a chart). The writer must match.
    let mut wb = gridcraft_model::Workbook::new();
    let mut sheet = gridcraft_model::Sheet::new("Data");
    sheet.charts.push(Chart {
        id: 1,
        kind: ChartKind::Pareto,
        anchor: Default::default(),
        title: None,
        series: vec![
            Series {
                name: Some("Data!$B$1".into()),
                categories: Some("Data!$A$2:$A$5".into()),
                values: "Data!$B$2:$B$5".into(),
                ..Default::default()
            },
            Series {
                name: Some("Data!$C$1".into()),
                categories: Some("Data!$A$2:$A$5".into()),
                values: "Data!$C$2:$C$5".into(),
                ..Default::default()
            },
        ],
        legend: LegendPos::None,
        data_labels: false,
        data_table: None,
        gridlines: true,
        style: 2,
        hole_size: 75,
        first_slice_angle: 0,
        x_title: None,
        y_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        axis_number_formats: Default::default(),
        pivot_label_formats: vec![],
        area_style: Default::default(),
        user_shapes: vec![],
    });
    wb.sheets = vec![std::sync::Arc::new(sheet)];
    let bytes = crate::write_xlsx(&wb).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).unwrap();
    let mut cx = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/charts/chartEx1.xml").unwrap(), &mut cx).unwrap();
    assert_eq!(cx.matches("layoutId=\"clusteredColumn\"").count(), 2, "{cx}");
    assert_eq!(cx.matches("hidden=\"1\"").count(), 1, "one column hidden, as Excel writes it: {cx}");
    assert_eq!(cx.matches("layoutId=\"paretoLine\"").count(), 2, "a cumulative line per column, as Excel writes it: {cx}");
    assert!(cx.contains("ownerIdx=\"0\"") && cx.contains("ownerIdx=\"2\""), "{cx}");
    assert!(cx.contains("<cx:data id=\"1\">"), "the hidden column keeps its data: {cx}");
    let (back, _) = crate::read_xlsx(&bytes).unwrap();
    let after = &back.sheet(0).unwrap().charts[0];
    assert_eq!(after.series.len(), 2, "the hidden column still carries its value series");
    assert_eq!(
        (after.series[1].name.as_deref(), after.series[1].categories.as_deref(), after.series[1].values.as_str()),
        (Some("Data!$C$1"), Some("Data!$A$2:$A$5"), "Data!$C$2:$C$5")
    );
    // An explicit false hidden value means visible: the chartEx reader must keep its XML
    // entry index-aligned with the parsed series, so each series keeps its own name and data.
    let cleared = cx.replace("hidden=\"1\"", "hidden=\"0\"");
    let chart = crate::chartex::read_chartex(&crate::xml::parse(cleared.as_bytes()).unwrap()).unwrap();
    assert_eq!(chart.series.len(), 2, "hidden=\"0\" stays visible, not a second hidden column");
    // names surface as the cached `<cx:v>` text through the pinned parser; the formulas stay in tx
    assert_eq!(chart.series[0].name.as_deref(), Some("_xlchart.v1.4"));
    assert_eq!(chart.series[1].name.as_deref(), Some("_xlchart.v1.5"));
    assert_eq!(chart.series[1].values, "_xlchart.v1.3");
}
