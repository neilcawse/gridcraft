use super::create::pivot_json;
use super::params::{area_param, func_param, position_param, show_as_param};
use super::{
    Json, PivotCalcField, PivotDateGroup, PivotField, PivotFilter, PivotFunc, PivotShowAs, PivotTable, PivotValue, Result, Session, SlicerSource,
    Workbook, bad, bool_param, edit, find_pivot, json, ok, other, pv, str_param, u32_param,
};

// ---------------------------------------------------------------- layout editing (pure)

pub(super) fn in_axes(pt: &PivotTable, field: &str) -> bool {
    pt.rows.iter().chain(pt.columns.iter()).any(|f| f.source_col.eq_ignore_ascii_case(field))
}

/// Name of the Σ Values pseudo-field (where the value fields sit when there are two or more).
const VALUES_FIELD: &str = "Σ Values";

/// Whether `field` names Σ Values: `Σ Values`, or `Values` unless a source field has that name.
fn is_values_field(src: &pv::Source, field: &str) -> bool {
    let f = field.trim();
    f == VALUES_FIELD || (f.eq_ignore_ascii_case("values") && src.col(f).is_none())
}

/// Keeps Σ Values in place after a field left (`inserted` false) or arrived at index `i` of
/// Rows (`rows`) or Columns.
pub(super) fn shift_values(pt: &mut PivotTable, rows: bool, i: usize, inserted: bool) {
    if pt.values_on_rows != rows {
        return;
    }
    let Some(p) = pt.values_position else { return };
    // Σ Values stays just ahead of the field it preceded.
    let p = match inserted {
        true if i <= p => p + 1,
        false if i < p => p - 1,
        _ => p,
    };
    let n = if rows { pt.rows.len() } else { pt.columns.len() };
    pt.values_position = (p < n).then_some(p);
}

fn take_axis_field(pt: &mut PivotTable, rows: bool, i: usize) -> PivotField {
    let f = if rows { &mut pt.rows } else { &mut pt.columns }.remove(i);
    shift_values(pt, rows, i, false);
    f
}

#[derive(Clone, Copy)]
enum PlacementPosition {
    Raw(Option<usize>),
    Pane(usize),
}

impl PlacementPosition {
    fn from_params(p: &Json) -> Self {
        u32_param(p, "panePosition").map_or_else(|| Self::Raw(position_param(p)), |i| Self::Pane(i as usize))
    }

    fn clamped(self, len: usize) -> usize {
        match self {
            Self::Raw(i) => i.unwrap_or(len),
            Self::Pane(i) => i,
        }
        .min(len)
    }
}

/// Takes `field` out of Rows and Columns (Σ Values keeps its place); returns its first entry.
fn take_from_axes(pt: &mut PivotTable, field: &str) -> Option<PivotField> {
    let mut first = None;
    for rows in [true, false] {
        loop {
            let list = if rows { &pt.rows } else { &pt.columns };
            let Some(i) = list.iter().position(|f| f.source_col.eq_ignore_ascii_case(field)) else { break };
            first.get_or_insert(take_axis_field(pt, rows, i));
        }
    }
    first
}

fn insert_axis_field(pt: &mut PivotTable, rows: bool, f: PivotField, position: PlacementPosition) {
    let list = if rows { &mut pt.rows } else { &mut pt.columns };
    let len = list.len();
    // The pane counts Σ Values as a row chip; insertion immediately after it shares the
    // same storage index as insertion before it, but must not shift the marker down.
    let marker = pt.values_position.unwrap_or(len).min(len);
    let after_values = rows && pt.values_on_rows && pt.values.len() > 1 && matches!(position, PlacementPosition::Pane(i) if i > marker);
    let at = if after_values { position.clamped(len + 1) - 1 } else { position.clamped(len) };
    list.insert(at, f);
    shift_values(pt, rows, at, true);
    if after_values {
        pt.values_position = Some(marker);
    }
}

fn report_filters(pt: &PivotTable) -> impl Iterator<Item = (usize, &PivotFilter)> {
    pt.filters.iter().enumerate().filter(|(_, f)| !f.hidden && !in_axes(pt, &f.source_col))
}

fn insert_report_filter(pt: &mut PivotTable, f: PivotFilter, position: PlacementPosition) {
    let at = match position {
        PlacementPosition::Pane(i) => report_filters(pt).nth(i).map_or(pt.filters.len(), |(i, _)| i),
        PlacementPosition::Raw(_) => position.clamped(pt.filters.len()),
    };
    pt.filters.insert(at, f);
}

/// Moves Σ Values between Rows and Columns, or within Rows, to `position` (default: the end).
/// In Columns it always comes after the last column field: the column layout doesn't place it
/// anywhere else yet.
fn move_values_field(cmd: &str, pt: &mut PivotTable, from: &str, to: &str, position: PlacementPosition) -> Result<Json> {
    let current = if pt.values_on_rows { "rows" } else { "columns" };
    if from != current {
        return Err(bad(cmd, format!("`{VALUES_FIELD}` isn't in the {from} area")));
    }
    if !matches!(to, "rows" | "columns") {
        return Err(other("The field you are moving cannot be placed in that PivotTable area."));
    }
    pt.values_on_rows = to == "rows";
    let at = position.clamped(pt.rows.len());
    pt.values_position = (pt.values_on_rows && at < pt.rows.len()).then_some(at);
    Ok(json!({"field": VALUES_FIELD, "to": to}))
}

/// The canonical source field name for `field`.
pub(super) fn canonical(cmd: &str, src: &pv::Source, field: &str) -> Result<String> {
    src.col(field).and_then(|c| src.headers.get(c).cloned()).ok_or_else(|| bad(cmd, format!("no field `{field}` in the source data")))
}

/// The calculated field named `field`, if any.
fn calc_field<'a>(pt: &'a PivotTable, field: &str) -> Option<&'a PivotCalcField> {
    pt.calculated_fields.iter().find(|c| c.name.eq_ignore_ascii_case(field.trim()))
}

/// The canonical name of a source or calculated field.
fn canonical_any(cmd: &str, pt: &PivotTable, src: &pv::Source, field: &str) -> Result<String> {
    match calc_field(pt, field) {
        Some(c) if src.col(field).is_none() => Ok(c.name.clone()),
        _ => canonical(cmd, src, field),
    }
}

fn unique_value_name(pt: &PivotTable, base: &str, except: Option<usize>) -> String {
    let taken = |n: &str| pt.values.iter().enumerate().any(|(i, v)| Some(i) != except && v.name.eq_ignore_ascii_case(n));
    if !taken(base) {
        return base.to_string();
    }
    (2..10_000).map(|k| format!("{base}{k}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
}

fn auto_name(f: PivotFunc, field: &str) -> String {
    format!("{} of {field}", pv::func_caption(f))
}

/// A calculated field is evaluated on the report's totals, not per source record, so there is
/// no set of values to count the distinct members of.
const NO_CALC_DISTINCT: &str = "A calculated field can't use Distinct Count.";

/// Adds `field` to an area (moving it out of the other axis areas).
pub(super) struct AreaPlacement<'a> {
    pub cmd: &'a str,
    pub field: &'a str,
    pub area: &'a str,
    pub func: Option<PivotFunc>,
    pub name: Option<&'a str>,
    pub position: Option<usize>,
}

pub(super) fn add_to_area(pt: &mut PivotTable, src: &pv::Source, placement: AreaPlacement<'_>) -> Result<()> {
    let position = PlacementPosition::Raw(placement.position);
    place_in_area(pt, src, placement, position)
}

fn place_in_area(pt: &mut PivotTable, src: &pv::Source, placement: AreaPlacement<'_>, position: PlacementPosition) -> Result<()> {
    let AreaPlacement { cmd, field, area, func, name, .. } = placement;
    let is_calc = src.col(field).is_none() && calc_field(pt, field).is_some();
    if is_calc && area != "values" {
        return Err(other("A calculated field can only be placed in the Values area."));
    }
    let field = canonical_any(cmd, pt, src, field)?;
    match area {
        "rows" | "columns" => {
            if pt.rows.len() + pt.columns.len() >= pv::MAX_AXIS_FIELDS && !in_axes(pt, &field) {
                return Err(other(format!("A PivotTable can have at most {} row and column fields.", pv::MAX_AXIS_FIELDS)));
            }
            let held = pt.filters.iter().find(|f| f.source_col.eq_ignore_ascii_case(&field)).map(|f| pt.filter_group(f)).unwrap_or_default();
            for f in pt.filters.iter_mut().filter(|f| f.source_col.eq_ignore_ascii_case(&field)) {
                f.date_group = held;
            }
            let existing =
                take_from_axes(pt, &field).unwrap_or_else(|| PivotField { source_col: field.clone(), date_group: held, ..Default::default() });
            // A report filter that selects nothing in particular goes away; a selection stays as the field's hidden items.
            pt.filters.retain(|f| !(f.source_col.eq_ignore_ascii_case(&field) && f.selected.is_none()));
            insert_axis_field(pt, area == "rows", existing, position);
            pt.normalize_filter_groups();
        }
        "values" => {
            if pt.values.len() >= pv::MAX_VALUE_FIELDS {
                return Err(other(format!("A PivotTable can have at most {} value fields.", pv::MAX_VALUE_FIELDS)));
            }
            let numeric = is_calc || src.col(&field).and_then(|c| src.numeric.get(c).copied()).unwrap_or(false);
            let f = func.unwrap_or(if numeric { PivotFunc::Sum } else { PivotFunc::Count });
            if is_calc && f == PivotFunc::DistinctCount {
                return Err(other(NO_CALC_DISTINCT));
            }
            let base = match name {
                Some(n) if !n.trim().is_empty() => {
                    if src.col(n).is_some() {
                        return Err(other("PivotTable field name already exists."));
                    }
                    n.to_string()
                }
                _ => auto_name(f, &field),
            };
            let nm = unique_value_name(pt, &base, None);
            let v = PivotValue { source_col: field, func: f, name: nm, show_as: PivotShowAs::Normal, number_format: None };
            let at = position.clamped(pt.values.len());
            pt.values.insert(at, v);
        }
        _ => {
            // The field keeps its date grouping (a cache field's) in the Filters area.
            let existing = pt.filters.iter().position(|f| f.source_col.eq_ignore_ascii_case(&field));
            let group = match existing.and_then(|i| pt.filters.get(i)) {
                Some(f) => pt.filter_group(f),
                None => pt.field_group(&field),
            };
            take_from_axes(pt, &field);
            let entry = match existing {
                Some(i) => PivotFilter { hidden: false, date_group: group, ..pt.filters.remove(i) },
                None => PivotFilter { source_col: field, selected: None, hidden: false, date_group: group },
            };
            insert_report_filter(pt, entry, position);
        }
    }
    Ok(())
}

/// Whether a slicer on any sheet connects to this PivotTable and field.
pub(super) fn has_connected_slicer(wb: &Workbook, sheet: usize, pt: &PivotTable, field: &str) -> bool {
    let Some(sheet_name) = wb.sheet(sheet).map(|sh| sh.name.as_str()) else { return false };
    wb.sheets.iter().any(|sh| {
        sh.slicers.iter().any(|sl| match &sl.source {
            SlicerSource::Pivot { pivots, field: slicer_field, .. } if slicer_field.eq_ignore_ascii_case(field) => {
                pivots.iter().any(|p| p.sheet.eq_ignore_ascii_case(sheet_name) && crate::cmd::slicer::report_matches(p, pt))
            }
            _ => false,
        })
    })
}

#[derive(Clone, Copy)]
enum FieldRef<'a> {
    Index(usize),
    Name(&'a str),
}

impl<'a> FieldRef<'a> {
    fn from_params(cmd: &str, p: &'a Json) -> Result<Self> {
        if p.get("index").is_some_and(|v| !v.is_null()) {
            return u32_param(p, "index").map(|i| Self::Index(i as usize)).ok_or_else(|| bad(cmd, "`index` must be a nonnegative integer"));
        }
        str_param(p, "field").map(Self::Name).ok_or_else(|| bad(cmd, "pass `field` or `index`"))
    }

    fn find(self, mut entries: impl Iterator<Item = (usize, &'a str)>) -> Option<usize> {
        match self {
            Self::Index(i) => entries.nth(i).map(|(i, _)| i),
            Self::Name(name) => entries.find_map(|(i, f)| f.eq_ignore_ascii_case(name).then_some(i)),
        }
    }
}

fn value_index(pt: &PivotTable, field: FieldRef<'_>) -> Option<usize> {
    field.find(pt.values.iter().enumerate().map(|(i, v)| (i, v.name.as_str()))).or_else(|| match field {
        FieldRef::Name(name) => pt.values.iter().position(|v| v.source_col.eq_ignore_ascii_case(name)),
        FieldRef::Index(_) => None,
    })
}

fn field_index(cmd: &str, pt: &PivotTable, field: FieldRef<'_>, area: &str) -> Result<usize> {
    let i = match area {
        "rows" | "columns" => {
            let list = if area == "rows" { &pt.rows } else { &pt.columns };
            field.find(list.iter().enumerate().map(|(i, f)| (i, f.source_col.as_str())))
        }
        "values" => value_index(pt, field),
        _ => field.find(report_filters(pt).map(|(i, f)| (i, f.source_col.as_str()))),
    };
    i.ok_or_else(|| match field {
        FieldRef::Name(f) => bad(cmd, format!("`{f}` isn't in the {area} area")),
        FieldRef::Index(i) => bad(cmd, format!("no field at index {i} in the {area} area")),
    })
}

/// Remove the placement's item filter, retaining it as a hidden filter for a connected slicer.
fn clear_field_filter(pt: &mut PivotTable, field: &str, keep_slicer: bool) {
    let group = pt.filters.iter().find(|f| f.source_col.eq_ignore_ascii_case(field)).map(|f| pt.filter_group(f)).unwrap_or_default();
    pt.filters.retain_mut(|f| {
        if !f.source_col.eq_ignore_ascii_case(field) {
            return true;
        }
        if keep_slicer && (f.selected.is_some() || group != PivotDateGroup::None) {
            f.hidden = true;
            f.date_group = group;
            return true;
        }
        false
    });
}

/// Remove all placements of a source field; keep accepting a value caption when no source matches.
fn remove_all(pt: &mut PivotTable, field: &str, keep_slicer: bool) -> bool {
    let had_filter = report_filters(pt).any(|(_, f)| f.source_col.eq_ignore_ascii_case(field));
    let values = pt.values.len();
    pt.values.retain(|v| !v.source_col.eq_ignore_ascii_case(field));
    clear_field_filter(pt, field, keep_slicer);
    let had_axis = take_from_axes(pt, field).is_some();
    if had_axis || had_filter || values != pt.values.len() {
        return true;
    }
    if let Some(i) = value_index(pt, FieldRef::Name(field)) {
        pt.values.remove(i);
        return true;
    }
    false
}

// ---------------------------------------------------------------- shared update

/// Applies `f` to the targeted pivot and re-renders it, as one undo step.
pub(super) fn update(s: &mut Session, p: &Json, f: impl FnOnce(&mut PivotTable, &pv::Source, &Workbook) -> Result<Json>) -> Result<Json> {
    let (si, pi) = find_pivot(s, p)?;
    let replace = bool_param(p, "replace").unwrap_or(false);
    edit(s, |cx| {
        let pt = cx.wb.sheet(si).and_then(|sh| sh.pivots.get(pi)).cloned().ok_or_else(|| other("There's no such PivotTable."))?;
        let src = pv::read_pivot_source(&cx.wb, &pt, si).map_err(other)?;
        let mut new = pt.clone();
        let mut out = f(&mut new, &src, &cx.wb)?;
        if let Some(slot) = cx.sheet_mut(si)?.pivots.get_mut(pi) {
            *slot = new;
        }
        let area = cx.refresh_pivot_report(si, pi, replace).map_err(other)?;
        if out.is_null() {
            out = json!({});
        }
        if let Some(m) = out.as_object_mut() {
            m.insert("range".into(), json!(area.a1()));
        }
        Ok(out)
    })
}

pub(super) fn fields(s: &mut Session, p: &Json) -> Result<Json> {
    let (si, pi) = find_pivot(s, p)?;
    let d = s.doc()?;
    let pt = d.wb.sheet(si).and_then(|sh| sh.pivots.get(pi)).ok_or_else(|| other("There's no such PivotTable."))?;
    let mut out = pivot_json(&d.wb, si, pt);
    let src = pv::read_pivot_source(&d.wb, pt, si);
    let list: Vec<Json> = match &src {
        Ok(src) => src
            .headers
            .iter()
            .enumerate()
            .map(|(c, h)| {
                let mut areas = vec![];
                if pt.rows.iter().any(|f| f.source_col.eq_ignore_ascii_case(h)) {
                    areas.push("rows");
                }
                if pt.columns.iter().any(|f| f.source_col.eq_ignore_ascii_case(h)) {
                    areas.push("columns");
                }
                if pt.values.iter().any(|f| f.source_col.eq_ignore_ascii_case(h)) {
                    areas.push("values");
                }
                if pt.filters.iter().any(|f| f.source_col.eq_ignore_ascii_case(h) && !f.hidden) && !in_axes(pt, h) {
                    areas.push("filters");
                }
                json!({
                    "name": h,
                    "numeric": src.numeric.get(c).copied().unwrap_or(false),
                    "date": src.dates.get(c).copied().unwrap_or(false),
                    "samples": pv::distinct_labels(&d.wb, src, c, PivotDateGroup::None, 5),
                    "areas": areas,
                })
            })
            .collect(),
        Err(_) => vec![],
    };
    let mut list = list;
    for c in &pt.calculated_fields {
        let areas: Vec<&str> = if pt.values.iter().any(|v| v.source_col.eq_ignore_ascii_case(&c.name)) { vec!["values"] } else { vec![] };
        list.push(json!({"name": c.name, "numeric": true, "date": false, "samples": [], "areas": areas, "calculated": true, "formula": c.formula}));
    }
    if let Some(m) = out.as_object_mut() {
        m.insert("fields".into(), Json::Array(list));
        if let Ok(src) = &src {
            m.insert("records".into(), json!(src.rows.len()));
        }
        if let Err(e) = src {
            m.insert("error".into(), json!(e));
        }
    }
    Ok(out)
}

pub(super) fn list(s: &mut Session, _: &Json) -> Result<Json> {
    let d = s.doc()?;
    let mut v = vec![];
    for (si, sh) in d.wb.sheets.iter().enumerate() {
        for pt in &sh.pivots {
            v.push(pivot_json(&d.wb, si, pt));
        }
    }
    Ok(Json::Array(v))
}

pub(super) fn add_field(s: &mut Session, p: &Json) -> Result<Json> {
    const C: &str = "pivot.addField";
    let field = str_param(p, "field").ok_or_else(|| bad(C, "missing `field`"))?.to_string();
    let area = area_param(C, str_param(p, "area"))?;
    let func = match str_param(p, "func") {
        Some(f) => Some(func_param(Some(f)).ok_or_else(|| bad(C, format!("unknown function `{f}`")))?),
        None => None,
    };
    let name = str_param(p, "name").map(str::to_string);
    let pos = PlacementPosition::from_params(p);
    update(s, p, |pt, src, _| {
        place_in_area(pt, src, AreaPlacement { cmd: C, field: &field, area, func, name: name.as_deref(), position: None }, pos)?;
        Ok(json!({"field": canonical_any(C, pt, src, &field)?, "area": area}))
    })
}

pub(super) fn calculated_field(s: &mut Session, p: &Json) -> Result<Json> {
    const C: &str = "pivot.calculatedField";
    let Some(name) = str_param(p, "name").map(|n| n.trim().to_string()) else {
        // Menu-style call: the Insert Calculated Field dialog.
        let (si, pi) = find_pivot(s, p)?;
        let d = s.doc()?;
        let pt = d.wb.sheet(si).and_then(|sh| sh.pivots.get(pi)).ok_or_else(|| other("There's no such PivotTable."))?;
        let n = (1..).map(|k| format!("Field{k}")).find(|n| calc_field(pt, n).is_none()).unwrap_or_else(|| "Field1".into());
        let pivot = pt.name.clone();
        s.ui_requests.push(crate::UiRequest::Dialog("pivotCalculatedField".into(), json!({"pivot": pivot, "name": n, "formula": "= 0"})));
        return ok();
    };
    if name.is_empty() || name.chars().count() > 255 {
        return Err(bad(C, "`name` must be 1 to 255 characters"));
    }
    let delete = bool_param(p, "delete").unwrap_or(false);
    let formula = str_param(p, "formula").map(|f| {
        let f = f.trim();
        if f.starts_with('=') { f.to_string() } else { format!("={f}") }
    });
    let to_values = bool_param(p, "values").unwrap_or(true);
    if !delete && formula.is_none() {
        return Err(bad(C, "missing `formula`"));
    }
    update(s, p, |pt, src, _| {
        let existing = pt.calculated_fields.iter().position(|c| c.name.eq_ignore_ascii_case(&name));
        if delete {
            let i = existing.ok_or_else(|| bad(C, format!("no calculated field `{name}`")))?;
            let gone = pt.calculated_fields.remove(i);
            pt.values.retain(|v| !v.source_col.eq_ignore_ascii_case(&gone.name));
            return Ok(json!({"name": gone.name, "deleted": true}));
        }
        let formula = formula.clone().unwrap_or_default();
        if src.col(&name).is_some() {
            return Err(other("PivotTable field name already exists."));
        }
        let canon = match existing {
            Some(i) => {
                let c = pt.calculated_fields.get_mut(i).ok_or_else(|| other("There's no such calculated field."))?;
                c.formula = formula.clone();
                c.name.clone()
            }
            None => {
                if pt.calculated_fields.len() >= crate::pivot_calc::MAX_CALC_FIELDS {
                    return Err(other(format!("A PivotTable can have at most {} calculated fields.", crate::pivot_calc::MAX_CALC_FIELDS)));
                }
                pt.calculated_fields.push(PivotCalcField { name: name.clone(), formula: formula.clone() });
                name.clone()
            }
        };
        let set = crate::pivot_calc::CalcSet::new(pt, &src.headers);
        let i = set.index(&canon).ok_or_else(|| other("There's no such calculated field."))?;
        if let Some(e) = set.error(i) {
            return Err(bad(C, e.to_string()));
        }
        if set.is_cyclic(i) {
            return Err(bad(C, format!("`{canon}` refers to itself through its formula")));
        }
        if existing.is_none() && to_values && !pt.values.iter().any(|v| v.source_col.eq_ignore_ascii_case(&canon)) {
            add_to_area(pt, src, AreaPlacement { cmd: C, field: &canon, area: "values", func: Some(PivotFunc::Sum), name: None, position: None })?;
        }
        Ok(json!({
            "name": canon,
            "formula": formula,
            "calculatedFields": pt.calculated_fields.iter().map(|c| json!({"name": c.name, "formula": c.formula})).collect::<Vec<_>>(),
        }))
    })
}

pub(super) fn remove_field(s: &mut Session, p: &Json) -> Result<Json> {
    const C: &str = "pivot.removeField";
    let field = FieldRef::from_params(C, p)?;
    let area = match str_param(p, "area") {
        Some(a) => Some(area_param(C, Some(a))?),
        None => None,
    };
    let (si, _) = find_pivot(s, p)?;
    update(s, p, |pt, _, wb| {
        match area {
            Some(a) => {
                let i = field_index(C, pt, field, a)?;
                match a {
                    "rows" | "columns" => {
                        let list = if a == "rows" { &pt.rows } else { &pt.columns };
                        let field = list[i].source_col.clone();
                        clear_field_filter(pt, &field, has_connected_slicer(wb, si, pt, &field));
                        take_axis_field(pt, a == "rows", i);
                    }
                    "values" => {
                        pt.values.remove(i);
                    }
                    _ => {
                        let field = pt.filters[i].source_col.clone();
                        clear_field_filter(pt, &field, has_connected_slicer(wb, si, pt, &field));
                    }
                }
            }
            None => {
                let FieldRef::Name(field) = field else { return Err(bad(C, "pass `area` with `index`")) };
                if !remove_all(pt, field, has_connected_slicer(wb, si, pt, field)) {
                    return Err(bad(C, format!("`{field}` isn't in the PivotTable")));
                }
            }
        }
        Ok(json!({}))
    })
}

pub(super) fn move_field(s: &mut Session, p: &Json) -> Result<Json> {
    const C: &str = "pivot.moveField";
    let field = FieldRef::from_params(C, p)?;
    let from = area_param(C, str_param(p, "from"))?;
    let to = area_param(C, str_param(p, "to"))?;
    let (si, _) = find_pivot(s, p)?;
    let pos = PlacementPosition::from_params(p);
    update(s, p, |pt, src, wb| {
        if let FieldRef::Name(f) = field
            && is_values_field(src, f)
        {
            return move_values_field(C, pt, from, to, pos);
        }
        let i = field_index(C, pt, field, from)?;
        let to_axis = matches!(to, "rows" | "columns");
        let src_field = match from {
            "rows" | "columns" => {
                if to_axis {
                    let f = take_axis_field(pt, from == "rows", i);
                    // Keep sort, grouping, and item filters with the axis field.
                    let out = if from == to { json!({}) } else { json!({"field": f.source_col, "to": to}) };
                    insert_axis_field(pt, to == "rows", f, pos);
                    return Ok(out);
                }
                let list = if from == "rows" { &pt.rows } else { &pt.columns };
                let field = list[i].source_col.clone();
                if to == "values" {
                    clear_field_filter(pt, &field, has_connected_slicer(wb, si, pt, &field));
                    take_axis_field(pt, from == "rows", i);
                }
                field
            }
            "values" => {
                let v = pt.values.remove(i);
                if from == to {
                    pt.values.insert(pos.clamped(pt.values.len()), v);
                    return Ok(json!({}));
                }
                v.source_col
            }
            _ if to_axis => pt.filters[i].source_col.clone(), // Placement keeps a selection as hidden items.
            _ => {
                if from == to {
                    let f = pt.filters.remove(i);
                    insert_report_filter(pt, f, pos);
                    return Ok(json!({}));
                }
                let field = pt.filters[i].source_col.clone();
                clear_field_filter(pt, &field, has_connected_slicer(wb, si, pt, &field));
                field
            }
        };
        place_in_area(pt, src, AreaPlacement { cmd: C, field: &src_field, area: to, func: None, name: None, position: None }, pos)?;
        Ok(json!({"field": src_field, "to": to}))
    })
}

pub(super) fn value_settings(s: &mut Session, p: &Json) -> Result<Json> {
    const C: &str = "pivot.valueSettings";
    let field = str_param(p, "field").map(str::to_string);
    let index = u32_param(p, "index").map(|v| v as usize);
    let func = match str_param(p, "func") {
        Some(f) => Some(func_param(Some(f)).ok_or_else(|| bad(C, format!("unknown function `{f}`")))?),
        None => None,
    };
    let show = match str_param(p, "showAs") {
        Some(v) => Some(show_as_param(v).ok_or_else(|| bad(C, format!("unknown showAs `{v}`")))?),
        None => None,
    };
    let name = str_param(p, "name").map(str::to_string);
    let fmt = p.get("numberFormat").cloned();
    update(s, p, |pt, src, _| {
        let i = match (index, &field) {
            (Some(i), _) => i,
            (None, Some(f)) => value_index(pt, FieldRef::Name(f)).ok_or_else(|| bad(C, format!("`{f}` isn't in the values area")))?,
            (None, None) => {
                if pt.values.len() == 1 {
                    0
                } else {
                    return Err(bad(C, "pass `field` or `index`"));
                }
            }
        };
        let cur = pt.values.get(i).cloned().ok_or_else(|| bad(C, "no value field at that index"))?;
        let mut v = cur.clone();
        if let Some(f) = func {
            if f == PivotFunc::DistinctCount && src.col(&cur.source_col).is_none() && calc_field(pt, &cur.source_col).is_some() {
                return Err(other(NO_CALC_DISTINCT));
            }
            v.func = f;
            // An automatic caption follows the function. Count Numbers was captioned "Count
            // Numbers of …" before it took Excel's "Count of …", and saved workbooks still carry it.
            let is_auto = |base: &str| {
                cur.name.eq_ignore_ascii_case(base) || cur.name.strip_prefix(base).is_some_and(|r| r.chars().all(|c| c.is_ascii_digit()))
            };
            let legacy = cur.func == PivotFunc::CountNumbers && is_auto(&format!("Count Numbers of {}", cur.source_col));
            if is_auto(&auto_name(cur.func, &cur.source_col)) || legacy {
                v.name = unique_value_name(pt, &auto_name(f, &cur.source_col), Some(i));
            }
        }
        if let Some(n) = &name {
            let n = n.trim();
            if n.is_empty() {
                return Err(other("The name isn't valid."));
            }
            if src.col(n).is_some() {
                return Err(other("PivotTable field name already exists."));
            }
            if pt.values.iter().enumerate().any(|(j, x)| j != i && x.name.eq_ignore_ascii_case(n)) {
                return Err(other("PivotTable field name already exists."));
            }
            v.name = n.to_string();
        }
        if let Some(sa) = show {
            v.show_as = sa;
        }
        match &fmt {
            Some(Json::String(f)) if !f.is_empty() && f.len() <= 255 => v.number_format = Some(gridcraft_model::NumFmt::new(f)),
            Some(Json::Null) => v.number_format = None,
            Some(Json::String(f)) if f.is_empty() => v.number_format = None,
            Some(_) => return Err(bad(C, "`numberFormat` is a format code or null")),
            None => {}
        }
        let name = v.name.clone();
        // Fields sorted or filtered by this value field follow its new caption.
        for f in pt.rows.iter_mut().chain(pt.columns.iter_mut()) {
            if f.sort_by.as_deref().is_some_and(|b| b.eq_ignore_ascii_case(&cur.name)) {
                f.sort_by = Some(name.clone());
            }
        }
        for f in pt.value_filters.iter_mut().filter(|f| f.value_field.eq_ignore_ascii_case(&cur.name)) {
            f.value_field = name.clone();
        }
        if let Some(slot) = pt.values.get_mut(i) {
            *slot = v;
        }
        Ok(json!({"name": name}))
    })
}
