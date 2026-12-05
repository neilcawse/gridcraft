use egui::accesskit::Role;
use egui::{Event, Modifiers, PointerButton, Rect, Shape, pos2};
use egui_kittest::kittest::{By, Queryable};
use gridcraft_engine::Session;
use gridcraft_engine::core::{CellRef, Value};
use serde_json::json;

use crate::common::{self, Harness};

fn fixture() -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session
        .execute(
            "range.setValues",
            json!({"range": "A1", "values": [
                ["Region", "Team", "Quarter", "Channel", "Sales"],
                ["East", "Oak", "Q1", "Web", 10], ["East", "Ash", "Q2", "Store", 20],
                ["West", "Pine", "Q1", "Web", 30], ["West", "Pine", "Q2", "", 40]
            ]}),
        )
        .unwrap();
    session
        .execute(
            "insert.pivotTable",
            json!({
                "source": "Sheet1!A1:E5", "destination": "Sheet1!F4", "rows": ["Region", "Team"],
                "columns": ["Quarter"], "filters": ["Channel"], "values": ["Sales"]
            }),
        )
        .unwrap();
    session.execute("selection.set", json!({"cell": "F4"})).unwrap();
    common::os_harness(session, egui::os::OperatingSystem::Windows)
}

fn cell_rect(h: &Harness, cell: &str) -> Rect {
    let app = h.state();
    let sh = app.session.active().unwrap().wb.active().unwrap();
    let geo = gridcraft_ui_egui::grid::Geo::new(sh, app.grid.rect.unwrap(), app.view().scroll);
    geo.mirror_rect(geo.cell_rect(sh, CellRef::parse(cell).unwrap()))
}

fn click_grid_button(h: &mut Harness, cell: &str) {
    let r = cell_rect(h, cell);
    let at = pos2(r.right() - 5.0, r.bottom() - 5.0);
    h.input_mut().events.push(Event::PointerMoved(at));
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }
    h.run_steps(3);
}

fn click(h: &mut Harness, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn total(h: &Harness) -> Value {
    let sh = h.state().session.active().unwrap().wb.active().unwrap();
    sh.value(sh.pivots[0].last_range.unwrap().end)
}

fn has_filter_glyph(h: &Harness, cell: &str, point_count: usize, closed: bool) -> bool {
    let cell = cell_rect(h, cell);
    h.output().shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Path(path) if path.closed == closed && path.points.len() == point_count
            && path.points.iter().all(|&point| cell.contains(point)))
    })
}

#[test]
fn grid_report_row_and_column_checklists_recalculate_totals() {
    let mut h = fixture();
    assert_eq!(total(&h), Value::number(100.0));
    assert!(has_filter_glyph(&h, "G2", 3, false), "unfiltered Report Filter shows a chevron");

    click_grid_button(&mut h, "G2"); // report filter: the value cell, not the field name
    click(&mut h, "(blank)");
    click(&mut h, "OK");
    assert_eq!(total(&h), Value::number(60.0));
    assert!(h.query_by_label("Filtered: Channel").is_some());
    assert!(has_filter_glyph(&h, "G2", 6, true), "an active Report Filter shows a funnel");

    // A case-only change to the source header leaves the stored field name intact on refresh.
    h.state_mut().run("cell.set", json!({"cell": "D1", "input": "channel"})).unwrap();
    h.state_mut().run("pivot.refresh", json!({})).unwrap();
    h.run_steps(3);
    assert!(has_filter_glyph(&h, "G2", 6, true), "the refreshed caption still has a filter button");

    click_grid_button(&mut h, "G4"); // Column Labels
    click(&mut h, "Q2");
    click(&mut h, "OK");
    assert_eq!(total(&h), Value::number(40.0));
    assert!(h.query_by_label("Filtered: Quarter").is_some());

    click_grid_button(&mut h, "F5"); // Compact Row Labels: two fields share this cell
    click(&mut h, "Field: Region");
    h.get(By::new().label("Team").role(Role::RadioButton)).click();
    h.run_steps(3);
    click(&mut h, "Pine");
    click(&mut h, "OK");
    assert_eq!(total(&h), Value::number(10.0));

    h.state_mut().session.execute("pivot.refresh", json!({})).unwrap();
    h.run_steps(3);
    assert_eq!(total(&h), Value::number(10.0));
    assert!(h.query_by_label("Filtered: Team").is_some());
}

#[test]
fn pane_filter_search_cancel_select_all_and_clear() {
    let mut h = fixture();
    click(&mut h, "Filter: Region");
    click(&mut h, "West");
    click(&mut h, "OK");
    assert_eq!(total(&h), Value::number(30.0));

    click(&mut h, "Filtered: Region");
    h.input_mut().events.push(Event::Text("wes".into()));
    h.run_steps(3);
    assert!(h.query_by_label("East").is_none());
    click(&mut h, "(Select All Search Results)");
    h.get(By::new().label("Cancel").role(Role::Button)).click();
    h.run_steps(3);
    assert_eq!(total(&h), Value::number(30.0));

    click(&mut h, "Filtered: Region");
    click(&mut h, "(Select All)");
    click(&mut h, "OK");
    assert_eq!(total(&h), Value::number(100.0));
    assert!(h.query_by_label("Filter: Region").is_some());

    click(&mut h, "Filter: Quarter");
    click(&mut h, "Q2");
    click(&mut h, "OK");
    assert_eq!(total(&h), Value::number(40.0));
    click(&mut h, "Filtered: Quarter");
    click(&mut h, "Clear Filter");
    assert_eq!(total(&h), Value::number(100.0));
}
