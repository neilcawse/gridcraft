use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use gridcraft_engine::Session;
use gridcraft_engine::model::{PivotFunc, PivotShowAs, PivotTable};
use serde_json::json;

use crate::common::{self, Harness};

fn fixture() -> Harness {
    common::os_harness(fixture_session(), egui::os::OperatingSystem::Windows)
}

fn fixture_session() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range":"A1", "values":[
            ["Year", "Region", "Team", "Quarter", "Segment", "Channel", "Market", "Sales", "Units"],
            [2025, "East", "Oak", "Q1", "A", "Web", "Local", 10, 1],
            [2026, "East", "Ash", "Q2", "B", "Store", "Local", 20, 1],
            [2026, "West", "Pine", "Q1", "B", "Web", "Export", 40, 2],
            [2025, "East", "Pine", "Q1", "A", "Web", "Export", 10, 3]
        ]}),
    )
    .unwrap();
    s.execute(
        "insert.pivotTable",
        json!({"source":"Sheet1!A1:I5", "destination":"Sheet1!K6", "rows":["Region","Team"],
            "columns":["Quarter","Segment"], "filters":["Channel","Market"], "values":["Sales","Units"]}),
    )
    .unwrap();
    s.execute("selection.set", json!({"cell":"K6"})).unwrap();
    s
}

fn pivot(h: &Harness) -> &PivotTable {
    &h.state().session.active().unwrap().wb.active().unwrap().pivots[0]
}

fn click(h: &mut Harness, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn enter_on(h: &mut Harness, label: &str) {
    h.get_by_label(label).focus();
    h.step();
    for pressed in [true, false] {
        h.input_mut().events.push(Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(2);
}

fn rect(h: &Harness, label: &str) -> Rect {
    h.get_by_label(label).rect()
}

fn pointer_button(h: &mut Harness, pos: Pos2, pressed: bool) {
    h.input_mut()
        .events
        .extend([Event::PointerMoved(pos), Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
    h.step();
}

fn drag(h: &mut Harness, from: &str, to: &str, after: bool) {
    let start = rect(h, from).center();
    let dest = rect(h, to);
    let target = pos2(dest.center().x, if after { dest.bottom() - 3.0 } else { dest.top() + 3.0 });
    pointer_button(h, start, true);
    h.input_mut().events.push(Event::PointerMoved(target));
    h.run_steps(2);
    pointer_button(h, target, false);
    h.run_steps(3);
}

#[test]
fn pointer_reorders_each_well_and_moves_a_field_between_wells() {
    let mut h = fixture();
    drag(&mut h, "Team ▾", "Region ▾", false);
    assert_eq!(pivot(&h).rows[0].source_col, "Team");
    drag(&mut h, "Quarter ▾", "Segment ▾", true);
    assert_eq!(pivot(&h).columns[0].source_col, "Segment");
    drag(&mut h, "Market ▾", "Channel ▾", false);
    assert_eq!(pivot(&h).filters[0].source_col, "Market");
    drag(&mut h, "Sum of Sales ▾", "Sum of Units ▾", true);
    assert_eq!(pivot(&h).values[0].source_col, "Units");
    drag(&mut h, "Quarter ▾", "Market ▾", true);
    assert!(pivot(&h).columns.iter().all(|f| f.source_col != "Quarter"));
    assert_eq!(pivot(&h).filters[1].source_col, "Quarter");
    drag(&mut h, "Σ Values ▾", "Team ▾", false);
    assert!(pivot(&h).values_on_rows);
    assert_eq!(pivot(&h).values_position, Some(0));
}

#[test]
fn source_drag_inserts_at_the_hovered_slot_in_all_wells() {
    let mut h = fixture();
    drag(&mut h, "Year", "Region ▾", false);
    assert_eq!(pivot(&h).rows[0].source_col, "Year");
    drag(&mut h, "Year", "Quarter ▾", true);
    assert!(pivot(&h).rows.iter().all(|f| f.source_col != "Year"));
    assert_eq!(pivot(&h).columns[1].source_col, "Year");
    drag(&mut h, "Year", "Channel ▾", false);
    assert_eq!(pivot(&h).filters[0].source_col, "Year");
    drag(&mut h, "Year", "Sum of Sales ▾", false);
    assert_eq!(pivot(&h).filters[0].source_col, "Year");
    assert_eq!(pivot(&h).values[0].source_col, "Year");
}

#[test]
fn value_to_rows_drop_keeps_its_slot_when_the_values_axis_disappears() {
    for already_in_rows in [false, true] {
        let mut s = fixture_session();
        if already_in_rows {
            s.execute("pivot.addField", json!({"field":"Sales", "area":"rows", "panePosition":0})).unwrap();
        }
        let mut h = common::os_harness(s, egui::os::OperatingSystem::Windows);
        drag(&mut h, "Σ Values ▾", "Region ▾", false);
        assert_eq!(pivot(&h).values_position, Some(usize::from(already_in_rows)));
        drag(&mut h, "Sum of Sales ▾", "Region ▾", false);
        let p = pivot(&h);
        assert_eq!(p.rows.iter().map(|f| f.source_col.as_str()).collect::<Vec<_>>(), ["Sales", "Region", "Team"]);
        assert_eq!(p.values.iter().map(|v| v.source_col.as_str()).collect::<Vec<_>>(), ["Units"]);
        assert!(h.query_by_label("Σ Values ▾").is_none());
    }
}

#[test]
fn dropping_a_source_dimension_on_its_current_slot_is_not_an_undo_step() {
    let mut h = fixture();
    let undo_len = h.state().session.active().unwrap().undo.len();
    drag(&mut h, "Region", "Region ▾", false);
    assert_eq!(h.state().session.active().unwrap().undo.len(), undo_len);
    assert_eq!(pivot(&h).rows[0].source_col, "Region");
}

#[test]
fn calculated_value_menu_respects_a_differently_cased_source_name() {
    let mut s = fixture_session();
    s.execute("pivot.calculatedField", json!({"name":"Revenue", "formula":"=Sales*2"})).unwrap();
    let wb = std::sync::Arc::make_mut(&mut s.active_mut().unwrap().wb);
    wb.sheet_mut(wb.active_sheet()).unwrap().pivots[0].values.last_mut().unwrap().source_col.make_ascii_lowercase();
    let mut h = common::os_harness(s, egui::os::OperatingSystem::Windows);
    click(&mut h, "Sum of Revenue ▾");
    assert!(h.get_by_label("Move to Row Labels").accesskit_node().is_disabled());
    assert!(h.query_by_label("Summarize by Distinct Count").is_none());
}

#[test]
fn keyboard_and_click_menus_reorder_every_area() {
    let mut h = fixture();
    enter_on(&mut h, "Team ▾");
    enter_on(&mut h, "Move Up");
    assert_eq!(pivot(&h).rows[0].source_col, "Team");
    click(&mut h, "Quarter ▾");
    click(&mut h, "Move Down");
    assert_eq!(pivot(&h).columns[1].source_col, "Quarter");
    click(&mut h, "Market ▾");
    click(&mut h, "Move to Beginning");
    assert_eq!(pivot(&h).filters[0].source_col, "Market");
    click(&mut h, "Sum of Sales ▾");
    click(&mut h, "Move to End");
    assert_eq!(pivot(&h).values[1].source_col, "Sales");
}

#[test]
fn repeated_values_and_row_placements_have_independent_chip_actions() {
    let mut h = fixture();
    enter_on(&mut h, "Add to…: Sales");
    enter_on(&mut h, "Add to Values");
    click(&mut h, "Add to…: Sales");
    click(&mut h, "Add to Row Labels");
    assert_eq!(pivot(&h).rows.last().unwrap().source_col, "Sales");
    drag(&mut h, "Sales", "Sum of Sales ▾", false);
    assert_eq!(pivot(&h).values[0].name, "Sum of Sales3");
    click(&mut h, "Sum of Sales2 ▾");
    click(&mut h, "Summarize by Count");
    click(&mut h, "Count of Sales ▾");
    click(&mut h, "Show as % of Grand Total");
    click(&mut h, "Count of Sales ▾");
    click(&mut h, "Move to Beginning");
    let values = &pivot(&h).values;
    assert_eq!((values[0].func, values[0].show_as), (PivotFunc::Count, PivotShowAs::PercentOfGrandTotal));
    assert_eq!((values[1].func, values[1].show_as), (PivotFunc::Sum, PivotShowAs::Normal));
    assert_eq!((values[2].func, values[2].show_as), (PivotFunc::Sum, PivotShowAs::Normal));
    click(&mut h, "Count of Sales ▾");
    click(&mut h, "Remove Field");
    let captions: Vec<_> = pivot(&h).values.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(captions, vec!["Sum of Sales3", "Sum of Sales", "Sum of Units"]);
    assert_eq!(pivot(&h).rows.last().unwrap().source_col, "Sales");
    click(&mut h, "Sales");
    assert!(pivot(&h).rows.iter().all(|f| f.source_col != "Sales"));
    assert_eq!(pivot(&h).values[0].source_col, "Units");
    assert_eq!(pivot(&h).values.len(), 1);
}
