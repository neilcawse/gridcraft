//! Contextual ribbon tabs only exist while their object is selected.
//! The tab remembered in the saved UI state, or left behind when the selection moves away, must
//! not leave the ribbon blank: it falls back to Home.

use egui::Key;
use egui_kittest::kittest::Queryable as _;
use gridcraft_engine::Session;
use gridcraft_engine::core::{CellRef, RangeRef, Value};
use gridcraft_engine::model::{PivotLayout, PivotTable, Sheet, SlicerSource};
use gridcraft_ui_egui::SheetApp;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness(session: Session) -> Harness {
    crate::support::harness(session, 4)
}

fn session_with_table() -> Session {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("range.setValues", json!({"range": "A1", "values": [["Name", "Qty"], ["a", 1], ["b", 2]]})).unwrap();
    session.execute("insert.table", json!({"range": "A1:B3", "header": true})).unwrap();
    session.execute("selection.set", json!({"range": "A2"})).unwrap();
    session
}

/// Sets a saved ribbon tab on a fresh app and builds the stepped harness, for unavailable-tab cases.
fn app_restored_on(tab: &str, session: Session) -> Harness {
    let mut app = crate::common::app(session);
    app.ui.ribbon_tab = tab.into();
    crate::support::app_harness(app, 4)
}

#[test]
fn a_saved_table_design_tab_without_a_table_opens_on_home() {
    let mut session = Session::new();
    session.new_workbook();
    let h = app_restored_on("Table Design", session);
    assert_eq!(h.state().ui.ribbon_tab, "Home");
}

#[test]
fn a_saved_chart_design_tab_without_a_chart_opens_on_home() {
    let mut session = Session::new();
    session.new_workbook();
    let h = app_restored_on("Chart Design", session);
    assert_eq!(h.state().ui.ribbon_tab, "Home");
}

#[test]
fn leaving_the_table_while_on_table_design_returns_to_home() {
    let mut h = harness(session_with_table());
    h.state_mut().ui.ribbon_tab = "Table Design".into();
    h.run_steps(2);
    assert_eq!(h.state().ui.ribbon_tab, "Table Design", "the tab stays while the cell is in the table");
    h.state_mut().session.execute("selection.set", json!({"range": "D10"})).unwrap();
    h.run_steps(2);
    assert_eq!(h.state().ui.ribbon_tab, "Home");
}

#[test]
fn startup_opens_on_home_not_the_saved_tab() {
    let saved = gridcraft_ui_egui::UiState { ribbon_tab: "Table Design".into(), dark: true, ..Default::default() };
    let json = serde_json::to_string(&saved).unwrap();
    assert!(json.contains(r#""ribbonTab":"Table Design""#), "{json}");
    let restored = serde_json::from_str::<gridcraft_ui_egui::UiState>(&json).unwrap().at_startup();
    assert_eq!(restored.ribbon_tab, "Home", "the saved tab is not restored");
    assert!(restored.dark, "the other preferences are");
}

#[test]
fn an_ordinary_tab_stays_put_in_a_session() {
    let mut session = Session::new();
    session.new_workbook();
    let mut h = harness(session);
    h.state_mut().ui.ribbon_tab = "Data".into();
    h.run_steps(3);
    assert_eq!(h.state().ui.ribbon_tab, "Data");
}

#[test]
fn a_second_window_does_not_reset_the_first_windows_table_design_tab() {
    use egui::{Event, PointerButton, Shape};

    let mut h = harness(session_with_table());
    let first = h.state().session.active_window().unwrap();
    // A second window on the same workbook, with its active cell outside the table.
    h.state_mut().run("view.newWindow", json!({})).unwrap();
    let second = h.state().session.active_window().unwrap();
    h.state_mut().run("selection.set", json!({"cell": "D10"})).unwrap();
    h.state_mut().run("window.activate", json!({"window": first})).unwrap();
    h.run_steps(2);
    let tab_center = h
        .output()
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.job.text == "Table Design" => Some(t.pos + t.galley.size() / 2.0),
            _ => None,
        })
        .expect("the Table Design tab is painted while a cell is in the table");
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerButton {
            pos: tab_center,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(h.state().ui.ribbon_tab, "Table Design");
    // DocWindows draws every window each frame. The second window's cell is outside the table,
    // so its frame falls back to Home; the first window's Table Design tab must survive it.
    h.state_mut().show_window(second);
    h.run_steps(2);
    assert_eq!(h.state().ui.ribbon_tab, "Home", "the second window shows Home for its own selection");
    h.state_mut().enter_window(first);
    h.run_steps(2);
    assert_eq!(h.state().session.active_window(), Some(first));
    assert_eq!(h.state().ui.ribbon_tab, "Table Design", "the first window's tab survives the second window's frame");
    let d = h.state().session.active().unwrap();
    assert_eq!(d.selection.active.a1(), "A2", "the first window still selects a cell in the table");
    assert!(d.wb.active().unwrap().table_at(d.selection.active).is_some(), "the table is still there");
}

fn add_pivot(session: &mut Session, name: &str, destination: &str) {
    session
        .execute(
            "insert.pivotTable",
            json!({"source": "Sheet1!A1:D4", "destination": destination, "name": name,
                "rows": ["Region", "Store"], "columns": ["Quarter"], "values": ["Sales"]}),
        )
        .unwrap();
}

fn session_with_pivot() -> Session {
    let mut session = crate::support::blank_session();
    session
        .execute(
            "range.setValues",
            json!({"range": "A1", "values": [
                ["Region", "Store", "Quarter", "Sales"], ["East", "A", "Q1", 10], ["East", "B", "Q2", 20], ["West", "C", "Q2", 30]
            ]}),
        )
        .unwrap();
    add_pivot(&mut session, "SalesSummary", "Sheet1!E4");
    session.execute("selection.set", json!({"range": "E4"})).unwrap();
    session
}

fn sheet(h: &Harness) -> &Sheet {
    h.state().session.active().unwrap().wb.active().unwrap()
}

fn pivot(h: &Harness) -> &PivotTable {
    &sheet(h).pivots[0]
}

fn report(h: &Harness) -> RangeRef {
    pivot(h).last_range.unwrap()
}

fn click(h: &mut Harness, name: &str) {
    h.get_by_label(name).click();
    h.run_steps(2);
    assert!(h.state().message.is_none(), "{name}: {:?}", h.state().message);
}

fn select(h: &mut Harness, range: &str) {
    h.state_mut().session.execute("selection.set", json!({"range": range})).unwrap();
    h.run_steps(2);
}

fn keys(h: &mut Harness, seq: &str) {
    for c in seq.chars() {
        h.key_press(Key::from_name(&c.to_string()).unwrap());
        h.run_steps(2);
    }
}

#[test]
fn pivot_tabs_follow_intersections_instead_of_the_selection_bounds() {
    let mut h = harness(session_with_pivot());
    for tab in ["PivotTable Analyze", "PivotTable Design"] {
        assert!(h.query_by_label(tab).is_some(), "{tab} is available inside the report");
    }
    select(&mut h, "D3:F5");
    click(&mut h, "PivotTable Analyze");
    assert!(h.query_by_label("SalesSummary").is_some(), "an area intersecting the report can analyze it");
    select(&mut h, "A1,Z20");
    assert_eq!(h.state().ui.ribbon_tab, "Home");
    for tab in ["PivotTable Analyze", "PivotTable Design"] {
        assert!(h.query_by_label(tab).is_none(), "{tab} is absent when only the bounding box intersects");
    }
}

#[test]
fn the_anchor_is_selectable_even_before_a_report_has_a_rendered_range() {
    let mut session = session_with_pivot();
    std::sync::Arc::make_mut(&mut session.doc_mut().unwrap().wb).sheet_mut(0).unwrap().pivots[0].last_range = None;
    let mut h = harness(session);
    click(&mut h, "PivotTable Analyze");
    assert!(h.query_by_label("SalesSummary").is_some());
    select(&mut h, "F5");
    assert!(h.query_by_label("PivotTable Analyze").is_none());
}

#[test]
fn the_active_cell_picks_which_report_the_analyze_buttons_change() {
    let mut session = session_with_pivot();
    add_pivot(&mut session, "SecondSummary", "Sheet1!N4");
    session.execute("selection.set", json!({"range": "E4:O6", "active": "N4"})).unwrap();
    let mut h = harness(session);
    click(&mut h, "PivotTable Analyze");
    assert!(h.query_by_label("SecondSummary").is_some());
    click(&mut h, "Select Entire PivotTable");
    let selected = h.state().session.active().unwrap().selection.current();
    assert_eq!(Some(selected), sheet(&h).pivots[1].last_range);
    click(&mut h, "Delete PivotTable");
    assert_eq!(sheet(&h).value(selected.end), Value::Empty, "deleting clears the selected report");
    assert_eq!(pivot(&h).name, "SalesSummary", "the other report survives");
    assert_eq!(h.state().ui.ribbon_tab, "Home");
}

#[test]
fn analyze_refresh_and_field_actions_update_the_report_even_with_an_outside_active_cell() {
    let mut h = harness(session_with_pivot());
    select(&mut h, "D3:F5");
    click(&mut h, "PivotTable Analyze");
    h.state_mut().session.execute("range.setValues", json!({"range": "D2", "values": [[17]]})).unwrap();
    click(&mut h, "Refresh");
    assert_eq!(sheet(&h).value(report(&h).end), Value::Number(67.0));

    let expanded_height = report(&h).height();
    click(&mut h, "Collapse Entire Field");
    assert!(report(&h).height() < expanded_height);
    click(&mut h, "Expand Entire Field");
    assert_eq!(report(&h).height(), expanded_height);
    click(&mut h, "PivotChart");
    assert!(sheet(&h).charts.iter().any(|chart| chart.pivot.is_some()));
    click(&mut h, "Insert Slicer");
    assert!(h.query_by_label("Choose a field").is_some());
    click(&mut h, "Quarter");
    assert_eq!(sheet(&h).slicers.len(), 1);
}

#[test]
fn both_slicer_buttons_use_report_intersections_and_prefer_the_active_cell() {
    let mut session = session_with_pivot();
    add_pivot(&mut session, "SecondSummary", "Sheet1!N4");
    let mut h = harness(session);
    select(&mut h, "D3:F5");
    let open_tab = |h: &mut Harness, tip, tab| {
        h.key_press(Key::F10);
        h.run_steps(2);
        keys(h, tip);
        assert_eq!(h.state().ui.ribbon_tab, tab);
    };
    let pick_quarter = |h: &mut Harness| {
        assert!(h.query_by_label("Choose a field").is_some());
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Quarter").click();
        h.run_steps(2);
    };
    for (index, (tip, tab, button)) in [("N", "Insert", "Slicer"), ("JP", "PivotTable Analyze", "Insert Slicer")].into_iter().enumerate() {
        open_tab(&mut h, tip, tab);
        click(&mut h, button);
        pick_quarter(&mut h);
        assert!(matches!(&sheet(&h).slicers[index].source, SlicerSource::Pivot { pivots, field, .. }
            if pivots[0].name == "SalesSummary" && field == "Quarter"));
    }

    h.state_mut().session.execute("selection.set", json!({"range": "E4:O6", "active": "N4"})).unwrap();
    h.run_steps(2);
    open_tab(&mut h, "N", "Insert");
    click(&mut h, "Slicer");
    pick_quarter(&mut h);
    assert!(matches!(&sheet(&h).slicers[2].source, SlicerSource::Pivot { pivots, .. } if pivots[0].name == "SecondSummary"));
}

#[test]
fn pivot_options_and_change_data_source_forms_supply_the_required_values() {
    let mut h = harness(session_with_pivot());
    click(&mut h, "PivotTable Analyze");
    click(&mut h, "PivotTable Options");
    click(&mut h, "Enable show details");
    click(&mut h, "   OK   ");
    assert!(!pivot(&h).enable_show_details);

    h.state_mut()
        .session
        .execute(
            "range.setValues",
            json!({"range": "A18", "values": [
                ["Region", "Store", "Quarter", "Sales"], ["North", "D", "Q1", 120], ["South", "E", "Q2", 230]
            ]}),
        )
        .unwrap();
    click(&mut h, "Change Data Source");
    let ctx = h.ctx.clone();
    let outcome = gridcraft_ui_egui::control::handle(h.state_mut(), &ctx, "ui.dialog.set", &json!({"field": "source", "value": "Sheet1!A18:D20"}));
    assert!(matches!(outcome, gridcraft_ui_egui::control::Outcome::Done(result) if result["ok"] == true));
    h.run_steps(2);
    click(&mut h, "   OK   ");
    assert_eq!(sheet(&h).value(report(&h).end), Value::Number(350.0));
}

#[test]
fn field_list_toggles_the_real_pane_and_can_focus_an_intersecting_report() {
    let mut h = harness(session_with_pivot());
    click(&mut h, "PivotTable Analyze");
    assert!(h.query_by_label("PivotTable Fields").is_some());
    click(&mut h, "Field List");
    assert!(h.query_by_label("PivotTable Fields").is_none());
    select(&mut h, "D3:F5");
    click(&mut h, "Field List");
    assert!(h.query_by_label("PivotTable Fields").is_some());
    let selected = &h.state().session.active().unwrap().selection;
    assert_eq!(selected.current(), RangeRef::parse("D3:F5").unwrap());
    assert!(report(&h).contains(selected.active));
}

#[test]
fn design_menus_apply_layout_totals_and_styles_to_a_live_report() {
    let mut h = harness(session_with_pivot());
    click(&mut h, "PivotTable Design");
    click(&mut h, "Subtotals");
    click(&mut h, "Do Not Show Subtotals");
    assert!(!pivot(&h).subtotals);
    click(&mut h, "Subtotals");
    click(&mut h, "Show Subtotals at Bottom of Group");
    assert!(pivot(&h).subtotals && !pivot(&h).subtotals_top);

    for (label, rows, columns) in [
        ("Off for Rows and Columns", false, false),
        ("On for Rows Only", true, false),
        ("On for Columns Only", false, true),
        ("On for Rows and Columns", true, true),
    ] {
        click(&mut h, "Grand Totals");
        click(&mut h, label);
        assert_eq!((pivot(&h).grand_totals_rows, pivot(&h).grand_totals_cols), (rows, columns));
    }
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Report Layout").click();
    h.run_steps(2);
    click(&mut h, "Show in Tabular Form");
    assert_eq!(pivot(&h).layout, PivotLayout::Tabular);

    let anchor = pivot(&h).anchor;
    let effective_style = |h: &Harness| {
        let wb = &h.state().session.active().unwrap().wb;
        gridcraft_engine::pivot::pivot_cell_style(wb, sheet(h), pivot(h), anchor)
    };
    let old_style = effective_style(&h);
    click(&mut h, "PivotTable Styles");
    click(&mut h, "Medium 9");
    assert_eq!(pivot(&h).style, "PivotStyleMedium9");
    assert_ne!(effective_style(&h), old_style, "the gallery changes the rendered style without rewriting the stored style");
    click(&mut h, "Show Headers");
    assert!(!pivot(&h).show_headers);
}

#[test]
fn style_keytip_focuses_the_current_style_or_the_first_gallery_item() {
    for (style, focused, chosen) in [("PivotStyleDark9", "Dark 9", "PivotStyleDark9"), ("ImportedStyle", "Light 1", "PivotStyleLight1")] {
        let mut session = session_with_pivot();
        session.execute("pivot.style", json!({"pivot": "SalesSummary", "style": style})).unwrap();
        let mut h = harness(session);
        h.key_press(Key::F10);
        h.run_steps(2);
        keys(&mut h, "JYT");
        assert!(h.get_by_label(focused).is_focused(), "the gallery opened with {style}");
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert_eq!(pivot(&h).style, chosen);
        assert!(h.query_by_label(focused).is_none());
    }
}

#[test]
fn contextual_keytips_cannot_enter_or_run_after_the_report_leaves_selection() {
    let mut h = harness(session_with_pivot());
    h.key_press(Key::F10);
    h.run_steps(2);
    keys(&mut h, "JP");
    assert_eq!(h.state().ui.ribbon_tab, "PivotTable Analyze");
    h.state_mut().session.execute("range.setValues", json!({"range": "D2", "values": [[17]]})).unwrap();
    select(&mut h, "Z20");
    assert_eq!(h.state().keytips.prefix(), None);
    assert_eq!(h.state().ui.ribbon_tab, "Home");
    h.key_press(Key::F10);
    h.run_steps(2);
    keys(&mut h, "JPR");
    assert_eq!(h.state().ui.ribbon_tab, "Home");
    assert_eq!(sheet(&h).value(report(&h).end), Value::Number(60.0), "a hidden keytip cannot refresh an unrelated report");
    keys(&mut h, "YG");
    assert_eq!(h.state().ui.ribbon_tab, "Home", "Design keytips are also unavailable");
    keys(&mut h, "I");
    assert_eq!(h.state().ui.ribbon_tab, "Draw", "the other J-prefixed tab still works");
    assert_eq!(h.state().session.active().unwrap().selection.active, CellRef::parse("Z20").unwrap());
}
