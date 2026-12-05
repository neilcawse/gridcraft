//! Formatted runs of shared and inline strings survive an open + save.
//!
//! Behaviour reference: ISO/IEC 29500-1 §18.4.4 `r` (a run: `rPr`, then `t`), §18.4.7 `rPr` and
//! §18.4.8 `si`; an inline string (`<is>`) holds the same content as a shared string item.

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{RichText, RunColor, RunColorSource, RunFont, TextRun, Underline, VertAlign};

use super::minimal;
use crate::package::Package;
use crate::{read_xlsx, write_xlsx};

/// A rich string item (a plain lead-in, a bold red 16 pt run, a superscript run without colour),
/// and a plain one with the same text.
const SST: &str = concat!(
    r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="3" uniqueCount="2">"#,
    r#"<si><r><t xml:space="preserve">Area </t></r><r><rPr><b/><sz val="16"/><color rgb="FFFF0000"/><rFont val="Arial"/><family val="2"/></rPr><t>m</t></r>"#,
    r#"<r><rPr><vertAlign val="superscript"/><sz val="11"/><rFont val="Calibri"/><u val="double"/></rPr><t>2</t></r></si>"#,
    r#"<si><t>Area m2</t></si></sst>"#,
);

/// A1 and A3 name the rich item, A2 the plain one; B1 is an inline string with runs, B2 one
/// without.
const SHEET_BODY: &str = concat!(
    r#"<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c>"#,
    r#"<c r="B1" t="inlineStr"><is><r><rPr><i/><sz val="20"/><rFont val="Arial"/></rPr><t>Big</t></r><r><t xml:space="preserve"> small</t></r></is></c></row>"#,
    r#"<row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" t="inlineStr"><is><t>plain</t></is></c></row>"#,
    r#"<row r="3"><c r="A3" t="s"><v>0</v></c></row></sheetData>"#,
);

const SST_RELS: &str = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#;

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut pkg = Package::open(bytes).unwrap();
    String::from_utf8(pkg.read(name).unwrap().unwrap()).unwrap()
}

fn runs_of<'a>(wb: &'a gridcraft_model::Workbook, a: &str) -> Option<&'a RichText> {
    wb.cell_runs(wb.sheet(0)?.cell(at(a))?)
}

fn shared_runs() -> RichText {
    RichText {
        runs: vec![
            TextRun { text: "Area ".into(), font: None },
            TextRun {
                text: "m".into(),
                font: Some(RunFont {
                    name: Some("Arial".into()),
                    size: Some(16.0),
                    bold: Some(true),
                    color: Some(RunColor { source: RunColorSource::Rgb(0xFFFF0000), tint: 0.0 }),
                    family: Some(2),
                    ..Default::default()
                }),
            },
            TextRun {
                text: "2".into(),
                font: Some(RunFont {
                    name: Some("Calibri".into()),
                    size: Some(11.0),
                    underline: Some(Underline::Double),
                    vert: Some(VertAlign::Superscript),
                    ..Default::default()
                }),
            },
        ],
    }
}

#[test]
fn shared_and_inline_string_runs_survive_open_and_save() {
    let (wb, report) = read_xlsx(&minimal(SHEET_BODY, &[("xl/sharedStrings.xml", SST)], SST_RELS, "")).unwrap();
    // The minimal package has no styles part; nothing about the strings is reported.
    assert!(report.warnings.iter().all(|w| w == "no styles part"), "{:?}", report.warnings);
    let sheet = wb.sheet(0).unwrap();
    // The value is the whole text; runs only say how its parts look.
    assert_eq!(sheet.value(at("A1")), Value::text("Area m2"));
    assert_eq!(sheet.value(at("B1")), Value::text("Big small"));
    assert_eq!(runs_of(&wb, "A1"), Some(&shared_runs()));
    let inline = runs_of(&wb, "B1").expect("inline runs");
    assert_eq!(inline.runs.len(), 2);
    assert_eq!(inline.runs[0].font.as_ref().and_then(|f| f.size), Some(20.0));
    assert_eq!(inline.runs[0].font.as_ref().and_then(|f| f.italic), Some(true));
    assert!(inline.runs[1].font.is_none());
    // Plain strings carry no runs, and identical rich strings are stored once.
    assert!(runs_of(&wb, "A2").is_none() && runs_of(&wb, "B2").is_none());
    assert_eq!(sheet.cell(at("A1")).map(|c| c.rich), sheet.cell(at("A3")).map(|c| c.rich));
    assert_eq!(wb.rich_texts.len(), 2);

    let bytes = write_xlsx(&wb).unwrap();
    let sst = part(&bytes, "xl/sharedStrings.xml");
    // The rich item and the plain item with the same text stay two entries.
    assert!(sst.contains("<si><t>Area m2</t></si>"), "{sst}");
    assert!(sst.contains(r#"<r><t xml:space="preserve">Area </t></r><r><rPr><b/>"#), "{sst}");
    assert!(sst.contains(r#"<rFont val="Arial"/>"#) && sst.contains(r#"<vertAlign val="superscript"/>"#), "{sst}");

    let (again, report) = read_xlsx(&bytes).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(runs_of(&again, "A1"), Some(&shared_runs()));
    assert_eq!(runs_of(&again, "A3"), Some(&shared_runs()));
    assert_eq!(runs_of(&again, "B1"), Some(inline));
    assert!(runs_of(&again, "A2").is_none() && runs_of(&again, "B2").is_none());
    assert_eq!(again.sheet(0).unwrap().value(at("A2")), Value::text("Area m2"));
    // A second save writes the same strings part.
    assert_eq!(part(&write_xlsx(&again).unwrap(), "xl/sharedStrings.xml"), sst);
}

#[test]
fn indexed_run_ink_and_empty_inline_runs_survive_package_save() {
    let body = concat!(
        r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is>"#,
        r#"<r><rPr><color indexed="1" tint="0.12345"/><outline/><shadow val="0"/><condense/><extend val="0"/></rPr><t xml:space="preserve"> a </t></r>"#,
        r#"<r><rPr><i/></rPr><t/></r><r><rPr><color auto="1"/></rPr><t>b</t></r>"#,
        r#"</is></c></row></sheetData>"#,
    );
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><colors><indexedColors><rgbColor rgb="FF000000"/><rgbColor rgb="FF223344"/></indexedColors></colors></styleSheet>"#;
    let rel = r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[("xl/styles.xml", styles)], rel, "")).unwrap();
    let rich = runs_of(&wb, "A1").unwrap();
    assert_eq!(rich.runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), [" a ", "", "b"]);
    let font = rich.runs[0].font.as_ref().unwrap();
    let color = font.color.unwrap();
    assert_eq!(color.source, RunColorSource::Indexed(1));
    assert_eq!(color.tint, 0.12345);
    assert_eq!((font.outline, font.shadow, font.condense, font.extend), (Some(true), Some(false), Some(true), Some(false)));
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    assert_eq!(runs_of(&back, "A1"), Some(rich));
    assert_eq!(wb.run_palette()[1], 0x223344);
    assert_eq!(back.run_palette(), wb.run_palette());
}

#[test]
fn runs_are_saved_only_while_they_spell_the_cell_text() {
    let (mut wb, _) = read_xlsx(&minimal(SHEET_BODY, &[("xl/sharedStrings.xml", SST)], SST_RELS, "")).unwrap();
    // An edit that replaces the value leaves the old runs without effect.
    let sheet = wb.sheet_mut(0).unwrap();
    let mut cell = sheet.cell(at("A3")).cloned().unwrap();
    cell.value = Value::text("Other");
    sheet.cells.set(at("A3"), cell);
    assert!(runs_of(&wb, "A3").is_none());
    let sst = part(&write_xlsx(&wb).unwrap(), "xl/sharedStrings.xml");
    assert!(sst.contains("<si><t>Other</t></si>"), "{sst}");
}

#[test]
fn a_formula_text_result_has_no_runs() {
    let body = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><f>"x"</f><is><r><rPr><b/></rPr><t>x</t></r></is></c></row></sheetData>"#;
    let (wb, _) = read_xlsx(&minimal(body, &[], "", "")).unwrap();
    assert!(wb.sheet(0).unwrap().cell(at("A1")).is_some_and(|c| c.formula.is_some()));
    assert!(runs_of(&wb, "A1").is_none());
}

#[test]
fn a_table_header_keeps_runs_that_spell_its_column_name() {
    use gridcraft_model::{Table, TableColumn, TotalsFn};
    let (mut wb, _) = read_xlsx(&minimal(SHEET_BODY, &[("xl/sharedStrings.xml", SST)], SST_RELS, "")).unwrap();
    let header = runs_of(&wb, "B1").cloned().expect("inline runs");
    let column = |name: &str| TableColumn {
        name: name.into(),
        totals: TotalsFn::None,
        totals_label: None,
        formula: None,
        unique_name: None,
        query_field_id: None,
        xml: None,
    };
    // A header cell is saved with its column's name, here the cell's own text.
    wb.sheet_mut(0).unwrap().tables.push(Table {
        id: 1,
        name: "Sizes?".into(),
        xlsx_name: Some("SizeData".into()),
        range: gridcraft_core::RangeRef::parse("B1:B2").unwrap(),
        header_row: true,
        totals_row: false,
        columns: vec![column("Big small")],
        style: "TableStyleLight1".into(),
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
    let (again, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    let table = &again.sheet(0).unwrap().tables[0];
    assert_eq!(table.name, "Sizes_");
    assert_eq!(table.xlsx_name.as_deref(), Some("SizeData"));
    assert_eq!(again.sheet(0).unwrap().value(at("B1")), Value::text("Big small"));
    assert_eq!(runs_of(&again, "B1"), Some(&header));
}
