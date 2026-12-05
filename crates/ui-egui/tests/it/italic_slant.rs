//! Italic text in a font set with no italic face (the web build has none) is drawn oblique, at the
//! width of the upright face it is drawn in, the way imitated bold is drawn twice (GEOAPP-1789).
//! The pinned harness fonts have no italic faces either.

use egui::Shape;
use egui::epaint::text::Galley;
use gridcraft_engine::Session;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, gridcraft_ui_egui::SheetApp>;

fn harness() -> Harness {
    let mut s = Session::new();
    s.new_workbook();
    for (cell, text) in [("A1", "Upright"), ("A2", "Slanted"), ("A3", "Both"), ("A4", "Slanted")] {
        s.execute("cell.set", json!({"cell": cell, "input": text})).unwrap();
    }
    s.execute("home.italic", json!({"range": "A2:A3", "on": true})).unwrap();
    s.execute("home.bold", json!({"range": "A3", "on": true})).unwrap();
    s.execute("insert.wordArt", json!({"style": "Orchid", "text": "Oblique art", "at": "D8"})).unwrap();
    s.execute("selection.set", json!({"range": "H20"})).unwrap();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut gridcraft_ui_egui::SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(s),
    );
    h.run_steps(4);
    h
}

/// Every painted galley whose text is `text`.
fn galleys<'a>(h: &'a Harness, text: &str) -> Vec<&'a Galley> {
    let out: Vec<&Galley> = h
        .output()
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.job.text == text => Some(&*t.galley),
            _ => None,
        })
        .collect();
    assert!(!out.is_empty(), "{text:?} is painted");
    out
}

/// Whether any glyph quad of `g` leans right: its top edge starts right of its bottom edge.
fn slanted(g: &Galley) -> bool {
    g.rows.iter().any(|row| {
        let v = &row.visuals.mesh.vertices;
        row.glyphs.iter().filter(|glyph| !glyph.uv_rect.is_nothing()).any(|glyph| {
            let i = glyph.first_vertex as usize;
            v.get(i).zip(v.get(i + 2)).is_some_and(|(top_left, bottom_left)| top_left.pos.x - bottom_left.pos.x > 0.5)
        })
    })
}

#[test]
fn italic_without_an_italic_face_is_drawn_oblique_at_the_upright_width() {
    let h = harness();
    assert!(galleys(&h, "Upright").iter().all(|g| !slanted(g)), "plain text stays upright");
    assert!(galleys(&h, "Both").iter().all(|g| slanted(g)), "bold italic is slanted (and thickened)");
    let (italic, upright): (Vec<&Galley>, Vec<&Galley>) = galleys(&h, "Slanted").into_iter().partition(|g| slanted(g));
    assert!(!italic.is_empty() && !upright.is_empty(), "A2 (italic) is slanted, A4 (plain) is not");
    assert!((italic[0].size().x - upright[0].size().x).abs() < 0.5, "the slant keeps the upright face's width");
    assert!(galleys(&h, "Oblique art").iter().all(|g| slanted(g)), "italic WordArt on the sheet is slanted");
}
