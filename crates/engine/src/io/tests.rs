use super::*;

#[test]
fn mac_imported_custom_default_fits_every_automatic_row_element() {
    // H5 (measured) on a triggered sheet with floor(21.75) = 21 pt: every automatic row element
    // reads its autofit (a populated row, a cell-less `<row ht>` and a valueless bold cell all
    // fit), custom rows floor their `ht`, and row numbers without a `<row>` keep the floor.
    use gridcraft_core::Value;
    use gridcraft_model::{Geometry, LineInfo, SavedSheetGeometry, StyleId};

    let mut wb = Workbook::new();
    let large = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 36.0);
    let bold = wb.styles.derive(StyleId::DEFAULT, |s| s.font.bold = true);
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = Geometry::Mac { digit_pt: 6 };
    sh.default_row_height = 28.0;
    sh.saved_geometry =
        Some(SavedSheetGeometry { custom_height: Some(true), default_row_height: Some(21.75), fit_automatic_rows: true, ..Default::default() });
    sh.set_value(CellRef::new(0, 0), Value::number(1.));
    sh.rows.insert(1, LineInfo { saved_size: Some(30.75), ..Default::default() });
    sh.set_style(CellRef::new(2, 0), bold);
    sh.set_value(CellRef::new(3, 0), Value::number(2.));
    sh.set_style(CellRef::new(3, 0), large);
    sh.set_value(CellRef::new(4, 0), Value::number(3.));
    sh.rows.insert(4, LineInfo { custom: true, size: Some(16.), saved_size: Some(12.75), ..Default::default() });
    sh.rows.insert(6, LineInfo { custom: true, size: Some(40.), saved_size: Some(30.75), ..Default::default() });
    fit_imported_rows(&mut wb);
    let sh = wb.sheet(0).unwrap();
    assert_eq!([0, 1, 2, 3, 4, 5, 6, 7].map(|r| sh.row_height(r)), [20., 20., 20., 47. * (4.0 / 3.0), 16., 28., 40., 28.]);
    assert_eq!(sh.rows[&1].saved_size, Some(30.75));
    assert_eq!(sh.rows[&4].saved_size, Some(12.75));

    // Without its only cell the row has no `<row>` left to save, so it keeps the floor.
    wb.sheet_mut(0).unwrap().set_value(CellRef::new(0, 0), Value::Empty);
    crate::cmd::auto_row_height(&mut wb, 0, 0);
    assert_eq!(wb.sheet(0).unwrap().row_height(0), 28.);

    // Clearing a valued cell with a nondefault style leaves a styled blank that still fits.
    let styled = CellRef::new(3, 0);
    wb.sheet_mut(0).unwrap().set_value(styled, Value::Empty);
    crate::cmd::auto_row_height(&mut wb, 0, styled.row);
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.cells.get(styled).unwrap().style, large);
    assert_eq!(sh.row_height(styled.row), 47. * (4.0 / 3.0));
}

#[test]
fn mac_empty_rows_fit_their_row_format_and_valueless_cells() {
    // Measured: a cell-less row with a 36 pt row format, and a row whose only cell is a
    // valueless 36 pt cell, read the Calibri 36 autofit (47 pt) without a custom sheet default
    // and on a triggered one (where a row-format row saving `ht` triggers and fits too), and
    // the floor (21 pt) on an untriggered custom default.
    use gridcraft_model::{Geometry, LineInfo, SavedSheetGeometry, StyleId};

    let tall = 47. * (4.0 / 3.0);
    for (saved, triggered_by_row, expected) in [(None, false, tall), (Some(false), false, 28.), (Some(true), false, tall), (Some(true), true, tall)] {
        let mut wb = Workbook::new();
        let large = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 36.0);
        let sh = wb.sheet_mut(0).unwrap();
        sh.geometry = Geometry::Mac { digit_pt: 6 };
        if let Some(fit) = saved {
            sh.default_row_height = 28.0;
            sh.saved_geometry = Some(SavedSheetGeometry {
                custom_height: Some(true),
                default_row_height: Some(21.75),
                fit_automatic_rows: fit,
                ..Default::default()
            });
        }
        let ht = triggered_by_row.then_some(30.75);
        sh.rows.insert(1, LineInfo { style: Some(large), saved_size: ht, ..Default::default() });
        sh.set_style(CellRef::new(3, 2), large);
        fit_imported_rows(&mut wb);
        let sh = wb.sheet(0).unwrap();
        assert_eq!([sh.row_height(1), sh.row_height(3)], [expected; 2], "{saved:?} {triggered_by_row}");
    }
}

#[test]
fn mac_row_fits_the_larger_of_row_format_and_cell_fonts() {
    // Measured (boundary set), identical on an ordinary and a triggered sheet, with one
    // explicitly styled cell in column A: the larger of the row format's font
    // (`customFormat="1"`; the reader keeps no row style without it) and that cell's font wins.
    use gridcraft_core::Value;
    use gridcraft_model::{Geometry, LineInfo, SavedSheetGeometry, StyleId};

    let (tall, normal) = (47. * (4.0 / 3.0), 20.);
    for triggered in [false, true] {
        let mut wb = Workbook::new();
        let large = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 36.0);
        let small = wb.styles.derive(StyleId::DEFAULT, |s| s.font.bold = true);
        let sh = wb.sheet_mut(0).unwrap();
        sh.geometry = Geometry::Mac { digit_pt: 6 };
        if triggered {
            sh.default_row_height = 28.0;
            sh.saved_geometry = Some(SavedSheetGeometry {
                custom_height: Some(true),
                default_row_height: Some(21.75),
                fit_automatic_rows: true,
                ..Default::default()
            });
        }
        // (row format, cell style, valued): rows 0..=5 mirror the measured table; rows 3..=5 had
        // a row `s` without `customFormat`, which the reader does not keep.
        for (r, row_style, cell_style, valued) in [
            (0, Some(large), small, false),
            (1, Some(small), large, false),
            (2, Some(large), small, true),
            (3, None, small, false),
            (4, None, large, false),
            (5, None, small, true),
        ] {
            if row_style.is_some() {
                sh.rows.insert(r, LineInfo { style: row_style, ..Default::default() });
            }
            let at = CellRef::new(r, 0);
            sh.set_style(at, cell_style);
            if valued {
                sh.set_value(at, Value::number(1.));
            }
        }
        fit_imported_rows(&mut wb);
        let sh = wb.sheet(0).unwrap();
        assert_eq!((0..6).map(|r| sh.row_height(r)).collect::<Vec<_>>(), [tall, tall, tall, normal, tall, normal], "triggered {triggered}");
    }
}

#[test]
fn mac_bare_rows_fit_on_a_switched_custom_default_sheet() {
    // Measured (boundary set): bare `<row>` elements read H_N (15 pt) on a triggered sheet while
    // row numbers without a `<row>` keep the 21 pt floor; untriggered, both keep the floor.
    use gridcraft_core::Value;
    use gridcraft_model::{Geometry, LineInfo, SavedSheetGeometry};

    for (triggered, bare) in [(true, 20.), (false, 28.)] {
        let mut wb = Workbook::new();
        let sh = wb.sheet_mut(0).unwrap();
        sh.geometry = Geometry::Mac { digit_pt: 6 };
        sh.default_row_height = 28.0;
        sh.saved_geometry = Some(SavedSheetGeometry {
            custom_height: Some(true),
            default_row_height: Some(21.75),
            fit_automatic_rows: triggered,
            ..Default::default()
        });
        sh.set_value(CellRef::new(0, 0), Value::number(1.));
        for r in [2, 4] {
            sh.rows.insert(r, LineInfo { saved_element: true, ..Default::default() });
        }
        fit_imported_rows(&mut wb);
        let sh = wb.sheet(0).unwrap();
        assert_eq!([1, 2, 3, 4, 5].map(|r| sh.row_height(r)), [28., bare, 28., bare, 28.], "triggered {triggered}");
        assert!(sh.rows[&2].saved_element && sh.rows[&4].saved_element);
    }
}

#[test]
fn legacy_saved_automatic_height_is_kept_only_while_shown() {
    use gridcraft_core::Value;
    use gridcraft_model::LineInfo;

    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    sh.set_value(CellRef::new(0, 0), Value::number(1.));
    sh.rows.insert(0, LineInfo { size: Some(40.), saved_size: Some(30.), ..Default::default() });
    // Opening is grow-only: the taller saved row is shown, and saved, unchanged.
    fit_imported_rows(&mut wb);
    assert_eq!(wb.sheet(0).unwrap().rows[&0], LineInfo { size: Some(40.), saved_size: Some(30.), ..Default::default() });
    // A later fit shrinks it; saving the old `ht` would reopen a row the user no longer sees.
    crate::cmd::auto_row_height(&mut wb, 0, 0);
    assert_eq!(wb.sheet(0).unwrap().rows.get(&0), None);
}

#[test]
fn legacy_open_save_keeps_original_automatic_heights_after_growing_rows() {
    use gridcraft_core::Value;
    use gridcraft_model::{Geometry, LineInfo, StyleId};

    let mut wb = Workbook::new();
    let large = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 36.0);
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = Geometry::Legacy;
    for (r, size, saved) in [(0, None, 15.125), (1, Some(28.0), 21.125)] {
        let cell = CellRef::new(r, 0);
        sh.set_value(cell, Value::number(1.0));
        sh.set_style(cell, large);
        sh.rows.insert(r, LineInfo { size, saved_size: Some(saved), ..Default::default() });
    }
    fit_imported_rows(&mut wb);
    let sh = wb.sheet(0).unwrap();
    assert!(sh.row_height(0) > 28.0 && sh.row_height(1) > 28.0);

    let bytes = save_bytes(&wb, "saved.xlsx").unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut xml).unwrap();
    for ht in ["15.125", "21.125"] {
        assert!(xml.contains(&format!(r#"ht="{ht}""#)), "{xml}");
    }
}

#[test]
fn mac_invalid_custom_default_does_not_suppress_automatic_row_fit() {
    use gridcraft_model::{Geometry, SavedSheetGeometry, StyleId};

    let mut wb = Workbook::new();
    let large = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 36.0);
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = Geometry::Mac { digit_pt: 6 };
    sh.saved_geometry = Some(SavedSheetGeometry { custom_height: Some(true), default_row_height: Some(0.0), ..Default::default() });
    sh.set_style(CellRef::new(0, 0), large);
    fit_imported_rows(&mut wb);
    assert_eq!(wb.sheet(0).unwrap().row_height(0), 47. * (4.0 / 3.0));
}

/// The box a DrawingML placement describes over `sh`'s lines, worked out from the markers:
/// offsets in whole pixels, so both profiles lay them out alike.
fn placement_box(sh: &gridcraft_model::Sheet, p: &gridcraft_model::DrawingPlacement) -> gridcraft_model::ObjectRect {
    use gridcraft_model::{DrawingMarker, DrawingPlacement, ObjectRect};
    let px = |emu: i64| emu as f64 / 9525.0;
    let at = |m: &DrawingMarker| (sh.col_left(m.col) + px(m.col_off), sh.row_top(m.row) + px(m.row_off));
    match p {
        DrawingPlacement::TwoCell { from, to, .. } => {
            let ((x1, y1), (x2, y2)) = (at(from), at(to));
            ObjectRect { x: x1, y: y1, w: x2 - x1, h: y2 - y1 }
        }
        DrawingPlacement::OneCell { from, ext } => {
            let (x, y) = at(from);
            ObjectRect { x, y, w: px(ext.0), h: px(ext.1) }
        }
        DrawingPlacement::Absolute { pos, ext } => ObjectRect { x: px(pos.0), y: px(pos.1), w: px(ext.0), h: px(ext.1) },
    }
}

/// A sheet on `geometry` whose rows 1 (above the drawings) and 4 (inside them) hold 36 pt text
/// that their heights as read don't fit.
fn book_with_unfitted_rows(geometry: gridcraft_model::Geometry) -> Workbook {
    use gridcraft_model::StyleId;
    let mut wb = Workbook::new();
    let large = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 36.0);
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = geometry;
    for row in [0, 3] {
        sh.set_value(CellRef::new(row, 0), gridcraft_core::Value::text("tall"));
        sh.set_style(CellRef::new(row, 0), large);
    }
    wb
}

fn assert_box(got: gridcraft_model::ObjectRect, want: gridcraft_model::ObjectRect, what: &str) {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-3;
    assert!(close(got.x, want.x) && close(got.y, want.y) && close(got.w, want.w) && close(got.h, want.h), "{what}: {got:?}, expected {want:?}");
}

/// On open, a drawing sits where its anchor puts it over the rows the open fitted, on both
/// profiles (ECMA-376 Part 1, 20.5.2.33 `twoCellAnchor`: from and to markers, whatever its
/// `editAs`; 20.5.2.24 `oneCellAnchor`: from marker and extent; 20.5.2.1 `absoluteAnchor`: a
/// sheet position). The reader placed it over the heights the file saved, before the fit.
/// Its stored placement stays current, so an unedited save writes the markers it read.
#[test]
fn open_places_drawings_over_the_rows_it_fits_on_both_profiles() {
    use gridcraft_model::{AnchorMode, DrawingFile, DrawingMarker, DrawingPlacement, DrawingRef, Geometry, Image};
    let emu = |px: i64| px * 9525;
    let from = DrawingMarker { col: 1, row: 1, col_off: emu(3), row_off: emu(4) };
    let to = DrawingMarker { col: 4, row: 6, col_off: emu(5), row_off: emu(6) };
    let ext = (emu(200), emu(90));
    let two = |edit_as: Option<&str>| DrawingPlacement::TwoCell { from, to, edit_as: edit_as.map(str::to_owned) };
    for geometry in [Geometry::Legacy, Geometry::Mac { digit_pt: 7 }] {
        for (placement, mode) in [
            (two(None), AnchorMode::MoveAndSize),
            (two(Some("oneCell")), AnchorMode::MoveOnly),
            (two(Some("absolute")), AnchorMode::Absolute),
            (DrawingPlacement::OneCell { from, ext }, AnchorMode::MoveOnly),
            (DrawingPlacement::Absolute { pos: (emu(70), emu(30)), ext }, AnchorMode::Absolute),
        ] {
            let what = format!("{geometry:?} {placement:?}");
            let mut wb = book_with_unfitted_rows(geometry);
            let sh = wb.sheet_mut(0).unwrap();
            let read = sh.rect_anchor(placement_box(sh, &placement), mode);
            let heights = [sh.row_height(0), sh.row_height(3)];
            sh.images.push(Image { id: 1, anchor: read, data: vec![1].into(), mime: "image/png".into(), alt: String::new() });
            sh.drawing_files.insert(DrawingRef::Image(1), DrawingFile { anchor: read, placement: placement.clone() });
            fit_imported_rows(&mut wb);
            let sh = wb.sheet(0).unwrap();
            assert!(sh.row_height(0) > heights[0] + 1.0 && sh.row_height(3) > heights[1] + 1.0, "{what}: the open fits both rows");
            let anchor = sh.images[0].anchor;
            assert_eq!(anchor.mode, mode, "{what}");
            assert_box(sh.anchor_rect(&anchor), placement_box(sh, &placement), &what);
            assert_eq!(sh.drawing_files[&DrawingRef::Image(1)].anchor, anchor, "{what}: the stored placement still describes it");
        }
    }
}

#[test]
fn x101_control_uses_saved_markers_after_open_fit_and_projected_markers_after_grid_edits() {
    use crate::{DocState, Session, Trust};
    use gridcraft_model::{AnchorMode, ControlKind, FormControl};
    use serde_json::json;

    // An insert re-anchors the sheet's objects as it shifts the rows, with or without an ordinary
    // drawing beside the control; a row height edit inside the control drops the markers once
    // the lines are compared.
    for (with_shape, insert) in [(false, true), (true, true), (false, false)] {
        let mut wb = book_with_unfitted_rows(gridcraft_model::Geometry::Legacy);
        let sh = wb.sheet_mut(0).unwrap();
        let anchor = gridcraft_model::Anchor { cell: CellRef::new(1, 1), dx: 3.0, dy: 4.0, width: 100.0, height: 80.0, mode: AnchorMode::MoveOnly };
        sh.controls.push(FormControl { id: 1, kind: ControlKind::Button, anchor, ..Default::default() });
        if with_shape {
            sh.shapes.push(gridcraft_model::Shape {
                id: 2,
                kind: gridcraft_model::ShapeKind::Rectangle,
                anchor: gridcraft_model::Anchor { cell: CellRef::new(30, 1), width: 40.0, height: 20.0, ..Default::default() },
                fill: gridcraft_model::Color::Auto,
                line: gridcraft_model::Color::Auto,
                text: String::new(),
                format: Default::default(),
                rotation: 0.0,
                math: Default::default(),
            });
        }
        let save = |wb: &Workbook| super::save_bytes(wb, "controls.xlsx").unwrap();
        let (opened, _) = open_bytes("controls.xlsx", &save(&wb)).unwrap();
        let sh = opened.sheet(0).unwrap();
        let original = &sh.controls[0];
        assert!(original.anchor.height > anchor.height + 1.0, "the far marker follows the rows fitted on open");
        let (back, _) = open_bytes("controls.xlsx", &save(&opened)).unwrap();
        assert_eq!(back.sheet(0).unwrap().controls[0].anchor, original.anchor);

        let mut session = Session::new();
        session.add_document(DocState::from_saved(opened, None, "Control".into(), Trust::FromFile));
        let held = session.doc().unwrap().wb.sheet(0).unwrap();
        assert_eq!(held.control_files.len(), 1, "the opened document holds the control's file markers");
        assert_eq!(held.drawing_files.is_empty(), !with_shape);
        let edit = if insert { ("home.insertRows", json!({"rows": "1:1"})) } else { ("home.rowHeight", json!({"rows": "3:3", "height": 60})) };
        session.execute(edit.0, edit.1).unwrap();
        let edited = &session.doc().unwrap().wb;
        let sh = edited.sheet(0).unwrap();
        let moved = &sh.controls[0];
        assert_eq!(moved.anchor.cell.row, anchor.cell.row + u32::from(insert));
        assert!(!sh.control_files.contains_key(&moved.id), "with_shape {with_shape}, insert {insert}");
        let (reopened, _) = open_bytes("controls.xlsx", &save(edited)).unwrap();
        let reopened = reopened.sheet(0).unwrap().controls[0].anchor;
        assert_eq!((reopened.cell, reopened.height.round()), (moved.anchor.cell, moved.anchor.height.round()));
    }
}

/// A group read with its placement moves and sizes with it on open, members included, and its
/// file transform still describes it.
#[test]
fn open_places_a_group_over_the_rows_it_fits() {
    use gridcraft_model::{
        AnchorMode, DrawingFile, DrawingGroup, DrawingMarker, DrawingPlacement, DrawingRef, Geometry, GroupFile, GroupFileMember, Image,
    };
    let emu = |px: i64| px * 9525;
    let from = DrawingMarker { col: 1, row: 1, col_off: 0, row_off: 0 };
    let to = DrawingMarker { col: 4, row: 6, col_off: 0, row_off: 0 };
    let placement = DrawingPlacement::TwoCell { from, to, edit_as: None };
    for geometry in [Geometry::Legacy, Geometry::Mac { digit_pt: 7 }] {
        let mut wb = book_with_unfitted_rows(geometry);
        let sh = wb.sheet_mut(0).unwrap();
        let read = sh.rect_anchor(placement_box(sh, &placement), AnchorMode::MoveAndSize);
        let extent = (emu(100), emu(100));
        sh.images.push(Image { id: 1, anchor: read, data: vec![1].into(), mime: "image/png".into(), alt: String::new() });
        let member = GroupFileMember {
            reference: DrawingRef::Image(1),
            anchor: read,
            transform: Some(gridcraft_model::ChildTransform { ext: extent, ..Default::default() }),
        };
        let file = GroupFile {
            anchor: read,
            off: (0, 0),
            ext: extent,
            child_offset: (0, 0),
            child_extent: extent,
            model_child_offset: (0, 0),
            model_child_extent: extent,
            fields: [true; 4],
            has_transform: true,
            edited: false,
            held_collapse: [None; 2],
            sort_lost_collapsed_rows: false,
            complete: true,
            flip: (false, false),
            rotation: 0,
            member_rotations: vec![],
            members: vec![member],
        };
        sh.groups.push(DrawingGroup {
            id: 2,
            name: "Group".into(),
            anchor: read,
            child_offset: (0, 0),
            child_extent: extent,
            flip: (false, false),
            rotation: 0,
            member_rotations: vec![],
            members: vec![DrawingRef::Image(1)],
            file: Some(file),
        });
        sh.drawing_files.insert(DrawingRef::Group(2), DrawingFile { anchor: read, placement: placement.clone() });
        fit_imported_rows(&mut wb);
        let sh = wb.sheet(0).unwrap();
        let want = placement_box(sh, &placement);
        let group = sh.drawing_group(2).unwrap();
        assert_box(sh.anchor_rect(&group.anchor), want, &format!("{geometry:?} group"));
        assert_box(sh.anchor_rect(&sh.images[0].anchor), want, &format!("{geometry:?} member"));
        assert!(sh.source_group(group).is_some(), "{geometry:?}: the file transform still describes the group");
        assert_eq!(sh.drawing_files[&DrawingRef::Group(2)].anchor, group.anchor);
    }
}

// Synthetic DrawingML, packaged with a generated workbook rather than a captured file.
fn group_projection_book(height: f32, attrs: &str, member_attrs: &str, nested: bool, custom: bool) -> Vec<u8> {
    use gridcraft_model::{Anchor, Color, DrawingGroup, DrawingRef, LineInfo, Shape, ShapeKind, StyleId};

    let mut wb = Workbook::new();
    let large = wb.styles.derive(StyleId::DEFAULT, |style| style.font.size = 36.0);
    let sh = wb.sheet_mut(0).unwrap();
    if height == 0.0 && !custom {
        // The Mac profile floors a positive custom default below one point to zero and
        // initially uses it for automatic rows. The saved row heights trigger fitting on open.
        sh.default_row_height = 2.0 / 3.0;
    }
    // Keep turned members away from the sheet's top edge, where anchor offsets clamp.
    sh.rows.insert(0, LineInfo { size: Some(120.0), custom: true, ..Default::default() });
    for row in 1..3 {
        sh.rows.insert(row, LineInfo { size: Some(height), custom, ..Default::default() });
        sh.set_value(CellRef::new(row, 0), gridcraft_core::Value::text("fit"));
        sh.set_style(CellRef::new(row, 0), large);
    }
    let anchor = Anchor { width: 40.0, height: 40.0, ..Anchor::default() };
    sh.shapes.push(Shape {
        id: 2,
        kind: ShapeKind::Rectangle,
        anchor,
        fill: Color::Auto,
        line: Color::Auto,
        text: String::new(),
        format: Default::default(),
        rotation: 0.0,
        math: Default::default(),
    });
    sh.groups.push(DrawingGroup {
        id: 1,
        name: "Frame".into(),
        anchor,
        child_offset: (0, 0),
        child_extent: (381000, 381000),
        flip: (false, false),
        rotation: 0,
        member_rotations: vec![],
        members: vec![DrawingRef::Shape(2)],
        file: None,
    });
    let generated = gridcraft_xlsx::write_xlsx(&wb).unwrap();
    let leaf = |id: u32, name: &str, a: &str, (x, y, w, h): (i64, i64, i64, i64)| {
        format!(
            r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{id}" name="{name}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm {a}><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp>"#
        )
    };
    let first = if nested {
        format!(
            r#"<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="4" name="Inner"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
<xdr:grpSpPr><a:xfrm flipH="1" rot="5400000"><a:off x="110" y="220"/><a:ext cx="20" cy="30"/><a:chOff x="30" y="40"/><a:chExt cx="100" cy="100"/></a:xfrm></xdr:grpSpPr>{}</xdr:grpSp>"#,
            leaf(2, "First", "", (40, 60, 20, 30))
        )
    } else {
        leaf(2, "First", member_attrs, (110, 220, 20, 30))
    };
    let second = leaf(3, "Second", "", (160, 270, 15, 10));
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
<xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>3</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="1" name="Frame"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
<xdr:grpSpPr><a:xfrm {attrs}><a:off x="610000" y="190500"/><a:ext cx="1200000" cy="760000"/><a:chOff x="100" y="200"/><a:chExt cx="100" cy="100"/></a:xfrm></xdr:grpSpPr>{first}{second}</xdr:grpSp>
<xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    );
    with_drawing_xml(generated, &drawing)
}

/// `xlsx` with its first drawing part replaced by `drawing`.
fn with_drawing_xml(xlsx: Vec<u8>, drawing: &str) -> Vec<u8> {
    with_xlsx_parts(xlsx, &[("xl/drawings/drawing1.xml", drawing)])
}

fn with_xlsx_parts(xlsx: Vec<u8>, replacements: &[(&str, &str)]) -> Vec<u8> {
    use std::io::{Cursor, Read, Write};
    use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

    let mut src = ZipArchive::new(Cursor::new(xlsx)).unwrap();
    let mut dst = ZipWriter::new(Cursor::new(Vec::new()));
    for entry in 0..src.len() {
        let mut part = src.by_index(entry).unwrap();
        let part_name = part.name().unwrap().to_string();
        dst.start_file(part_name.as_str(), SimpleFileOptions::default()).unwrap();
        if let Some((_, xml)) = replacements.iter().find(|(name, _)| *name == part_name) {
            dst.write_all(xml.as_bytes()).unwrap();
        } else {
            let mut bytes = Vec::new();
            part.read_to_end(&mut bytes).unwrap();
            dst.write_all(&bytes).unwrap();
        }
    }
    dst.finish().unwrap().into_inner()
}

fn assert_group_projection(wb: &Workbook, expected: [[f64; 4]; 2]) {
    use gridcraft_model::ObjectRect;
    let sh = wb.sheet(0).unwrap();
    let frame = sh.groups.iter().find(|g| g.name == "Frame").unwrap();
    let b = sh.anchor_rect(&frame.anchor);
    assert!(b.w > 0.0 && b.h > 0.0, "fitted group: {b:?}");
    assert_eq!(sh.shapes.len(), 2);
    for (s, [x, y, w, h]) in sh.shapes.iter().zip(expected) {
        assert_box(sh.anchor_rect(&s.anchor), ObjectRect { x: b.x + x * b.w, y: b.y + y * b.h, w: w * b.w, h: h * b.h }, "projected member");
    }
}

#[test]
fn collapsed_group_recovers_member_boxes_on_open() {
    let bytes = group_projection_book(0.0, "", "", false, false);
    let (read, _) = gridcraft_xlsx::read_xlsx(&bytes).unwrap();
    assert_eq!(read.sheet(0).unwrap().groups[0].anchor.height, 0.0);
    let (wb, _) = open_bytes("group.xlsx", &bytes).unwrap();
    assert_group_projection(&wb, [[0.10, 0.20, 0.20, 0.30], [0.60, 0.70, 0.15, 0.10]]);
}

#[test]
fn collapsed_group_with_a_skipped_member_recovers_the_rest_on_open() {
    let bytes = group_projection_book(0.0, "", "", false, false);
    let ole = r#"<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="5" name="Object"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="120" y="240"/><a:ext cx="10" cy="10"/></xdr:xfrm><a:graphic><a:graphicData uri="urn:example:embedded"/></a:graphic></xdr:graphicFrame>"#;
    let drawing = drawing_xml(&bytes).replacen("</xdr:grpSp>", &format!("{ole}</xdr:grpSp>"), 1);
    let (wb, warnings) = open_bytes("group.xlsx", &with_drawing_xml(bytes, &drawing)).unwrap();
    assert!(warnings.iter().any(|w| w.contains("embedded object")), "{warnings:?}");
    assert_group_projection(&wb, [[0.10, 0.20, 0.20, 0.30], [0.60, 0.70, 0.15, 0.10]]);
}

#[test]
fn collapsed_group_projects_flips_and_quarter_turns_on_open() {
    for (group, member, first, second) in [
        (r#"flipH="1""#, r#"flipV="1""#, [0.70, 0.20, 0.20, 0.30], [0.25, 0.70, 0.15, 0.10]),
        (r#"flipV="1""#, r#"flipH="1""#, [0.10, 0.50, 0.20, 0.30], [0.60, 0.20, 0.15, 0.10]),
        (r#"rot="5400000""#, r#"rot="16200000""#, [0.55, 0.05, 0.20, 0.30], [0.20, 0.60, 0.10, 0.15]),
        (r#"rot="10800000""#, r#"rot="10800000""#, [0.70, 0.50, 0.20, 0.30], [0.25, 0.20, 0.15, 0.10]),
        (r#"rot="16200000""#, r#"rot="5400000""#, [0.25, 0.65, 0.20, 0.30], [0.70, 0.25, 0.10, 0.15]),
    ] {
        let (wb, _) = open_bytes("group.xlsx", &group_projection_book(0.0, group, member, false, false)).unwrap();
        assert_group_projection(&wb, [first, second]);
    }
}

#[test]
fn collapsed_group_composes_nested_member_transforms_on_open() {
    let bytes = group_projection_book(0.0, r#"flipV="1" rot="16200000""#, "", true, false);
    let (wb, _) = open_bytes("group.xlsx", &bytes).unwrap();
    // Inner flip and clockwise turn in its own frame, then the outer flip and turn.
    assert_group_projection(&wb, [[0.57, 0.71, 0.04, 0.09], [0.20, 0.25, 0.10, 0.15]]);
}

#[test]
fn noncollapsed_group_keeps_base_geometry_on_open() {
    let (wb, warnings) = open_bytes("group.xlsx", &group_projection_book(20.0, "", "", false, false)).unwrap();
    assert_group_projection(&wb, [[0.10, 0.20, 0.20, 0.30], [0.60, 0.70, 0.15, 0.10]]);
    assert!(!warnings.iter().any(|w| w.contains("group")), "{warnings:?}");

    let (wb, warnings) = open_bytes("group.xlsx", &group_projection_book(20.0, r#"rot="5400000""#, "", false, false)).unwrap();
    assert_group_projection(&wb, [[0.50, 0.10, 0.30, 0.20], [0.20, 0.60, 0.10, 0.15]]);
    // The boxes turn, but the content inside them is still drawn unturned.
    assert!(warnings.iter().any(|w| w.contains("aren't drawn rotated")), "{warnings:?}");
    assert!(!warnings.iter().any(|w| w.contains("without its rotation")), "{warnings:?}");
}

fn drawing_xml(bytes: &[u8]) -> String {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("xl/drawings/drawing1.xml").unwrap().read_to_string(&mut xml).unwrap();
    xml
}

#[cfg(target_os = "macos")]
fn assert_excel_turned_group(rotation: i64, to: (u32, u32), frames: [[f64; 4]; 2]) -> std::result::Result<(), Box<dyn std::error::Error>> {
    use crate::{DocState, Session, Trust};
    use gridcraft_model::{AnchorMode, DrawingRef, ObjectRect, group_unturned_box};
    use serde_json::json;

    let (col, row) = to;
    // Explicit 53 pt columns and 15 pt leading rows reproduce the measured cell readbacks,
    // independently of font-dependent default widths and automatic row fitting.
    let rows: String = (1..=10).map(|r| format!(r#"<row r="{r}" ht="{}" customHeight="1"/>"#, if r <= 2 { 15 } else { 25 })).collect();
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetFormatPr defaultRowHeight="15"/><cols><col min="1" max="5" width="8.833333333333334" customWidth="1"/></cols><sheetData>{rows}</sheetData><drawing r:id="rId1"/></worksheet>"#
    );
    let marker = |tag, col, row| {
        format!("<xdr:{tag}><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:{tag}>")
    };
    let from = marker("from", 1, 2);
    let to = marker("to", col, row);
    let shapes: String = [(2, 0), (3, 1270000)].map(|(id, x)| format!(r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{id}" name="Member {id}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="{x}" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp>"#)).concat();
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><xdr:twoCellAnchor>{from}{to}<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="1" name="Turned group"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm rot="{rotation}"><a:off x="673100" y="381000"/><a:ext cx="2540000" cy="1270000"/><a:chOff x="0" y="0"/><a:chExt cx="2540000" cy="1270000"/></a:xfrm></xdr:grpSpPr>{shapes}</xdr:grpSp><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    );
    let bytes = with_xlsx_parts(
        group_projection_book(25.0, "", "", false, true),
        &[("xl/worksheets/sheet1.xml", &sheet), ("xl/drawings/drawing1.xml", &drawing)],
    );
    let (wb, _) = open_bytes("turned.xlsx", &bytes)?;
    let check = |wb: &Workbook, [x, y, w, h]: [f64; 4], height_pt| -> std::result::Result<(), Box<dyn std::error::Error>> {
        let sh = wb.sheet(0).ok_or("missing sheet")?;
        let group = sh.groups.first().ok_or("missing group")?;
        assert_eq!((group.rotation, group.anchor.mode), (rotation, AnchorMode::MoveAndSize));
        let rect = sh.drawing_rect(DrawingRef::Group(group.id)).ok_or("missing member bounds")?;
        let frame = group_unturned_box(rect, rotation);
        let near = |px: f64, pt: f64| assert!((px * 0.75 - pt).abs() < 0.01, "{rotation}, row 4 = {height_pt} pt: {} pt != {pt} pt", px * 0.75);
        for (px, pt) in [(frame.x, x), (frame.y, y), (frame.w, w), (frame.h, h), (f64::from(sh.row_height(3)), height_pt)] {
            near(px, pt);
        }
        let expected = group_unturned_box(ObjectRect { x, y, w, h }, rotation);
        for (px, pt) in [
            (sh.col_left(1), expected.x),
            (sh.row_top(2), expected.y),
            (sh.col_left(col), expected.x + expected.w),
            (sh.row_top(row), expected.y + expected.h),
        ] {
            near(px, pt);
        }
        Ok(())
    };
    check(&wb, frames[0], 25.0)?;
    // Untouched, the source markers and the group's source transform go back as read.
    let untouched = drawing_xml(&save_bytes(&wb, "turned.xlsx")?);
    let source_xfrm = drawing.split_once("<a:xfrm").and_then(|(_, rest)| rest.split_once("</a:xfrm>")).ok_or("source xfrm")?.0;
    assert!(untouched.contains(&from) && untouched.contains(&to) && untouched.contains(source_xfrm), "untouched group changed: {untouched}");
    let mut session = Session::new();
    session.add_document(DocState::from_saved(wb, None, "Turned".to_owned(), Trust::FromFile));
    session.execute("home.rowHeight", json!({"sheet": 0, "rows": "4:4", "points": 50}))?;
    let resized = &session.doc()?.wb;
    check(resized, frames[1], 50.0)?;
    let saved = save_bytes(resized, "turned.xlsx")?;
    let xml = drawing_xml(&saved);
    assert!(xml.contains(&from) && xml.contains(&to), "changed worksheet markers: {xml}");
    let [x, y, _, _] = frames[1];
    let emu = |pt: f64| (pt * 12700.0).round() as i64;
    // The frame origin follows the resized anchor. The `ext`/`chExt` scale is inherited
    // GridCraft export behavior, not an Excel readback: the probe did not save the workbook.
    let frame = format!(
        r#"<a:xfrm rot="{rotation}"><a:off x="{}" y="{}"/><a:ext cx="2540000" cy="1270000"/><a:chOff x="0" y="0"/><a:chExt cx="2540000" cy="1270000"/></a:xfrm>"#,
        emu(x),
        emu(y)
    );
    assert!(xml.contains(&frame), "incorrect saved frame: {xml}");
    let (reopened, _) = open_bytes("turned.xlsx", &saved)?;
    check(&reopened, frames[1], 50.0)?;
    assert_eq!(drawing_xml(&save_bytes(&reopened, "turned.xlsx")?), xml);
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn excel_turned_group_90_frame_markers() -> std::result::Result<(), Box<dyn std::error::Error>> {
    assert_excel_turned_group(5400000, (5, 6), [[109.0, -26.0, 100.0, 212.0], [96.5, -13.5, 125.0, 212.0]])
}

#[cfg(target_os = "macos")]
#[test]
fn excel_turned_group_270_frame_markers() -> std::result::Result<(), Box<dyn std::error::Error>> {
    assert_excel_turned_group(16200000, (5, 6), [[109.0, -26.0, 100.0, 212.0], [96.5, -13.5, 125.0, 212.0]])
}

#[cfg(target_os = "macos")]
#[test]
fn excel_turned_group_90_turned_markers() -> std::result::Result<(), Box<dyn std::error::Error>> {
    assert_excel_turned_group(5400000, (3, 10), [[6.0, 77.0, 200.0, 106.0], [-6.5, 89.5, 225.0, 106.0]])
}

#[cfg(target_os = "macos")]
#[test]
fn excel_turned_group_270_turned_markers() -> std::result::Result<(), Box<dyn std::error::Error>> {
    assert_excel_turned_group(16200000, (3, 10), [[6.0, 77.0, 200.0, 106.0], [-6.5, 89.5, 225.0, 106.0]])
}

#[test]
fn recovered_group_preserves_source_markers_and_transforms_on_save() {
    let original = group_projection_book(0.0, r#"flipH="1" rot="5400000""#, r#"flipV="1" rot="16200000""#, false, false);
    let (wb, _) = open_bytes("group.xlsx", &original).unwrap();
    let saved = save_bytes(&wb, "group.xlsx").unwrap();
    let xml = drawing_xml(&saved);
    let source = drawing_xml(&original);
    for tag in ["from", "to"] {
        let open = format!("<xdr:{tag}>");
        let close = format!("</xdr:{tag}>");
        let contents = |xml: &str| xml.split_once(&open).unwrap().1.split_once(&close).unwrap().0.to_owned();
        assert_eq!(contents(&xml), contents(&source));
    }
    assert!(xml.contains(r#"<a:xfrm rot="5400000" flipH="1"><a:off x="610000" y="190500"/><a:ext cx="1200000" cy="760000"/><a:chOff x="100" y="200"/><a:chExt cx="100" cy="100"/></a:xfrm>"#));
    assert!(xml.contains(r#"<a:xfrm rot="16200000" flipV="1"><a:off x="110" y="220"/><a:ext cx="20" cy="30"/></a:xfrm>"#));
    let (again, _) = open_bytes("group.xlsx", &saved).unwrap();
    let expected = [[0.55, 0.65, 0.20, 0.30], [0.20, 0.25, 0.10, 0.15]];
    assert_group_projection(&wb, expected);
    assert_group_projection(&again, expected);
    assert_eq!(drawing_xml(&save_bytes(&again, "group.xlsx").unwrap()), xml);
}

#[test]
fn collapsed_group_recovers_on_row_resize_with_undo_and_redo() {
    use crate::{DocState, Session, Trust};
    use gridcraft_model::ObjectRect;
    use serde_json::json;

    let bytes = group_projection_book(0.0, r#"flipV="1" rot="16200000""#, "", true, true);
    let (wb, _) = open_bytes("group.xlsx", &bytes).unwrap();
    let mut session = Session::new();
    session.add_document(DocState::from_saved(wb, None, "Group".to_owned(), Trust::FromFile));
    let member_boxes = |wb: &Workbook| -> Vec<ObjectRect> {
        let sheet = wb.sheet(0).unwrap();
        sheet.shapes.iter().map(|s| sheet.anchor_rect(&s.anchor)).collect()
    };
    let collapsed = member_boxes(&session.doc().unwrap().wb);
    assert!(collapsed.iter().all(|r| r.h == 0.0));
    session.execute("home.rowHeight", json!({"sheet": 0, "rows": "2:3", "height": 48})).unwrap();
    let wb = &session.doc().unwrap().wb;
    assert_group_projection(wb, [[0.57, 0.71, 0.04, 0.09], [0.20, 0.25, 0.10, 0.15]]);
    let grown = member_boxes(wb);
    let (reopened, _) = open_bytes("group.xlsx", &save_bytes(wb, "group.xlsx").unwrap()).unwrap();
    let reopened_boxes = member_boxes(&reopened);
    assert_eq!(reopened_boxes.len(), grown.len());
    for (actual, expected) in reopened_boxes.into_iter().zip(&grown) {
        assert_box(actual, *expected, "resized group after save");
    }
    session.execute("edit.undo", json!({})).unwrap();
    assert_eq!(member_boxes(&session.doc().unwrap().wb), collapsed);
    session.execute("edit.redo", json!({})).unwrap();
    assert_eq!(member_boxes(&session.doc().unwrap().wb), grown);
}

/// A sort leaves the zero-height rows a collapsed group spans where they are (Batch 5
/// `x38-collapsed-sort-moves`). When the shown rows it moves change height under the group's
/// markers, it holds the group by its coincident row pair, and a later fit of the collapsed rows
/// recovers the group as it would have without the sort. A second sort among the shown rows
/// keeps the hold.
#[test]
fn collapsed_group_recovers_during_sort_row_fit() {
    use crate::{DocState, Session, Trust};
    use gridcraft_model::{DrawingRef, LineInfo};
    use serde_json::json;

    let bytes = group_projection_book(0.0, r#"flipV="1" rot="16200000""#, "", true, true);
    let (mut wb, _) = open_bytes("group.xlsx", &bytes).unwrap();
    let sh = wb.sheet_mut(0).unwrap();
    sh.rows.insert(3, LineInfo { size: Some(60.0), custom: true, ..Default::default() });
    sh.rows.insert(5, LineInfo { size: Some(0.0), custom: true, ..Default::default() });
    for (row, key) in [1.0, 3.0, 2.0, 5.0, 4.0, 6.0].into_iter().enumerate() {
        // Keep the large font in the original zero-height rows.
        sh.set_value(CellRef::new(row as u32, 0), gridcraft_core::Value::Number(key));
    }
    let root = DrawingRef::Group(1);
    let refs: Vec<_> = std::iter::once(root).chain(sh.group_contents(1)).collect();
    let boxes = |wb: &Workbook| {
        let sh = wb.sheet(0).unwrap();
        refs.iter().map(|&r| sh.anchor_rect(&sh.raw_drawing_anchor(r).unwrap())).collect::<Vec<_>>()
    };
    let run = |wb, cmd, params| {
        let mut session = Session::new();
        session.add_document(DocState::from_saved(wb, None, "Group".to_owned(), Trust::FromFile));
        session.execute(cmd, params).unwrap();
        session.doc().unwrap().wb.clone()
    };
    let sort = |wb| run(wb, "data.sort", json!({"range": "A1:D6", "header": false, "keys": [{"column": "A"}]}));
    let held = sort(wb.clone());
    let held_sheet = held.sheet(0).unwrap();
    // Only rows 1, 4 and 5 show: their keys 1, 5 and 4 sort among them. Rows 2, 3 and 6 keep theirs.
    for (row, key) in [1.0, 3.0, 2.0, 4.0, 5.0, 6.0].into_iter().enumerate() {
        assert_eq!(held_sheet.value(CellRef::new(row as u32, 0)), gridcraft_core::Value::Number(key));
    }
    let original = wb.sheet(0).unwrap();
    for row in [0, 1, 2, 5] {
        assert_eq!(held_sheet.rows.get(&row), original.rows.get(&row), "row {} stays", row + 1);
    }
    assert_eq!((held_sheet.row_height(3), held_sheet.row_height(4)), (original.row_height(4), original.row_height(3)));
    for (actual, expected) in boxes(&held).into_iter().zip(boxes(&wb)) {
        assert_box(actual, expected, "held group box before fitting");
    }

    assert!(!held_sheet.drawing_files.contains_key(&root), "row heights changed under the named marks");
    assert!(held_sheet.source_group(held_sheet.drawing_group(1).unwrap()).is_none(), "the held source is layout-only");

    let control = run(wb.clone(), "home.autofitRowHeight", json!({"rows": "2:2"}));
    let fit = |wb| run(wb, "home.autofitRowHeight", json!({"rows": "2:2"}));
    let fitted_later = fit((*held).clone());

    // A second sort among the shown rows keeps the hold.
    let mut reordered = (*held).clone();
    let sh = reordered.sheet_mut(0).unwrap();
    sh.set_value(CellRef::new(3, 0), gridcraft_core::Value::Number(5.0));
    sh.set_value(CellRef::new(4, 0), gridcraft_core::Value::Number(4.0));
    let resorted = sort(reordered);
    assert_eq!(resorted.sheet(0).unwrap().row_height(3), original.row_height(3), "the second sort moved the shown rows back");
    let fitted_after_second_sort = fit((*resorted).clone());

    let expected = boxes(&control);
    assert!(expected[0].h > 0.0 && expected[1..].iter().all(|r| r.h > 0.0), "control: {expected:?}");
    for actual in [&fitted_later, &fitted_after_second_sort] {
        for (actual, expected) in boxes(actual).into_iter().zip(&expected) {
            assert_box(actual, *expected, "collapsed group box after sort and fit");
        }
    }
}

/// Hidden and zero-height rows never move in a sort, so a collapsed group's coincident span
/// loses a row only when the span holds a row that shows. That takes a marker offset past its
/// cell: here the group's `from` marker sits 20 px into row 2, which is 20 px tall, and its `to`
/// marker at the top of row 4, with row 3 at zero height between them. Once a sort moves row 2
/// out, even between rows of equal height, the group stays collapsed when row 3, still in its
/// span, is given a height (X38 decision c); without that sort row 3 grows it back.
#[test]
fn held_collapsed_group_ignores_rows_it_no_longer_spans_after_sort() {
    use crate::{DocState, Session, Trust};
    use gridcraft_model::{DrawingRef, LineInfo};
    use serde_json::json;

    let book = group_projection_book(0.0, r#"flipV="1" rot="16200000""#, "", true, true);
    let past_cell = "<xdr:row>1</xdr:row><xdr:rowOff>190500</xdr:rowOff>";
    let drawing = drawing_xml(&book).replacen("<xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff>", past_cell, 1);
    assert!(drawing.contains(past_cell));
    let (mut wb, _) = open_bytes("group.xlsx", &book).unwrap();
    let sh = wb.sheet_mut(0).unwrap();
    sh.rows.insert(1, LineInfo { size: Some(20.0), custom: true, ..Default::default() });
    for (row, key) in [1.0, 6.0, 2.0, 3.0, 4.0, 5.0].into_iter().enumerate() {
        sh.set_value(CellRef::new(row as u32, 0), gridcraft_core::Value::Number(key));
    }
    let (wb, _) = open_bytes("group.xlsx", &with_drawing_xml(gridcraft_xlsx::write_xlsx(&wb).unwrap(), &drawing)).unwrap();
    let session = |wb| {
        let mut session = Session::new();
        session.add_document(DocState::from_saved(wb, None, "Group".to_owned(), Trust::FromFile));
        session
    };
    let root = |s: &Session| {
        let sh = s.doc().unwrap().wb.sheet(0).unwrap();
        sh.anchor_rect(&sh.raw_drawing_anchor(DrawingRef::Group(1)).unwrap())
    };
    let resized = |s: &Session, rows: &str, height: f64| {
        let mut s = session((*s.doc().unwrap().wb).clone());
        s.execute("home.rowHeight", json!({"sheet": 0, "rows": rows, "height": height})).unwrap();
        root(&s)
    };
    let mut s = session(wb);
    let collapsed = root(&s);
    let top = s.doc().unwrap().wb.sheet(0).unwrap().row_top(3);
    assert_eq!((collapsed.y, collapsed.h), (top, 0.0), "{collapsed:?}");
    let grown = resized(&s, "3:3", 150.0);
    assert!(grown.h > 0.0, "without a sort, row 3 grows the group back: {grown:?}");

    // Shown rows 1, 2, 4, 5 and 6 sort; row 2 (key 6) goes to row 6. Zero-height row 3 stays.
    s.execute("data.sort", json!({"range": "A1:D6", "header": false, "keys": [{"column": "A"}]})).unwrap();
    let sh = s.doc().unwrap().wb.sheet(0).unwrap();
    let keys: Vec<_> = (0..6).map(|row| sh.value(CellRef::new(row, 0))).collect();
    assert_eq!(keys, [1.0, 3.0, 2.0, 4.0, 5.0, 6.0].map(gridcraft_core::Value::Number));
    assert_eq!(sh.row_top(3), top, "the rows above the group keep their heights");
    let file = sh.drawing_group(1).unwrap().file.as_ref().unwrap();
    assert!(file.sort_lost_collapsed_rows && file.held_collapse == [None; 2], "the sort ended the hold");
    let held = root(&s);
    assert_eq!((held.y, held.h), (collapsed.y, 0.0), "{held:?}");
    for (rows, height) in [("3:3", 150.0), ("6:6", 30.0)] {
        let after = resized(&s, rows, height);
        assert_eq!((after.y, after.h), (held.y, 0.0), "resizing {rows}: {after:?}");
    }
}

/// Synthetic version of the Batch 5 `x38-collapsed-sort-*` fixtures: keys in A5:A10 (B:D hold
/// the key times 10 plus 1..3), rows 7:8 saved as `ht="0" customHeight="1"` with no `hidden`
/// flag, and a move-and-size group of two shapes anchored F7 to I9 with zero-offset markers, so
/// its frame sits collapsed over rows 7:8.
fn collapsed_sort_book(keys: [f64; 6]) -> Vec<u8> {
    use gridcraft_model::{Anchor, Color, LineInfo, Shape, ShapeKind};

    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    for (row, key) in (4..10).zip(keys) {
        for col in 0..4 {
            sh.set_value(CellRef::new(row, col), gridcraft_core::Value::Number(key * if col == 0 { 1.0 } else { 10.0 } + f64::from(col)));
        }
    }
    for row in [6, 7] {
        sh.rows.insert(row, LineInfo { size: Some(0.0), custom: true, ..Default::default() });
    }
    // A placeholder drawing for the generated package; its part is replaced below.
    sh.shapes.push(Shape {
        id: 2,
        kind: ShapeKind::Rectangle,
        anchor: Anchor { width: 40.0, height: 40.0, ..Anchor::default() },
        fill: Color::Auto,
        line: Color::Auto,
        text: String::new(),
        format: Default::default(),
        rotation: 0.0,
        math: Default::default(),
    });
    let generated = gridcraft_xlsx::write_xlsx(&wb).unwrap();
    let (cx, cy) = (3 * 609600, 2 * 190500);
    let leaf = |id: u32, name: &str, y: i64| {
        format!(
            r#"<xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{id}" name="{name}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="3048000" y="{}"/><a:ext cx="{cx}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp>"#,
            1143000 + y,
            cy / 2
        )
    };
    let drawing = format!(
        r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<xdr:twoCellAnchor><xdr:from><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>6</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>
<xdr:to><xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>
<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="1" name="Collapsed group"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>
<xdr:grpSpPr><a:xfrm><a:off x="3048000" y="1143000"/><a:ext cx="{cx}" cy="{cy}"/><a:chOff x="3048000" y="1143000"/><a:chExt cx="{cx}" cy="{cy}"/></a:xfrm></xdr:grpSpPr>{}{}</xdr:grpSp>
<xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#,
        leaf(2, "Collapsed top", 0),
        leaf(3, "Collapsed bottom", cy / 2)
    );
    with_drawing_xml(generated, &drawing)
}

/// Excel for Mac 16.115.2, action probes `x38-collapsed-sort-moves` and `-stays` (Batch 5):
/// sorting A5:D10 by column A permutes only the visible rows 5, 6, 9 and 10 among themselves.
/// The zero-height rows 7:8 keep their keys, cells and height, as Microsoft's "Sort data in a
/// range or table" says of hidden rows; the collapsed group stays at F7 with no height and
/// grows back to 30 pt once rows 7 and 8 are set to 15 pt, even after saving and reopening.
#[test]
fn sort_leaves_zero_height_rows_and_their_collapsed_group_in_place() {
    use crate::{DocState, Session, Trust};
    use gridcraft_model::DrawingRef;
    use serde_json::json;

    for (keys, sorted) in
        [([3.0, 4.0, 6.0, 5.0, 1.0, 2.0], [1.0, 2.0, 6.0, 5.0, 3.0, 4.0]), ([2.0, 1.0, 3.0, 4.0, 6.0, 5.0], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0])]
    {
        let (wb, _) = open_bytes("collapsed.xlsx", &collapsed_sort_book(keys)).unwrap();
        let mut s = Session::new();
        s.add_document(DocState::from_saved(wb, None, "Collapsed".to_owned(), Trust::FromFile));
        let sheet = |s: &Session| s.doc().unwrap().wb.sheets[0].clone();
        let group = |sh: &gridcraft_model::Sheet| sh.anchor_rect(&sh.raw_drawing_anchor(DrawingRef::Group(1)).unwrap());
        let before = sheet(&s);
        let frame = group(&before);
        assert_eq!((frame.y, frame.h), (before.row_top(6), 0.0), "{keys:?}: collapsed over rows 7:8");

        s.execute("data.sort", json!({"range": "A5:D10", "header": false, "keys": [{"column": "A"}]})).unwrap();
        let after = sheet(&s);
        for (row, key) in (4..10).zip(sorted) {
            for col in 0..4 {
                let want = key * if col == 0 { 1.0 } else { 10.0 } + f64::from(col);
                assert_eq!(after.value(CellRef::new(row, col)), gridcraft_core::Value::Number(want), "{keys:?}: row {}", row + 1);
            }
        }
        assert_eq!(after.rows, before.rows, "{keys:?}: every row keeps its height");
        assert_box(group(&after), frame, "group after the sort");

        let saved = save_bytes(&s.doc().unwrap().wb, "sorted.xlsx").unwrap();
        let (reopened, _) = open_bytes("sorted.xlsx", &saved).unwrap();
        let reopened_sheet = reopened.sheet(0).unwrap();
        assert_eq!((6..8).map(|r| reopened_sheet.row_height(r)).collect::<Vec<_>>(), [0.0, 0.0]);
        for row in 4..10 {
            for col in 0..4 {
                let c = CellRef::new(row, col);
                assert_eq!(reopened_sheet.value(c), after.value(c));
            }
        }
        assert_box(group(reopened_sheet), frame, "reopened group after the sort");
        let mut reopened_session = Session::new();
        reopened_session.add_document(DocState::from_saved(reopened, None, "Sorted".to_owned(), Trust::FromFile));
        reopened_session.execute("home.rowHeight", json!({"sheet": 0, "rows": "7:8", "points": 15})).unwrap();
        assert_box(group(&sheet(&reopened_session)), gridcraft_model::ObjectRect { h: 40.0, ..frame }, "reopened group recovers");

        s.execute("home.rowHeight", json!({"sheet": 0, "rows": "7:8", "points": 15})).unwrap();
        let grown = sheet(&s);
        assert_box(group(&grown), gridcraft_model::ObjectRect { h: 40.0, ..frame }, "group after rows 7:8 take 15 pt");

        s.execute("edit.undo", json!({})).unwrap();
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(sheet(&s), before, "{keys:?}: undo restores the sheet");
        s.execute("edit.redo", json!({})).unwrap();
        assert_eq!(sheet(&s), after, "redo restores the sort");
        s.execute("edit.redo", json!({})).unwrap();
        assert_eq!(sheet(&s), grown, "redo restores the resize");
    }
}

#[test]
fn non_quarter_group_keeps_unturned_layout_and_warning() {
    let (wb, warnings) = open_bytes("group.xlsx", &group_projection_book(20.0, r#"rot="3000000""#, "", false, false)).unwrap();
    assert_group_projection(&wb, [[0.10, 0.20, 0.20, 0.30], [0.60, 0.70, 0.15, 0.10]]);
    assert!(warnings.iter().any(|w| w.contains("a rotated group was laid out without its rotation")));
    assert!(drawing_xml(&save_bytes(&wb, "group.xlsx").unwrap()).contains(r#"<a:xfrm rot="3000000">"#));
}

fn book(rtl: bool, cells: &[(&str, gridcraft_core::Value, gridcraft_model::HAlign)]) -> Workbook {
    let mut wb = Workbook::new();
    let ids: Vec<_> = cells.iter().map(|(_, _, h)| wb.styles.derive(gridcraft_model::StyleId::DEFAULT, |st| st.align.h = *h)).collect();
    let sh = wb.sheet_mut(0).unwrap();
    sh.right_to_left = rtl;
    for ((at, value, _), id) in cells.iter().zip(ids) {
        let c = CellRef::parse(at).unwrap();
        sh.set_value(c, value.clone());
        sh.set_style(c, id);
    }
    wb
}

fn copied(wb: &Workbook, range: &str) -> String {
    let r = RangeRef::parse(range).unwrap();
    range_html(wb, 0, r, &crate::display::range_text(wb, 0, r)).unwrap()
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(unix)]
#[test]
fn save_fails_upfront_when_the_temp_name_is_taken() {
    // Another local user who can write the directory must not be able to point the
    // save's predictable temporary name at their own file: creation is exclusive.
    let dir = std::env::temp_dir().join(format!("gridcraft-fs-safety-temp-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, b"original").unwrap();
    let dest = dir.join("book.xlsx");
    std::os::unix::fs::symlink(&victim, dir.join("book.xlsx.sctmp")).unwrap();
    let err = write_file(dest.to_str().unwrap(), b"new").unwrap_err();
    assert_eq!(std::fs::read(&victim).unwrap(), b"original");
    assert!(!dir.join("book.xlsx").exists(), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(unix)]
#[test]
fn save_keeps_the_destination_access_restrictions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("gridcraft-fs-safety-permissions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("private.xlsx");
    std::fs::write(&dest, b"v1").unwrap();
    std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600)).unwrap();
    write_file(dest.to_str().unwrap(), b"v2").unwrap();
    let mode = std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    // The mode is set outright from the old file's, not through the umask: group and other access
    // it had stay as they were.
    for old in [0o640, 0o664] {
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(old)).unwrap();
        write_file(dest.to_str().unwrap(), b"v3").unwrap();
        assert_eq!(std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777, old);
    }
    assert!(!dir.join("private.xlsx.sctmp").exists());
    // And a brand-new file is created with the restrictive, not permissive, default.
    let fresh = dir.join("new.xlsx");
    write_file(fresh.to_str().unwrap(), b"v").unwrap();
    let mode = std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
    assert!(mode & 0o022 == 0, "mode {mode:o}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without the old group, a saved file keeps the old owner and other bits and nothing for a group.
#[cfg(not(target_arch = "wasm32"))]
#[cfg(unix)]
#[test]
fn restored_mode_drops_the_group_and_special_bits_when_the_group_is_lost() {
    assert_eq!(super::restored_mode(0o100_664, true), 0o664);
    assert_eq!(super::restored_mode(0o100_664, false), 0o604);
    assert_eq!(super::restored_mode(0o102_444, false), 0o404, "an original read-only file stays read-only, setgid is dropped");
    assert_eq!(super::restored_mode(0o104_755, false), 0o705, "setuid is dropped");
}

#[cfg(not(target_arch = "wasm32"))]
#[cfg(unix)]
#[test]
fn fresh_save_drops_group_and_other_write_under_a_permissive_umask() {
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os("GRIDCRAFT_UMASK_CHILD").is_none() {
        // Re-run this test in a child shell whose umask is 0002.
        let exe = std::env::current_exe().unwrap();
        let status = std::process::Command::new("sh")
            .arg("-c")
            .arg("umask 0002 && exec \"$0\" --exact io::tests::fresh_save_drops_group_and_other_write_under_a_permissive_umask")
            .arg(exe)
            .env("GRIDCRAFT_UMASK_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let dir = std::env::temp_dir().join(format!("gridcraft-fs-safety-umask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fresh = dir.join("new.xlsx");
    write_file(fresh.to_str().unwrap(), b"v").unwrap();
    let mode = std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(mode & 0o022 == 0, "mode {mode:o}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn open_refuses_directories_and_unknowable_lengths() {
    let dir = std::env::temp_dir().join(format!("gridcraft-fs-safety-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(read_file(dir.to_str().unwrap()).is_err(), "a directory is not a regular file");
    assert!(read_file(dir.join("missing").to_str().unwrap()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn html_export_refuses_an_outsized_grid_instead_of_growing_forever() {
    // #2387: the used rectangle alone bounds the output (every row writes the whole
    // column span), so a sparse sheet with one cell at A1 and another far right
    // 300 rows down is 4.9M cells → refused before a byte of `<td>` is written.
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    sh.set_value(CellRef::new(0, 0), gridcraft_core::Value::Text("start".into()));
    sh.set_value(CellRef::new(300, 16383), gridcraft_core::Value::Text("corner".into()));
    let err = to_html(&wb, 0).unwrap_err();
    assert!(err.to_string().contains("too tall × wide"), "{err}");
    // A normal sheet is fine.
    let mut ok = Workbook::new();
    ok.sheet_mut(0).unwrap().set_value(CellRef::new(5, 2), gridcraft_core::Value::Text("t".into()));
    assert!(to_html(&ok, 0).is_ok());
}

#[test]
fn html_export_embeds_images_as_data_uris() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().images.push(gridcraft_model::Image {
        id: 1,
        anchor: gridcraft_model::Anchor { cell: CellRef::new(0, 0), dx: 0.0, dy: 0.0, width: 72.0, height: 36.0, mode: Default::default() },
        data: vec![1, 2, 3].into(),
        mime: "image/png".into(),
        alt: "a \"logo\"".into(),
    });
    let html = to_html(&wb, 0).unwrap();
    assert!(
        html.contains("<img src=\"data:image/png;base64,AQID\" alt=\"a &quot;logo&quot;\" style=\"position:absolute;left:0px;top:0px;width:72px;height:36px\"></div></body>"),
        "{html}"
    );
    assert!(html.contains("<div style=\"position:relative\"><table"), "{html}");
    assert!(!to_html(&Workbook::new(), 0).unwrap().contains("<img"), "no images, no <img>");
}

#[test]
fn html_export_places_images_at_their_anchor_using_sheet_geometry() {
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    sh.cols.insert(1, gridcraft_model::LineInfo { size: Some(100.0), ..Default::default() });
    sh.rows.insert(1, gridcraft_model::LineInfo { size: Some(30.0), ..Default::default() });
    sh.images.push(gridcraft_model::Image {
        id: 1,
        anchor: gridcraft_model::Anchor { cell: CellRef::new(3, 2), dx: 5.0, dy: 7.0, width: 10.0, height: 20.0, mode: Default::default() },
        data: vec![1].into(),
        mime: "image/png".into(),
        alt: String::new(),
    });
    sh.set_value(CellRef::new(1, 1), gridcraft_core::Value::Number(1.0));
    let html = to_html(&wb, 0).unwrap();
    // The table starts at B2; the picture is at C4: one 100 px column and two rows (30 + 20) further on.
    assert!(html.contains("<col style=\"width:100px\">"), "{html}");
    assert!(html.contains("<tr style=\"height:30px\">"), "{html}");
    assert!(html.contains("left:105px;top:57px;width:10px;height:20px"), "{html}");
}

fn book_with_picture(anchor: &str, cell_at: (u32, u32)) -> Workbook {
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    sh.set_value(CellRef::new(cell_at.0, cell_at.1), gridcraft_core::Value::Number(1.0));
    sh.images.push(gridcraft_model::Image {
        id: 1,
        anchor: gridcraft_model::Anchor {
            cell: CellRef::parse(anchor).unwrap(),
            dx: 0.0,
            dy: 0.0,
            width: 10.0,
            height: 10.0,
            mode: Default::default(),
        },
        data: vec![1].into(),
        mime: "image/png".into(),
        alt: String::new(),
    });
    wb
}

#[test]
fn html_export_places_images_past_hidden_columns_and_rows() {
    let mut wb = book_with_picture("C3", (0, 0));
    let sh = wb.sheet_mut(0).unwrap();
    sh.set_value(CellRef::new(2, 2), gridcraft_core::Value::Number(2.0));
    sh.cols.insert(1, gridcraft_model::LineInfo { hidden: true, ..Default::default() });
    sh.rows.insert(1, gridcraft_model::LineInfo { hidden: true, ..Default::default() });
    let html = to_html(&wb, 0).unwrap();
    // Column B and row 2 take no room: C3 is one default column and row from A1.
    assert_eq!(html.matches("<col ").count(), 2, "{html}");
    assert_eq!(html.matches("<tr ").count(), 2, "{html}");
    assert!(html.contains("left:64px;top:20px"), "{html}");
}

#[test]
fn html_export_places_images_above_and_left_of_the_table() {
    let html = to_html(&book_with_picture("A1", (2, 2)), 0).unwrap();
    // The table starts at C3, so a picture at A1 sits before it instead of failing.
    assert!(html.contains("left:-128px;top:-40px"), "{html}");
}

#[test]
fn html_export_marks_right_to_left_sheets() {
    use gridcraft_core::Value;
    use gridcraft_model::HAlign;
    let wb = book(true, &[("A1", Value::text("Hello!"), HAlign::General), ("B1", Value::Number(-5.0), HAlign::General)]);
    let html = to_html(&wb, 0).unwrap();
    assert!(html.contains("<body><table dir=\"rtl\">"), "{html}");
    assert!(html.contains("<td style=\"\" dir=\"auto\">Hello!</td>"), "Latin text keeps its own direction: {html}");
    assert!(html.contains("<td style=\"text-align:left;\" dir=\"ltr\">-5</td>"), "numbers mirror to the left and keep their sign in front: {html}");
    let clip = copied(&wb, "A1:B1");
    assert!(clip.starts_with("<table dir=\"rtl\" style="), "{clip}");
    assert_eq!(clip.matches("dir=\"auto\"").count(), 1, "{clip}");
    assert!(clip.contains("text-align:left;\" dir=\"ltr\">-5</td>"), "{clip}");

    let ltr = book(false, &[("A1", Value::text("Hello!"), HAlign::General)]);
    assert!(to_html(&ltr, 0).unwrap().contains("<body><table><tr>"));
    assert!(copied(&ltr, "A1").starts_with("<table style="));
}

#[test]
fn html_export_lets_arabic_general_text_align_by_direction() {
    use gridcraft_core::Value;
    use gridcraft_model::HAlign;
    let wb = book(
        false,
        &[
            ("A1", Value::text("مرحبا!"), HAlign::General),
            ("B1", Value::text("שלום"), HAlign::Left),
            ("C1", Value::text("مرحبا"), HAlign::Center),
            ("D1", Value::text("Hello"), HAlign::General),
        ],
    );
    let html = to_html(&wb, 0).unwrap();
    assert!(html.contains("<td style=\"\" dir=\"auto\">مرحبا!</td>"), "General Arabic text aligns by its direction: {html}");
    assert!(html.contains("<td style=\"text-align:left;\" dir=\"auto\">שלום</td>"), "explicit alignment stays: {html}");
    assert!(html.contains("<td style=\"text-align:center;\" dir=\"auto\">مرحبا</td>"), "{html}");
    assert!(html.contains("<td style=\"text-align:left;\">Hello</td>"), "{html}");
    assert!(html.contains("<body><table><tr>"), "a left-to-right sheet has no table direction: {html}");

    let clip = copied(&wb, "A1:D1");
    let cells: Vec<&str> = clip.split("<td ").skip(1).collect();
    assert_eq!(cells.len(), 4, "{clip}");
    assert!(cells[0].contains("dir=\"auto\"") && !cells[0].contains("text-align"), "{clip}");
    assert!(cells[1].contains("text-align:left;") && cells[1].contains("dir=\"auto\""), "{clip}");
    assert!(cells[3].contains("text-align:left;") && !cells[3].contains("dir="), "{clip}");
}

#[test]
fn html_export_of_latin_ltr_sheet_is_unchanged() {
    use gridcraft_core::Value;
    use gridcraft_model::HAlign;
    let mut wb = book(
        false,
        &[
            ("A1", Value::text("Name"), HAlign::General),
            ("B1", Value::text("Qty"), HAlign::Center),
            ("A2", Value::text("Apples & <pears>"), HAlign::General),
            ("B2", Value::Number(3.0), HAlign::General),
            ("A3", Value::text("Total"), HAlign::Right),
        ],
    );
    wb.sheet_mut(0).unwrap().merges.push(RangeRef::parse("A3:B3").unwrap());
    assert_eq!(
        to_html(&wb, 0).unwrap(),
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Sheet1</title><style>table{border-collapse:collapse;font-family:Calibri,Carlito,Arial,sans-serif;font-size:11pt}td{border:1px solid #d4d4d4;padding:2px 4px;white-space:nowrap}</style></head><body><table>\
             <tr><td style=\"text-align:left;\">Name</td><td style=\"text-align:center;\">Qty</td></tr>\
             <tr><td style=\"text-align:left;\">Apples &amp; &lt;pears&gt;</td><td style=\"text-align:right;\">3</td></tr>\
             <tr><td style=\"text-align:right;\" rowspan=\"1\" colspan=\"2\">Total</td></tr>\
             </table></body></html>"
    );
    let cell = "border:1px solid #d4d4d4;padding:2px 4px;white-space:pre-wrap;";
    assert_eq!(
        copied(&wb, "A1:B2"),
        format!(
            "<table style=\"border-collapse:collapse;font-family:Calibri,Carlito,Arial,sans-serif;font-size:11pt\">\
                 <tr><td style=\"{cell}text-align:left;\">Name</td><td style=\"{cell}text-align:center;\">Qty</td></tr>\
                 <tr><td style=\"{cell}text-align:left;\">Apples &amp; &lt;pears&gt;</td><td style=\"{cell}text-align:right;\">3</td></tr></table>"
        )
    );
}

#[test]
fn html_export_fails_instead_of_dropping_cells_past_the_row_limit() {
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    sh.set_value(CellRef::new(0, 0), gridcraft_core::Value::text("near"));
    sh.set_value(CellRef::new(149_999, 0), gridcraft_core::Value::text("far"));
    assert!(save_bytes(&wb, "book.html").is_err());
    let sh = wb.sheet_mut(0).unwrap();
    sh.remove_cell(CellRef::new(149_999, 0));
    sh.set_value(CellRef::new(100_000, 0), gridcraft_core::Value::text("far"));
    let html = String::from_utf8(save_bytes(&wb, "book.html").unwrap()).unwrap();
    assert!(html.contains(">near</td>") && html.contains(">far</td>"));
}

#[test]
fn macros_are_saved_only_into_xlsm() {
    let mut wb = Workbook::new();
    wb.vba_project = Some(b"vba".to_vec().into());
    let has_macros = |path: &str| {
        let bytes = save_bytes(&wb, path).unwrap();
        gridcraft_xlsx::read_xlsx(&bytes).unwrap().0.vba_project.is_some()
    };
    assert!(has_macros("book.xlsm"));
    assert!(has_macros("BOOK.XLSM"));
    assert!(!has_macros("book.xlsx"), "an .xlsx never carries a VBA project");
    assert!(has_macros("book.xltm"), "a macro-enabled template keeps the VBA project");
    assert!(!has_macros("book.xltx"), "a macro-free template never carries a VBA project");
    assert!(wb.vba_project.is_some(), "the open workbook keeps its macros");
}

#[test]
fn csv_named_history_does_not_get_the_reserved_sheet_name() {
    for file in ["History.csv", "hIsToRy.csv", "history.tsv"] {
        let (wb, _) = open_bytes(file, b"1\n").unwrap();
        let name = wb.sheets[0].name.clone();
        assert!(wb.check_sheet_name(&name, Some(0)).is_ok(), "{file} opened as {name:?}");
    }
    let (wb, _) = open_bytes("Sales.csv", b"1\n").unwrap();
    assert_eq!(wb.sheets[0].name, "Sales");
}

#[test]
fn csv_and_text_open_read_day_first_dates_and_report_a_guessed_order() {
    let may = gridcraft_core::date::serial_from_ymd(gridcraft_core::DateSystem::D1900, 2026, 5, 31).unwrap();
    let april = gridcraft_core::date::serial_from_ymd(gridcraft_core::DateSystem::D1900, 2026, 4, 3).unwrap();
    for file in ["dates.csv", "dates.txt"] {
        let (wb, warnings) = open_bytes(file, b"When\n31/05/2026\n03/04/2026\n").unwrap();
        assert_eq!(wb.sheet(0).unwrap().value(CellRef::new(1, 0)), gridcraft_core::Value::Number(may), "{file}");
        assert_eq!(wb.sheet(0).unwrap().value(CellRef::new(2, 0)), gridcraft_core::Value::Number(april), "{file}");
        assert!(warnings.is_empty(), "{file}: {warnings:?}");
    }
    let (_, warnings) = open_bytes("ambiguous.csv", b"When\n03/04/2026\n12/01/2026\n").unwrap();
    assert!(warnings.iter().any(|w| w.contains("column A") && w.contains("ambiguous")), "{warnings:?}");
}

/// A save that can't be put in place (here a folder already has the workbook's name, as
/// with a file another app holds locked) fails without leaving `<name>.sctmp` behind.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn failed_save_leaves_no_temporary_file() {
    let dir = std::env::temp_dir().join(format!("gridcraft-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let blocked = dir.join("Book1.xlsx");
    std::fs::create_dir(&blocked).unwrap();
    assert!(write_file(blocked.to_str().unwrap(), b"workbook").is_err());
    assert!(!dir.join("Book1.xlsx.sctmp").exists(), "the temporary file is removed");
    // An ordinary save still works and leaves only the workbook.
    let ok = dir.join("Book2.xlsx");
    write_file(ok.to_str().unwrap(), b"workbook").unwrap();
    assert_eq!(std::fs::read(&ok).unwrap(), b"workbook");
    assert!(!dir.join("Book2.xlsx.sctmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save replaces an existing workbook with exactly the new bytes, and a save into a folder
/// that doesn't exist fails without creating anything. The flush to disk before the rename is
/// not covered: a power loss can't be simulated in a unit test.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn save_writes_exact_bytes_and_fails_cleanly_without_a_folder() {
    let dir = std::env::temp_dir().join(format!("gridcraft-write-exact-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("Book.xlsx");
    std::fs::write(&dest, b"old workbook that is longer than the new one").unwrap();
    let bytes: Vec<u8> = (0..=255u8).cycle().take(100_000).collect();
    write_file(dest.to_str().unwrap(), &bytes).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), bytes);
    assert!(!dir.join("Book.xlsx.sctmp").exists());
    let missing = dir.join("no-such-folder").join("Book.xlsx");
    assert!(write_file(missing.to_str().unwrap(), b"x").is_err());
    assert!(!dir.join("no-such-folder").exists());
    assert_eq!(std::fs::read(&dest).unwrap(), bytes, "the existing workbook is untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only "this file system cannot flush" errors are tolerated when syncing a saved file.
/// The fallback on a real network mount is not tested.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn full_sync_tolerates_only_unsupported_errors() {
    use std::io::{Error, ErrorKind};
    assert_eq!(full_sync_unsupported(&Error::from_raw_os_error(25)), cfg!(unix));
    assert!(full_sync_unsupported(&Error::from(ErrorKind::Unsupported)));
    assert!(!full_sync_unsupported(&Error::from(ErrorKind::PermissionDenied)));
    assert!(!full_sync_unsupported(&Error::from(ErrorKind::StorageFull)));
    assert!(!full_sync_unsupported(&Error::from_raw_os_error(28)), "ENOSPC on Linux");
    assert!(!full_sync_unsupported(&Error::from_raw_os_error(5)), "EIO");
}

/// Apple's ENOTSUP is 45 (EOPNOTSUPP is 102), and std maps only the latter to
/// `ErrorKind::Unsupported`: F_FULLFSYNC refused with ENOTSUP must still save. On Linux, 45 is
/// EL2NSYNC and stays a failed save. On FreeBSD and other BSDs, 45 is ENOTSUP (the same value as
/// EOPNOTSUPP), so this host's std reports `ErrorKind::Unsupported` and the flush is tolerated
/// even when the `apple` flag is false — which is the real helper's behaviour on those systems.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn full_sync_tolerates_apple_enotsup() {
    use std::io::{Error, ErrorKind};
    let enotsup = Error::from_raw_os_error(45);
    assert!(flush_unsupported_on(&enotsup, true, true), "ENOTSUP on Apple");
    let host_maps_45_unsupported = enotsup.kind() == ErrorKind::Unsupported;
    assert_eq!(flush_unsupported_on(&enotsup, true, false), host_maps_45_unsupported, "45 on other Unix");
    assert_eq!(flush_unsupported_on(&enotsup, false, false), host_maps_45_unsupported, "45 on Windows");
    assert!(flush_unsupported_on(&Error::from_raw_os_error(25), true, true), "ENOTTY on Apple");
    assert!(!flush_unsupported_on(&Error::from_raw_os_error(5), true, true), "EIO on Apple");
    assert!(!flush_unsupported_on(&Error::from_raw_os_error(28), true, true), "ENOSPC on Apple");
}

/// The real helper on an Apple host: a raw ENOTSUP from F_FULLFSYNC is tolerated.
#[cfg(target_vendor = "apple")]
#[test]
fn full_sync_tolerates_raw_enotsup_on_apple() {
    assert!(full_sync_unsupported(&std::io::Error::from_raw_os_error(45)));
}

/// While a script runs (#2178), file reads and writes are refused whatever command or
/// parameter asked for them; nesting and dropping the sandbox restore access.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn script_sandbox_refuses_file_access_until_dropped() {
    let dir = std::env::temp_dir().join(format!("gridcraft-sandbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let existing = dir.join("in.csv");
    std::fs::write(&existing, b"a,b\n").unwrap();
    let (existing, out) = (existing.to_string_lossy().to_string(), dir.join("out.xlsx").to_string_lossy().to_string());
    {
        let _outer = ScriptSandbox::enter();
        {
            let _inner = ScriptSandbox::enter();
            assert!(read_file(&existing).is_err());
        }
        assert!(read_file(&existing).is_err(), "the outer sandbox still holds");
        assert!(write_file(&out, b"leak").is_err());
        assert!(!std::path::Path::new(&out).exists());
    }
    assert_eq!(read_file(&existing).unwrap(), b"a,b\n");
    write_file(&out, b"ok").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The guard's drop lowers the counter of the thread it runs on, so it must not move between threads:
/// naming the trait's method is ambiguous (a compile error) if `ScriptSandbox` is `Send`.
#[test]
fn script_sandbox_is_not_send() {
    trait AmbiguousIfSend<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfSend<()> for T {}
    struct IsSend;
    impl<T: ?Sized + Send> AmbiguousIfSend<IsSend> for T {}
    <ScriptSandbox as AmbiguousIfSend<_>>::check();
}

/// A minimal compound (CFB/OLE2) file — FAT in sector 0, directory in sector 1 — holding a
/// root entry and the given stream names.
fn cfb(streams: &[&str]) -> Vec<u8> {
    let mut b = vec![0u8; 512 * 3];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(0, &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    put(30, &9u16.to_le_bytes());
    put(44, &1u32.to_le_bytes());
    put(48, &1u32.to_le_bytes());
    put(68, &0xFFFF_FFFEu32.to_le_bytes());
    for i in 1..109 {
        put(76 + i * 4, &0xFFFF_FFFFu32.to_le_bytes());
    }
    put(512, &0xFFFF_FFFDu32.to_le_bytes());
    put(516, &0xFFFF_FFFEu32.to_le_bytes());
    for (k, name) in std::iter::once("Root Entry").chain(streams.iter().copied()).enumerate() {
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        put(1024 + k * 128, &units);
        put(1024 + k * 128 + 64, &(units.len() as u16 + 2).to_le_bytes());
    }
    b
}

/// Cut-list rows as a CAD/CAM program exports them: `;`-separated, CRLF, part codes in the last
/// two columns, a part name containing a comma.
const CUT_LIST: &str = "1;511;184;P3_L1_led;2162PE;16;1MM_2162PE;1MM_2162PE;;;1244121406FB;\r\n\
                            1;562.5;510;Komoda, lijevo;2162PE;19;1MM_2162PE;;;;12441214071A;124412140710\r\n";

#[test]
fn csv_save_keeps_the_separator_it_was_opened_with() {
    let (wb, _) = open_bytes("cut list.csv", CUT_LIST.as_bytes()).unwrap();
    assert_eq!(wb.csv_delimiter, Some(b';'));
    assert_eq!(String::from_utf8(save_bytes(&wb, "cut list.csv").unwrap()).unwrap(), CUT_LIST);
    // Save As another .csv name keeps it too; a comma file stays a comma file (quoting only
    // fields that contain the separator in use).
    assert_eq!(String::from_utf8(save_bytes(&wb, "copy.CSV").unwrap()).unwrap(), CUT_LIST);
    let commas = "\"Komoda, lijevo\",b\r\n1,x;y\r\n";
    let (wb, _) = open_bytes("plain.csv", commas.as_bytes()).unwrap();
    assert_eq!(String::from_utf8(save_bytes(&wb, "plain.csv").unwrap()).unwrap(), commas);
    // A tab-separated file named .csv round-trips with tabs.
    let tabs = "a\tb\r\n1\t2\r\n";
    let (wb, _) = open_bytes("tabs.csv", tabs.as_bytes()).unwrap();
    assert_eq!(String::from_utf8(save_bytes(&wb, "tabs.csv").unwrap()).unwrap(), tabs);
}

/// #1446: File › Open honours Excel's `sep=` first line; saved again, the file opens in the same
/// columns. A `.txt` file is read with tabs, so its `sep=` line stays data.
#[test]
fn csv_open_honours_a_sep_line_and_saves_a_file_that_reopens_in_columns() {
    let (wb, _) = open_bytes("parts.csv", b"sep=|\r\nPart|Note\r\n1|a,b\r\n").unwrap();
    let sh = wb.sheet(0).unwrap();
    let text = |a: &str| sh.value(CellRef::parse(a).unwrap()).as_text().map(str::to_string);
    assert_eq!((text("A1"), text("B1"), text("B2")), (Some("Part".into()), Some("Note".into()), Some("a,b".into())));
    let saved = save_bytes(&wb, "parts.csv").unwrap();
    assert_eq!(String::from_utf8(saved.clone()).unwrap(), "Part,Note\r\n1,\"a,b\"\r\n");
    let (again, _) = open_bytes("parts.csv", &saved).unwrap();
    assert_eq!(again.sheet(0).unwrap().value(CellRef::parse("B2").unwrap()).as_text(), Some("a,b"));
    // `sep=;` keeps its semicolons, as a semicolon file does.
    let (semi, _) = open_bytes("semi.csv", b"sep=;\r\na;b\r\n").unwrap();
    assert_eq!(save_bytes(&semi, "semi.csv").unwrap(), b"a;b\r\n");
    let (txt, _) = open_bytes("list.txt", b"sep=|\r\na\tb\r\n").unwrap();
    assert_eq!(txt.sheet(0).unwrap().value(CellRef::new(0, 0)).as_text(), Some("sep=|"));
}

/// A first cell that reads like a `sep=` line needs one of its own only in a CSV. A `.tsv` is read
/// with tabs given, so a `sep=` line there would come back as an extra row above the data.
#[test]
fn csv_save_names_its_delimiter_when_reopening_would_pick_another() {
    let cells = |wb: &Workbook| {
        let sh = wb.sheet(0).unwrap();
        (0..2).map(|c| sh.value(CellRef::new(0, c)).as_text().map(str::to_string)).collect::<Vec<_>>()
    };
    // Read with `;`; saved, `a,b` loses its quotes and the line has one comma and one semicolon,
    // which detection alone would read as comma-separated.
    let (wb, _) = open_bytes("tie.csv", b"sep=;\r\n\"a,b\";x\r\n").unwrap();
    let saved = save_bytes(&wb, "tie.csv").unwrap();
    assert_eq!(saved, b"sep=;\r\na,b;x\r\n");
    assert_eq!(cells(&open_bytes("tie.csv", &saved).unwrap().0), [Some("a,b".into()), Some("x".into())]);
    // `|` is saved as commas; semicolons in the values would make detection pick `;`.
    let (wb, _) = open_bytes("pipe.csv", b"sep=|\r\na;b;c|d;e;f\r\n").unwrap();
    let saved = save_bytes(&wb, "pipe.csv").unwrap();
    assert_eq!(saved, b"sep=,\r\na;b;c,d;e;f\r\n");
    assert_eq!(cells(&open_bytes("pipe.csv", &saved).unwrap().0), [Some("a;b;c".into()), Some("d;e;f".into())]);
}

#[test]
fn tsv_save_writes_no_sep_line_and_reopens_in_place() {
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    sh.set_value(CellRef::new(0, 0), gridcraft_core::Value::text("sep=;"));
    sh.set_value(CellRef::new(1, 0), gridcraft_core::Value::text("x"));
    let saved = save_bytes(&wb, "list.tsv").unwrap();
    assert_eq!(saved, b"sep=;\r\nx\r\n");
    let (again, _) = open_bytes("list.tsv", &saved).unwrap();
    let text = |r: u32| again.sheet(0).unwrap().value(CellRef::new(r, 0)).as_text().map(str::to_string);
    assert_eq!((text(0), text(1)), (Some("sep=;".into()), Some("x".into())));
    // Saved as CSV, the same sheet keeps its protective line, which reading drops again.
    let csv = save_bytes(&wb, "list.csv").unwrap();
    assert_eq!(csv, b"sep=,\r\nsep=;\r\nx\r\n");
    let (again, _) = open_bytes("list.csv", &csv).unwrap();
    assert_eq!(again.sheet(0).unwrap().value(CellRef::new(0, 0)).as_text(), Some("sep=;"));
}

#[test]
fn csv_save_of_a_workbook_not_read_from_csv_uses_commas() {
    let mut wb = Workbook::new();
    if let Some(sh) = wb.sheet_mut(0) {
        sh.set_value(CellRef::new(0, 0), gridcraft_core::Value::text("a"));
        sh.set_value(CellRef::new(0, 1), gridcraft_core::Value::Number(1.0));
    }
    assert_eq!(save_bytes(&wb, "new.csv").unwrap(), b"a,1\r\n");
    // Through .xlsx the CSV origin is gone, as in Excel.
    let (from_csv, _) = open_bytes("cut list.csv", CUT_LIST.as_bytes()).unwrap();
    let (reopened, _) = open_bytes("book.xlsx", &save_bytes(&from_csv, "book.xlsx").unwrap()).unwrap();
    assert_eq!(reopened.csv_delimiter, None);
    assert!(String::from_utf8(save_bytes(&reopened, "again.csv").unwrap()).unwrap().starts_with("1,511,184,"));
    // A .tsv/.txt saved as .csv gets commas; as .tsv it keeps tabs.
    let (tsv, _) = open_bytes("list.txt", b"a\tb\r\n").unwrap();
    assert_eq!(save_bytes(&tsv, "list.csv").unwrap(), b"a,b\r\n");
    assert_eq!(save_bytes(&tsv, "list.tsv").unwrap(), b"a\tb\r\n");
}

#[test]
fn encrypted_workbook_is_reported_not_misread() {
    let file = gridcraft_xlsx::testing::encrypt_workbook(b"package", "pw");
    let msg = open_bytes("secret.xlsx", &file).unwrap_err().to_string();
    assert!(msg.contains(PASSWORD_REQUIRED), "got: {msg}");
    assert!(!msg.contains("zip"), "must not surface the zip error: {msg}");
    // A compound file naming the streams but unreadable is damage: no password is asked for,
    // and none helps.
    let file = cfb(&["EncryptionInfo", "EncryptedPackage"]);
    for password in [None, Some("pw")] {
        let msg = open_bytes_with_password("secret.xlsx", &file, password).unwrap_err().to_string();
        assert!(msg.contains("damaged") && !msg.contains(PASSWORD_REQUIRED), "got: {msg}");
    }
}

#[test]
fn encryption_no_password_opens_is_reported_without_asking_for_one() {
    let info: &[u8] = &[3, 0, 2, 0, 4, 0, 0, 0]; // Standard header flags: RC4, not AES
    let file = gridcraft_xlsx::testing::compound_file(&[("EncryptionInfo", info), ("EncryptedPackage", &[0; 8])]);
    let msg = open_bytes("rc4.xlsx", &file).unwrap_err().to_string();
    assert!(msg.contains("RC4") && !msg.contains(PASSWORD_REQUIRED), "got: {msg}");
    let irm = gridcraft_xlsx::testing::compound_file(&[("EncryptedPackage", &[0; 8])]);
    let msg = open_bytes("irm.xlsx", &irm).unwrap_err().to_string();
    assert!(msg.contains("rights-management") && !msg.contains("damaged"), "got: {msg}");
}

#[test]
fn other_compound_files_are_not_called_encrypted() {
    let err = open_bytes("old.doc", &cfb(&["WordDocument", "\u{5}SummaryInformation"])).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("not an Excel workbook"), "got: {msg}");
    assert!(!msg.contains("password"), "got: {msg}");
}

/// Save As CSV/TSV writes cells as displayed: number formats applied, formula results,
/// whole values in narrow columns (never `#####`), quoting unchanged.
#[test]
fn csv_writes_displayed_text() {
    use gridcraft_core::{CellError, Value};
    use gridcraft_model::{Cell, Formula, LineInfo, NumFmt, StyleId};
    let mut wb = Workbook::new();
    let mut styled = |code: &str| wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new(code));
    let (date, money, pct, frac, text, fixed, thousands) =
        (styled("yyyy-mm-dd"), styled("$#,##0.00"), styled("0.0%"), styled("# ?/?"), styled("@"), styled("0.00"), styled("#,##0"));
    let sh = wb.sheet_mut(0).unwrap();
    let cells = [
        ("A1", Cell { value: Value::Number(46023.0), formula: None, style: date, rich: Default::default(), py: None }),
        ("B1", Cell { value: Value::Number(1234.5), formula: None, style: money, rich: Default::default(), py: None }),
        ("C1", Cell { value: Value::Number(0.125), formula: None, style: pct, rich: Default::default(), py: None }),
        ("D1", Cell { value: Value::Number(1.5), formula: None, style: frac, rich: Default::default(), py: None }),
        ("E1", Cell { value: Value::text("007"), formula: None, style: text, rich: Default::default(), py: None }),
        ("F1", Cell { value: Value::Error(CellError::NA), formula: None, style: money, rich: Default::default(), py: None }),
        ("G1", Cell { value: Value::Bool(true), formula: None, style: StyleId::DEFAULT, rich: Default::default(), py: None }),
        ("A2", Cell { value: Value::Number(46024.0), style: date, ..Cell::formula(Formula::new("A1+1")) }),
        ("B2", Cell { value: Value::Number(12345678.9), formula: None, style: fixed, rich: Default::default(), py: None }),
        ("C2", Cell { value: Value::Number(-0.25), formula: None, style: StyleId::DEFAULT, rich: Default::default(), py: None }),
        ("D2", Cell { value: Value::Number(1234567.0), formula: None, style: thousands, rich: Default::default(), py: None }),
    ];
    for (a, c) in cells {
        sh.set_cell(CellRef::parse(a).unwrap(), c);
    }
    // Column B is far too narrow for its numbers: the grid shows #####, the file must not.
    sh.cols.insert(1, LineInfo { size: Some(1.0), ..Default::default() });
    sh.show_formulas = true;
    let csv = String::from_utf8(save_bytes(&wb, "out.csv").unwrap()).unwrap();
    assert_eq!(csv, "2026-01-01,\"$1,234.50\",12.5%,1 1/2,007,#N/A,TRUE\r\n2026-01-02,12345678.90,-0.25,\"1,234,567\",,,\r\n");
    let tsv = String::from_utf8(save_bytes(&wb, "out.tsv").unwrap()).unwrap();
    assert!(tsv.starts_with("2026-01-01\t$1,234.50\t12.5%\t"), "{tsv}");
}

#[test]
fn delimited_exports_preserve_general_precision_and_explicit_number_formats() {
    use gridcraft_core::Value;
    use gridcraft_model::{Cell, NumFmt, StyleId};
    let mut workbook = Workbook::new();
    let scientific = workbook.styles.derive(StyleId::DEFAULT, |style| style.num_fmt = NumFmt::new("0.00E+00"));
    let sheet = workbook.sheet_mut(0).unwrap();
    sheet.set_cell(CellRef::new(0, 0), Cell { value: Value::Number(124412140710.0), ..Default::default() });
    sheet.set_cell(CellRef::new(0, 1), Cell { value: Value::Number(1.23456789012345), ..Default::default() });
    sheet.set_cell(CellRef::new(0, 2), Cell { value: Value::Number(124412140710.0), style: scientific, ..Default::default() });
    // Every integer below 1e16 that f64 holds (also 2^53 and the even integers above it) keeps
    // every digit; larger numbers keep the shortest digits that read back as the same value,
    // and a number `&` would write with an exponent is written out in full, so reopening the
    // file can't give it a scientific format that then rounds it on the next save.
    let cells = [
        (1234567890123456.0, "1234567890123456"),
        (-9007199254740991.0, "-9007199254740991"),
        (9007199254740992.0, "9007199254740992"),
        (9007199254740994.0, "9007199254740994"),
        (9123456789012346.0, "9123456789012346"),
        (-9999999999999998.0, "-9999999999999998"),
        (12345678901234567.0, "12345678901234568"),
        (1e20, "100000000000000000000"),
        (1e15 - 0.5, "999999999999999.5"),
        (1.0 / 3.0 * 1e-6, "0.000000333333333333333"),
        (1.23456789012346e-10, "0.000000000123456789012346"),
    ];
    for (col, (n, _)) in cells.iter().enumerate() {
        sheet.set_cell(CellRef::new(0, col as u32 + 3), Cell { value: Value::Number(*n), ..Default::default() });
    }
    for (path, separator) in [("data.csv", ","), ("data.tsv", "\t")] {
        let output = String::from_utf8(save_bytes(&workbook, path).unwrap()).unwrap();
        let tail: Vec<&str> = cells.iter().map(|(_, text)| *text).collect();
        assert_eq!(output, format!("124412140710{s}1.23456789012345{s}1.24E+11{s}{}\r\n", tail.join(separator), s = separator));
        // Reopening the file and saving it again changes nothing.
        let (reopened, _) = open_bytes(path, output.as_bytes()).unwrap();
        assert_eq!(String::from_utf8(save_bytes(&reopened, path).unwrap()).unwrap(), output);
    }
}

/// A number shown as General is written as `&` converts it (15 significant digits), whatever
/// colour, sections or literals the format adds, and in a Text cell. Excel writes the cell
/// display (`1.24412E+11`, `0.333333333`); GridCraft keeps the digits so part codes survive
/// (integers below 1e16 keep all their digits, and nothing gets an exponent; see the test above).
#[test]
fn delimited_exports_write_general_numbers_as_text_converts_them() {
    use gridcraft_core::Value;
    use gridcraft_model::{Cell, NumFmt, StyleId};
    let mut wb = Workbook::new();
    let mut styled = |code: &str| wb.styles.derive(StyleId::DEFAULT, |s| s.num_fmt = NumFmt::new(code));
    let (blue, signed, red, text, unit) =
        (styled("[Blue]General"), styled("General;-General"), styled("General;[Red]-General"), styled("@"), styled("General\" mm\""));
    let code = 124412140710.0;
    let sh = wb.sheet_mut(0).unwrap();
    let cells = [
        (Value::Number(1.0 / 3.0), StyleId::DEFAULT),
        (Value::Number(0.1 + 0.2), StyleId::DEFAULT),
        (Value::Number(1e20), StyleId::DEFAULT),
        (Value::Number(code), blue),
        (Value::Number(9007199254740994.0), blue),
        (Value::Number(-1.0 / 3.0), blue),
        (Value::Number(-code), signed),
        (Value::Number(-code), red),
        (Value::Number(code), text),
        (Value::Number(code), unit),
    ];
    for (col, (value, style)) in cells.into_iter().enumerate() {
        sh.set_cell(CellRef::new(0, col as u32), Cell { value, formula: None, py: None, style, rich: Default::default() });
    }
    for (path, sep) in [("out.csv", ","), ("out.txt", "\t")] {
        let output = String::from_utf8(save_bytes(&wb, path).unwrap()).unwrap();
        let expected = [
            "0.333333333333333",
            "0.3",
            "100000000000000000000",
            "124412140710",
            "9007199254740994",
            "-0.333333333333333",
            "-124412140710",
            "-124412140710",
            "124412140710",
            "124412140710 mm",
        ];
        assert_eq!(output, format!("{}\r\n", expected.join(sep)));
    }
}

#[test]
fn template_extension_saves_template_content_type() {
    let bytes = save_bytes(&Workbook::new(), "Budget.xltx").unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut types = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("[Content_Types].xml").unwrap(), &mut types).unwrap();
    assert!(
        types.contains(r#"PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml""#),
        "{types}"
    );
}

/// Where `part`'s entry starts in the central directory of `package`.
fn central_entry(package: &[u8], part: &str) -> usize {
    let mut at = 0;
    while let Some(i) = package.get(at..).and_then(|rest| rest.windows(4).position(|w| w == b"PK\x01\x02")) {
        let entry = at + i;
        let len = u16::from_le_bytes([package[entry + 28], package[entry + 29]]) as usize;
        if &package[entry + 46..entry + 46 + len] == part.as_bytes() {
            return entry;
        }
        at = entry + 46;
    }
    panic!("{part} is not in the package");
}

/// `package` with `part` declaring `size` unpacked bytes: the reader refuses the part on the
/// declared size, so no real 512 MB part has to be built.
fn declaring(mut package: Vec<u8>, part: &str, size: u32) -> Vec<u8> {
    let at = central_entry(&package, part);
    package[at + 24..at + 28].copy_from_slice(&size.to_le_bytes());
    package
}

#[test]
fn a_part_over_the_size_limit_says_how_to_get_the_data_in() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().set_value(CellRef::new(0, 0), gridcraft_core::Value::text("big"));
    let package = save_bytes(&wb, "big.xlsx").unwrap();
    // The size reported in storytold/gridcraft#1242.
    let msg = open_bytes("big.xlsx", &declaring(package.clone(), "xl/worksheets/sheet1.xml", 540_278_731)).unwrap_err().to_string();
    assert!(msg.starts_with("We can't open 'big.xlsx': "), "{msg}");
    assert!(msg.contains("xl/worksheets/sheet1.xml") && msg.contains("515 MB") && msg.contains("512 MB"), "{msg}");
    assert!(msg.contains("several sheets") && msg.contains("CSV"), "{msg}");
    assert!(!msg.contains("bytes"), "{msg}");
    // Splitting sheets doesn't shrink the shared strings, which every sheet uses: only CSV helps.
    let msg = open_bytes("big.xlsx", &declaring(package.clone(), "xl/sharedStrings.xml", 540_278_731)).unwrap_err().to_string();
    assert!(msg.contains("xl/sharedStrings.xml") && msg.contains("515 MB") && msg.contains("CSV"), "{msg}");
    assert!(!msg.contains("several sheets"), "{msg}");
    // Just over the limit never reads as a size equal to it.
    let msg = open_bytes("big.xlsx", &declaring(package, "xl/worksheets/sheet1.xml", 512 * 1024 * 1024 + 1)).unwrap_err().to_string();
    assert!(msg.contains("more than 512 MB"), "{msg}");
    // A package that fails for another reason keeps its own error, oversized part or not.
    let mut broken = declaring(save_bytes(&wb, "big.xlsx").unwrap(), "xl/worksheets/sheet1.xml", 540_278_731);
    let at = central_entry(&broken, "xl/workbook.xml");
    broken[at + 46 + "xl/workbook.xml".len() - 1] = b'x';
    let msg = open_bytes("big.xlsx", &broken).unwrap_err().to_string();
    assert!(msg.starts_with("We can't open 'big.xlsx': ") && !msg.contains("unpacks"), "{msg}");
}

#[test]
fn content_wins_over_a_mismatched_extension() {
    let mut wb = Workbook::new();
    wb.sheet_mut(0).unwrap().set_value(CellRef::new(0, 0), gridcraft_core::Value::Number(7.0));
    let package = save_bytes(&wb, "book.xlsx").unwrap();
    for name in ["book.xlsx", "book.ods", "book.xlsb", "book.csv"] {
        let (opened, _) = open_bytes(name, &package).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(opened.sheet(0).unwrap().value(CellRef::new(0, 0)), gridcraft_core::Value::Number(7.0), "{name}");
    }
    for name in ["data.xlsx", "data.csv"] {
        let (opened, _) = open_bytes(name, b"a,b\n1,2\n").unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(opened.sheet(0).unwrap().value(CellRef::new(0, 1)), gridcraft_core::Value::text("b"), "{name}");
    }
}

/// #2871: opening an XLSX reads Google Sheets' `IFERROR(__xludf.DUMMYFUNCTION("…"),cached)`
/// wrapper as the formula inside when GridCraft calculates every function it calls (including
/// the evaluator's own, such as ROW), and keeps the wrapper, and so the cached value, for a
/// Google-only function.
#[test]
fn opening_google_sheets_export_unwraps_only_formulas_gridcraft_calculates() {
    use gridcraft_core::{CellRef, Value};
    let mut wb = Workbook::new();
    let sh = std::sync::Arc::make_mut(&mut wb.sheets[0]);
    let wrapped = [
        ("A1", "IFERROR(__xludf.DUMMYFUNCTION(\"SUM(ROW(B1:B3))\"),6)", Value::Number(6.0)),
        ("A2", "IFERROR(__xludf.DUMMYFUNCTION(\"GOOGLETRANSLATE(\"\"hi\"\",\"\"en\"\",\"\"fr\"\")\"),\"salut\")", Value::text("salut")),
    ];
    for (at, text, value) in &wrapped {
        let cell = gridcraft_model::Cell {
            value: value.clone(),
            formula: Some(std::sync::Arc::new(gridcraft_model::Formula::new(text))),
            ..Default::default()
        };
        sh.cells.set(CellRef::parse(at).unwrap(), cell);
    }
    let bytes = gridcraft_xlsx::write_xlsx(&wb).unwrap();
    let (opened, _) = open_bytes("google.xlsx", &bytes).unwrap();
    let text = |at: &str| opened.sheets[0].cells.get(CellRef::parse(at).unwrap()).and_then(|c| c.formula.as_ref()).map(|f| f.text().into_owned());
    assert_eq!(text("A1").as_deref(), Some("SUM(ROW(B1:B3))"));
    assert_eq!(text("A2").as_deref(), Some("IFERROR(__XLUDF.DUMMYFUNCTION(\"GOOGLETRANSLATE(\"\"hi\"\",\"\"en\"\",\"\"fr\"\")\"),\"salut\")"));
    assert_eq!(opened.sheets[0].cells.get(CellRef::parse("A2").unwrap()).map(|c| c.value.clone()), Some(Value::text("salut")));
}

#[test]
fn a_web_page_saved_as_xls_opens_its_table() {
    // #3166: a web app's "Export to Excel" is an HTML table saved as .xls; it opened as lines of
    // markup. Excel opens the table: values read as typed, <th> bold and centred, <x:Name> names
    // the sheet.
    let page = "\u{feff}<html xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><head><meta charset=\"UTF-8\">\
        <!--[if gte mso 9]><xml><x:ExcelWorksheets><x:ExcelWorksheet><x:Name>Orders</x:Name></x:ExcelWorksheet></x:ExcelWorksheets></xml><![endif]-->\
        </head><body><table><thead><tr><th>Item</th><th>Qty</th><th>Code</th></tr></thead><tbody>\
        <tr><td>Kiwi &amp;\n Lime</td><td>12</td><td>007</td></tr><tr><td>Plum</td><td x:num=\"4.5\">4,50</td><td>042</td></tr>\
        </tbody></table></body></html>";
    let (wb, warnings) = open_bytes("orders.xls", page.as_bytes()).unwrap();
    assert!(warnings.first().is_some_and(|w| w.contains("is a web page (HTML)")), "{warnings:?}");
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.name, "Orders");
    let v = |a: &str| sh.value(CellRef::parse(a).unwrap());
    assert_eq!(v("A1"), gridcraft_core::Value::text("Item"));
    assert_eq!(v("A2"), gridcraft_core::Value::text("Kiwi & Lime"));
    assert_eq!(v("B2"), gridcraft_core::Value::number(12.0));
    assert_eq!(v("C2"), gridcraft_core::Value::number(7.0), "read like typed input, as Excel does");
    assert_eq!(v("B3"), gridcraft_core::Value::number(4.5), "the number the page recorded");
    let style = |a: &str| wb.styles.get(sh.style_id(CellRef::parse(a).unwrap())).clone();
    assert!(style("A1").font.bold && style("A1").align.h == gridcraft_model::HAlign::Center);
    assert!(!style("A2").font.bold);
    // Opened as text, codes keep their zeros; a page named .html gets no warning.
    let (wb, warnings) = open_bytes_with("orders.html", page.as_bytes(), None, true).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(wb.sheet(0).unwrap().value(CellRef::parse("C2").unwrap()), gridcraft_core::Value::text("007"));
    // Plain text that merely starts with a tag-like word is still read as CSV.
    let (wb, _) = open_bytes("notes.csv", b"<b>,1\nx,2\n").unwrap();
    assert_eq!(wb.sheet(0).unwrap().value(CellRef::parse("B2").unwrap()), gridcraft_core::Value::number(2.0));
}

#[test]
fn a_web_page_table_keeps_its_characters_text_and_header_formats() {
    // A page saved in Windows-1252 keeps its accented letters (it read as replacement characters).
    let mut page = b"<html><body><table><tr><th>Caf".to_vec();
    page.push(0xE9);
    page.extend_from_slice(b"</th><th>2024-01-15</th></tr><tr><td>Plum</td><td x:num=\"4.5\">4,50</td></tr></table></body></html>");
    let (wb, _) = open_bytes("menu.xls", &page).unwrap();
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.value(CellRef::parse("A1").unwrap()), gridcraft_core::Value::text("Café"));
    // A date in a header cell stays a date, bold and centred (its format was replaced).
    let b1 = wb.styles.get(sh.style_id(CellRef::parse("B1").unwrap()));
    assert!(matches!(sh.value(CellRef::parse("B1").unwrap()), gridcraft_core::Value::Number(_)));
    assert!(b1.font.bold && b1.align.h == gridcraft_model::HAlign::Center);
    assert_ne!(b1.num_fmt.as_str(), "General", "the date keeps its date format");
    assert_eq!(sh.value(CellRef::parse("B2").unwrap()), gridcraft_core::Value::number(4.5));
    // Opened as text, a cell keeps the text it shows, not the number the page recorded for it.
    let (wb, _) = open_bytes_with("menu.xls", &page, None, true).unwrap();
    assert_eq!(wb.sheet(0).unwrap().value(CellRef::parse("B2").unwrap()), gridcraft_core::Value::text("4,50"));
}

#[test]
fn a_web_page_table_opens_after_a_leading_comment_and_keeps_nonbreaking_spaces() {
    // An exporter's comment before <html> still makes a web page; `&nbsp;` stays a non-breaking
    // space, as Excel keeps it, while ordinary whitespace collapses.
    let page = "<!-- exported by a web app -->\n<html><body><table><tr><td>New&nbsp;&nbsp;York</td><td>a \n b</td></tr></table></body></html>";
    let (wb, warnings) = open_bytes("cities.xls", page.as_bytes()).unwrap();
    assert!(warnings.first().is_some_and(|w| w.contains("is a web page (HTML)")), "{warnings:?}");
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.value(CellRef::parse("A1").unwrap()), gridcraft_core::Value::text("New\u{a0}\u{a0}York"));
    assert_eq!(sh.value(CellRef::parse("B1").unwrap()), gridcraft_core::Value::text("a b"));
}

/// A small SYLK file written the way spreadsheets export one: a header, number formats, column
/// widths, cells that carry on from the last row or column, formulas in R1C1 and a shared formula.
const SYLK: &str = "ID;PTEST;N;E\r\nP;PGeneral\r\nP;P0.00\r\nP;Pyyyy\\-mm\\-dd\r\nF;W1 1 18\r\nF;W2 3 9\r\nB;Y5;X7\r\n\
C;Y1;X1;K\"Item\"\r\nC;X2;K\"Qty\"\r\nC;X4;K\"Total\"\r\n\
C;Y2;X1;K\"Bolts;; small\"\r\nC;X2;K12\r\nF;P1;F$2G;X3\r\nC;X3;K0.35\r\nC;X4;K4.2;ERC[-2]*RC[-1]\r\n\
C;X5;K52;ER2C2+R[1]C[-3]\r\nC;X6;KTRUE\r\nC;X7;K8.4;ERC[-3]*2\r\n\
C;Y3;X1;K\"Nuts \"\"hex\"\"\"\r\nC;X2;K40\r\nC;X3;K0.12\r\nC;X4;K4.8;ERC[-2]*RC[-1]\r\nC;X5;K\"big\";EIF(R4C4>5,\"big\",\"small\")\r\nC;X7;K9.6;S;R2;C7\r\n\
C;Y4;X1;K\"Sum\"\r\nC;X4;K9;ESUM(R[-2]C:R[-1]C)\r\nC;X5;K#DIV/0!;E1/0\r\nC;X7;K18;ESUM(C4)\r\n\
F;P2;FG0G;Y5;X2\r\nC;Y5;X2;K45000\r\nC;X3;K\"R2C3\";E\"R2C3\"\r\nE\r\n";

/// SYLK names a cell's format by its code only; the en-US short date is the built-in short date,
/// which follows the region on screen. Another date code stays literal.
#[test]
fn a_sylk_short_date_is_the_built_in_short_date() {
    let slk = "ID;PTEST;N;E\r\nP;PGeneral\r\nP;Pm/d/yyyy\r\nP;Pyyyy\\-mm\\-dd\r\n\
F;P1;FG0G;Y1;X1\r\nC;Y1;X1;K36932\r\nF;P2;FG0G;Y1;X2\r\nC;Y1;X2;K36932\r\nE\r\n";
    let (wb, _) = open_bytes("dates.slk", slk.as_bytes()).unwrap();
    let sh = wb.sheet(0).unwrap();
    let fmt = |c: u32| wb.styles.get(sh.style_id(CellRef::new(0, c))).num_fmt.clone();
    assert_eq!(fmt(0).builtin_id(), Some(14));
    assert_eq!(fmt(1).builtin_id(), None);
    assert_eq!(fmt(1).as_str(), "yyyy\\-mm\\-dd");
}

#[test]
fn sylk_files_open_with_values_formulas_formats_and_widths() {
    let (wb, warnings) = open_bytes("Parts list.slk", SYLK.as_bytes()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.name, "Parts list", "the sheet is named after the file");
    let at = |a: &str| CellRef::parse(a).unwrap();
    let formula = |a: &str| sh.cell(at(a)).and_then(|c| c.formula.as_ref()).map(|f| f.text().into_owned());
    let text = |s: &str| gridcraft_core::Value::Text(s.into());
    assert_eq!(sh.value(at("A1")), text("Item"));
    assert_eq!(sh.value(at("A2")), text("Bolts; small"), ";; is a semicolon");
    assert_eq!(sh.value(at("A3")), text("Nuts \"\"hex\"\""), "text is kept between the outer quotes as written");
    assert_eq!(sh.value(at("B2")), gridcraft_core::Value::Number(12.0));
    assert_eq!(sh.value(at("F2")), gridcraft_core::Value::Bool(true));
    assert_eq!(sh.value(at("E4")), gridcraft_core::Value::Error(gridcraft_core::CellError::Div0));
    assert_eq!(sh.value(at("D4")), gridcraft_core::Value::Number(9.0), "a formula keeps the value the file cached");
    assert_eq!(formula("D2").as_deref(), Some("B2*C2"));
    assert_eq!(formula("E2").as_deref(), Some("$B$2+B3"));
    assert_eq!(formula("E3").as_deref(), Some("IF($D$4>5,\"big\",\"small\")"));
    assert_eq!(formula("D4").as_deref(), Some("SUM(D2:D3)"));
    assert_eq!(formula("G3").as_deref(), Some("D3*2"), "a shared formula is the other cell's, moved");
    assert_eq!(formula("G4").as_deref(), Some("SUM($D:$D)"), "C4 alone is the whole column");
    assert_eq!(formula("C5").as_deref(), Some("\"R2C3\""), "text in quotes isn't a reference");
    // `F;P1;X3` formats the cell on the current row only.
    let fmt = |a: &str| wb.styles.get(sh.style_id(at(a))).num_fmt.as_str().to_owned();
    assert_eq!(fmt("C2"), "0.00");
    assert_eq!(fmt("C3"), "General");
    assert_eq!(fmt("B5"), "yyyy\\-mm\\-dd");
    // Widths are in characters, like the Column Width dialog's.
    let chars = |c: u32| gridcraft_model::points_to_chars(f64::from(sh.col_width(c)));
    assert_eq!((chars(0), chars(1), chars(2)), (18.0, 9.0, 9.0));
    assert_eq!(sh.cols.get(&3).and_then(|i| i.size), None, "column D keeps the default width");
}

#[test]
fn sylk_r1c1_formulas_become_a1() {
    let b2 = CellRef::parse("B2").unwrap();
    for (r1c1, a1) in [
        ("RC", "B2"),
        ("R[1]C[-1]", "A3"),
        ("R1C1:R2C2", "$A$1:$B$2"),
        ("R3", "$3:$3"),
        ("R1:R[2]", "$1:4"),
        ("C[1]", "C:C"),
        ("SUM(C3:C4)", "SUM($C:$D)"),
        ("ROUND(RC[1],2)+RATE(1,2,3)", "ROUND(C2,2)+RATE(1,2,3)"),
        ("'R1C1 sheet'!R1C1", "'R1C1 sheet'!$A$1"),
        ("Sheet2!RC", "Sheet2!B2"),
        ("R2D2+rc", "R2D2+B2"),
        ("R[-5]C", "#REF!"),
        ("\"RC\"&R1C1", "\"RC\"&$A$1"),
    ] {
        assert_eq!(craft_csv::sylk::r1c1_formula_to_a1(r1c1, (b2.row, b2.col)), a1, "{r1c1}");
    }
}

#[test]
fn sylk_rejects_other_files_and_survives_damage() {
    assert!(open_bytes("not.slk", b"A,B\n1,2\n").is_err(), "a SYLK file starts with ID");
    // Positions off the sheet, broken numbers, a missing end and a format past the list.
    let (wb, warnings) =
        open_bytes("damaged.slk", b"ID;P\nC;Y0;X1;K1\nC;Y2;X99999;K2\nC;Y3;X1;K1e999\nF;P7;Y3;X1\nF;W5 2 9\nC;Y4;X1;K5;E(((\n").unwrap();
    let sh = wb.sheet(0).unwrap();
    assert_eq!(sh.cells.iter().count(), 2, "{:?}", sh.cells.iter().collect::<Vec<_>>());
    assert_eq!(sh.value(CellRef::parse("A3").unwrap()), gridcraft_core::Value::Text("1e999".into()));
    assert_eq!(warnings.len(), 1, "skipped records are reported: {warnings:?}");
}

#[test]
fn sylk_survives_huge_relative_offsets_and_width_floods() {
    // Relative offsets at the edge of i64 fall off the sheet instead of overflowing.
    let text = b"ID;P\nC;Y1;X1;K0;ER[9223372036854775807]C\nC;Y2;X1;K0;ER[-9223372036854775808]C[-9223372036854775808]\nE\n";
    assert!(open_bytes("offsets.slk", text).is_ok());
    // Width records over every column, many times over: the import keeps a bounded number.
    let mut flood = b"ID;P\n".to_vec();
    for _ in 0..5000 {
        flood.extend_from_slice(b"F;W1 16384 12\n");
    }
    flood.extend_from_slice(b"C;Y1;X1;K1\nE\n");
    let (wb, _) = open_bytes("widths.slk", &flood).unwrap();
    assert_eq!(wb.sheet(0).unwrap().value(CellRef::parse("A1").unwrap()), gridcraft_core::Value::Number(1.0));
}

/// A FIFO with no writer would block an open forever: it is refused before it is opened.
#[cfg(unix)]
#[test]
fn reading_a_fifo_is_refused_without_blocking() {
    let dir = std::env::temp_dir().join(format!("gridcraft-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("pipe.xlsx");
    if !std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success()) {
        let _ = std::fs::remove_dir_all(&dir);
        return; // no mkfifo here
    }
    let err = read_file(fifo.to_str().unwrap()).unwrap_err().to_string();
    assert!(err.contains("only regular files"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Merges far from what is copied or exported, in a hostile number, are indexed once instead of
/// being scanned for every cell; a merge running past the table is clipped to it.
#[test]
fn html_merge_lookups_and_spans_stay_bounded() {
    let mut wb = book_with_picture("A1", (0, 0));
    let sh = wb.sheet_mut(0).unwrap();
    for i in 0..200_000u32 {
        sh.merges.push(RangeRef::new(CellRef::new(500_000 + i * 2, 5), CellRef::new(500_000 + i * 2, 6)));
    }
    sh.merges.push(RangeRef::new(CellRef::new(0, 0), CellRef::new(gridcraft_core::MAX_ROWS - 1, 1)));
    sh.set_value(CellRef::new(2, 1), gridcraft_core::Value::Number(2.0));
    let html = copied(&wb, "A1:C50");
    assert!(html.contains("rowspan=\"50\" colspan=\"2\""), "{html}");
    let page = to_html(&wb, 0).unwrap();
    // The table is A1:B3 (the used range): the whole-height merge spans its three rows only.
    assert!(page.contains("rowspan=\"3\" colspan=\"2\""), "{page}");
    // Merges stacked over one another past a few per cell are refused, not walked.
    let sh = wb.sheet_mut(0).unwrap();
    sh.merges = vec![RangeRef::new(CellRef::new(0, 0), CellRef::new(2, 1)); 100];
    assert!(to_html(&wb, 0).is_err());
    assert!(range_html(&wb, 0, RangeRef::parse("A1:B3").unwrap(), "").is_none());
}

/// Thousands of pictures over thousands of custom rows: each is placed through a row index.
#[test]
fn html_export_places_many_pictures_over_many_custom_rows() {
    let mut wb = book_with_picture("A1", (0, 0));
    let sh = wb.sheet_mut(0).unwrap();
    for row in 0..50_000 {
        sh.rows.insert(row, gridcraft_model::LineInfo { size: Some(30.0), ..Default::default() });
    }
    let image = sh.images[0].clone();
    for i in 0..5_000u32 {
        let mut im = image.clone();
        im.anchor.cell = CellRef::new(40_000 + i, 0);
        sh.images.push(im);
    }
    let page = to_html(&wb, 0).unwrap();
    assert!(page.contains(&format!("top:{}px", 30 * 44_999)), "last picture placed by the index");
}

/// One long text shown by many cells: the page fails at its byte limit instead of growing on.
#[test]
fn html_export_refuses_a_page_past_its_byte_limit() {
    let mut wb = Workbook::new();
    let sh = wb.sheet_mut(0).unwrap();
    let text = gridcraft_core::Value::text("x".repeat(32_000));
    for row in 0..10_000 {
        sh.set_value(CellRef::new(row, 0), text.clone());
    }
    let err = to_html(&wb, 0).unwrap_err();
    assert!(err.to_string().contains("MiB"), "{err}");
}

#[test]
fn escaping_stops_at_the_room_left() {
    assert_eq!(esc_within("a&b<c>\"d", 100).as_deref(), Some(esc("a&b<c>\"d").as_str()));
    assert_eq!(esc_within("&&&", 14), None, "three `&amp;` are 15 bytes");
    assert_eq!(esc_within("&&&", 15).as_deref(), Some("&amp;&amp;&amp;"));
}

#[test]
fn the_merge_index_holds_a_bounded_number_of_cells() {
    let mut sh = Sheet::new("S");
    let rect = RangeRef::new(CellRef::new(0, 0), CellRef::new(1_100_000, 0));
    sh.merges.push(RangeRef::new(CellRef::new(0, 0), CellRef::new(999_999, 0)));
    assert_eq!(merge_index(&sh, rect).map(|m| m.len()), Some(1_000_000));
    sh.merges = vec![RangeRef::new(CellRef::new(0, 0), CellRef::new(1_000_000, 0))];
    assert!(merge_index(&sh, rect).is_none());
}

/// A Mac sheet with the given column widths in points and wrapped Calibri 11 text per row.
fn mac_wrapped_rows(cols_pt: &[f32], rows: &[(u32, u32, &str)]) -> Workbook {
    use gridcraft_model::{Geometry, LineInfo, StyleId};
    let mut wb = Workbook::new();
    let wrap = wb.styles.derive(StyleId::DEFAULT, |s| s.align.wrap = true);
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = Geometry::Mac { digit_pt: 6 };
    for (c, &pt) in cols_pt.iter().enumerate() {
        sh.cols.insert(c as u32, LineInfo { size: Some(pt * (4.0 / 3.0)), ..Default::default() });
    }
    for &(r, c, text) in rows {
        sh.set_value(CellRef::new(r, c), gridcraft_core::Value::text(text));
        sh.set_style(CellRef::new(r, c), wrap);
    }
    fit_imported_rows(&mut wb);
    wb
}

#[test]
fn mac_wrap_breaks_where_whole_point_calibri_advances_do() {
    // Excel for Mac 16.115.2, object-model measurement: wrapped Calibri 11 rows read 16 pt for one
    // line and 32 pt for two. Latin-1 letters take their measured advances, not a full em.
    let wb = mac_wrapped_rows(
        &[176.0, 96.0],
        &[
            (0, 0, "Auditing Principles and Procedures"),
            (1, 0, "Introduction to Financial Accounting"),
            (2, 1, "Hjällnäs Nolgård"),
            (3, 1, "Hedvig El Stockholm"),
            (4, 1, "Sålanda Skepplanda"),
        ],
    );
    let sh = wb.sheet(0).unwrap();
    assert_eq!((0..5).map(|r| (sh.row_height(r) * 0.75).round()).collect::<Vec<_>>(), [16., 32., 16., 32., 16.]);
}

#[test]
fn mac_wrap_of_unmeasured_fonts_keeps_the_estimate() {
    // A face outside the advance tables wraps by the average-glyph estimate, as before: the same
    // text in Calibri fits on one line, in Arial Narrow the estimate folds it.
    use gridcraft_model::{Geometry, LineInfo, StyleId};
    let mut wb = Workbook::new();
    let narrow = wb.styles.derive(StyleId::DEFAULT, |s| {
        s.align.wrap = true;
        s.font.name = "Arial Narrow".into();
    });
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = Geometry::Mac { digit_pt: 6 };
    sh.cols.insert(0, LineInfo { size: Some(176.0 * (4.0 / 3.0)), ..Default::default() });
    sh.set_value(CellRef::new(0, 0), gridcraft_core::Value::text("Auditing Principles and Procedures"));
    sh.set_style(CellRef::new(0, 0), narrow);
    fit_imported_rows(&mut wb);
    assert_eq!((wb.sheet(0).unwrap().row_height(0) * 0.75).round(), 32.);
}

#[test]
fn mac_one_row_merges_fit_their_anchor_and_covered_fonts() {
    // Excel for Mac 16.115.2, object-model measurement: a one-row merge with Arial 14 text reads
    // 18 pt; one with a Calibri 16 anchor and Calibri 18 covered blanks reads 24 pt. The synthetic
    // fixture uses wrapping on the first merge and checks that a two-row merge stays out of the fit.
    use gridcraft_model::{Geometry, StyleId};
    let mut wb = Workbook::new();
    let arial = wb.styles.derive(StyleId::DEFAULT, |s| {
        s.font.name = "Arial".into();
        s.font.size = 14.0;
        s.align.wrap = true;
    });
    let c16 = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 16.0);
    let c18 = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 18.0);
    let c36 = wb.styles.derive(StyleId::DEFAULT, |s| s.font.size = 36.0);
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = Geometry::Mac { digit_pt: 6 };
    sh.set_value(CellRef::new(0, 1), gridcraft_core::Value::text("Retainers and Identified Needs, a title far wider than the merge"));
    for c in 1..=3 {
        sh.set_style(CellRef::new(0, c), arial);
    }
    sh.merges.push(RangeRef::parse("B1:D1").unwrap());
    sh.set_value(CellRef::new(1, 0), gridcraft_core::Value::text("Additional General Education"));
    sh.set_style(CellRef::new(1, 0), c16);
    for c in 1..=7 {
        sh.set_style(CellRef::new(1, c), c18);
    }
    sh.merges.push(RangeRef::parse("A2:H2").unwrap());
    sh.set_value(CellRef::new(3, 0), gridcraft_core::Value::text("Two rows"));
    sh.set_style(CellRef::new(3, 0), c36);
    sh.merges.push(RangeRef::parse("A4:A5").unwrap());
    fit_imported_rows(&mut wb);
    let sh = wb.sheet(0).unwrap();
    assert_eq!([0, 1, 3, 4].map(|r| (sh.row_height(r) * 0.75).round()), [18., 24., 15., 15.]);
}

#[test]
fn mac_fit_floor_is_the_column_style_font() {
    // Excel for Mac 16.115.2, object-model measurement: with every cell and the `<col>` range that
    // reaches the last column in Arial 8 (11 pt), a row with a thick bottom edge reads 12 pt and a
    // plain row 11 pt, below the Normal font's 15 pt.
    use gridcraft_model::{Geometry, LineInfo, StyleId};
    let mut wb = Workbook::new();
    let small = wb.styles.derive(StyleId::DEFAULT, |s| {
        s.font.name = "Arial".into();
        s.font.size = 8.0;
    });
    let sh = wb.sheet_mut(0).unwrap();
    sh.geometry = Geometry::Mac { digit_pt: 6 };
    for c in 13..gridcraft_core::MAX_COLS {
        sh.cols.insert(c, LineInfo { style: Some(small), ..Default::default() });
    }
    sh.set_style(CellRef::new(0, 1), small);
    sh.set_style(CellRef::new(1, 1), small);
    sh.rows.insert(1, LineInfo { thick_edges: (false, true), ..Default::default() });
    fit_imported_rows(&mut wb);
    let sh = wb.sheet(0).unwrap();
    assert_eq!([0, 1].map(|r| (sh.row_height(r) * 0.75).round()), [11., 12.]);
}

#[test]
fn json_without_sheets_keeps_its_text_defaults() -> std::result::Result<(), Box<dyn std::error::Error>> {
    // Saved and opened as GridCraft JSON, with the sheet list emptied in between: the reset to a
    // new workbook carries the text defaults across with the macros.
    let mut saved = Workbook::new();
    saved.text_defaults.asian = gridcraft_model::ScriptDefault {
        language: Some("ja".into()),
        country: Some("JP".into()),
        font: Some("Noto Sans CJK JP".into()),
        ..Default::default()
    };
    saved.macros.push(gridcraft_model::Macro { name: "Totals".into(), ..Default::default() });
    let mut v: serde_json::Value = serde_json::from_slice(&save_bytes(&saved, "book.json")?)?;
    v["sheets"] = serde_json::json!([]);
    let (wb, warnings) = open_bytes("book.json", v.to_string().as_bytes())?;
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!wb.sheets.is_empty(), "a workbook without sheets opens as a new one");
    assert_eq!(wb.text_defaults, saved.text_defaults);
    assert_eq!(wb.macros, saved.macros);
    Ok(())
}
