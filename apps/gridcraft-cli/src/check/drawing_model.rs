//! Compare the model, not the writer's object numbers or opaque package closure.

use gridcraft_engine::model::{Anchor, DrawingGroup, DrawingRef, FormControl, Image, Shape, Sheet};
use std::collections::{HashMap, HashSet};

use super::{Diffs, drawing_xml};

#[derive(Default)]
pub(super) struct DrawingSnap {
    shapes: Vec<Shape>,
    images: Vec<Image>,
    groups: Vec<DrawingGroup>,
    opaque: Vec<Anchor>,
    controls: Vec<FormControl>,
    proxies: Vec<drawing_xml::AnchorKey>,
    order: Vec<DrawingRef>,
}

/// A member reference normalized to its kind and position among that kind, not its ID.
fn ordinal(r: DrawingRef, i: u32) -> DrawingRef {
    match r {
        DrawingRef::Chart(_) => DrawingRef::Chart(i),
        DrawingRef::Image(_) => DrawingRef::Image(i),
        DrawingRef::Shape(_) => DrawingRef::Shape(i),
        DrawingRef::Group(_) => DrawingRef::Group(i),
        DrawingRef::Slicer(_) => DrawingRef::Slicer(i),
        DrawingRef::Opaque(_) => DrawingRef::Opaque(i),
    }
}

fn index(r: DrawingRef) -> u32 {
    match r {
        DrawingRef::Chart(i) | DrawingRef::Image(i) | DrawingRef::Shape(i) | DrawingRef::Group(i) | DrawingRef::Slicer(i) | DrawingRef::Opaque(i) => {
            i
        }
    }
}

impl DrawingSnap {
    pub(super) fn take(s: &mut Sheet) -> Self {
        let mut refs = Vec::new();
        // For newly modelled objects without an imported ordinal use the writer's kind order.
        refs.extend(s.images.iter().map(|o| DrawingRef::Image(o.id)));
        refs.extend(s.charts.iter().map(|o| DrawingRef::Chart(o.id)));
        refs.extend(s.shapes.iter().map(|o| DrawingRef::Shape(o.id)));
        refs.extend(s.slicers.iter().map(|o| DrawingRef::Slicer(o.id)));
        refs.extend(s.opaque_drawings.iter().map(|o| DrawingRef::Opaque(o.id)));
        refs.extend(s.groups.iter().map(|o| DrawingRef::Group(o.id)));
        refs.sort_by_key(|r| s.drawing_order.get(r).copied().unwrap_or(usize::MAX));
        let members: HashSet<_> = s.groups.iter().flat_map(|g| g.members.iter().copied()).collect();
        let mut positions = HashMap::with_capacity(refs.len());
        let mut counts = HashMap::new();
        for &r in &refs {
            let i = counts.entry(std::mem::discriminant(&r)).or_insert(0u32);
            positions.insert(r, ordinal(r, *i));
            *i = i.saturating_add(1);
        }
        let order = refs.iter().filter(|r| !members.contains(r)).map(|r| ordinal(*r, 0)).collect();
        let position = |r: DrawingRef| positions.get(&r).copied().unwrap_or_else(|| ordinal(r, u32::MAX));
        let mut shapes = std::mem::take(&mut s.shapes);
        shapes.sort_by_key(|o| index(position(DrawingRef::Shape(o.id))));
        for o in &mut shapes {
            o.id = 0;
        }
        let mut images = std::mem::take(&mut s.images);
        images.sort_by_key(|o| index(position(DrawingRef::Image(o.id))));
        for o in &mut images {
            o.id = 0;
        }
        let mut groups = std::mem::take(&mut s.groups);
        groups.sort_by_key(|o| index(position(DrawingRef::Group(o.id))));
        for g in &mut groups {
            g.id = 0;
            g.file = None;
            for r in &mut g.members {
                *r = position(*r);
            }
            for (r, _) in &mut g.member_rotations {
                *r = position(*r);
            }
        }
        let mut opaque = std::mem::take(&mut s.opaque_drawings);
        opaque.sort_by_key(|o| index(position(DrawingRef::Opaque(o.id))));
        let mut controls = std::mem::take(&mut s.controls);
        for c in &mut controls {
            c.id = 0;
        }
        let proxies = s
            .preserved
            .as_ref()
            .and_then(|p| p.control_proxies.as_ref())
            .into_iter()
            .flat_map(|p| &p.anchors)
            .filter_map(|xml| drawing_xml::proxy_anchor(xml))
            .collect();
        Self { shapes, images, groups, opaque: opaque.into_iter().map(|o| o.anchor).collect(), controls, proxies, order }
    }

    pub(super) fn present(&self) -> bool {
        !self.order.is_empty() || !self.controls.is_empty() || !self.proxies.is_empty()
    }

    pub(super) fn diff(&self, b: &Self, sheet: &str, d: &mut Diffs) {
        compare(&self.shapes, &b.shapes, sheet, "shape", d);
        compare(&self.images, &b.images, sheet, "picture", d);
        compare(&self.groups, &b.groups, sheet, "group", d);
        compare(&self.opaque, &b.opaque, sheet, "kept drawing", d);
        compare(&self.controls, &b.controls, sheet, "control", d);
        compare(&self.proxies, &b.proxies, sheet, "kept control stand-in", d);
        if self.order != b.order {
            d.push(|| format!("{sheet}: drawing order changed: order"));
        }
    }
}

fn compare<T: DrawingFields>(a: &[T], b: &[T], sheet: &str, kind: &str, d: &mut Diffs) {
    for i in 0..a.len().max(b.len()) {
        match (a.get(i), b.get(i)) {
            (Some(a), Some(b)) if a != b => d.push(|| {
                let mut fields = Vec::new();
                a.differing_fields(b, &mut fields);
                format!("{sheet}: {kind} {} changed: {}", i + 1, fields.join(", "))
            }),
            (Some(_), None) => d.push(|| format!("{sheet}: {kind} {} lost", i + 1)),
            (None, Some(_)) => d.push(|| format!("{sheet}: {kind} {} gained", i + 1)),
            _ => {}
        }
    }
}

// Whole-value equality still decides whether to count a difference. The field walk is only
// for the bounded examples, and never copies pixel data or includes workbook contents.
trait DrawingFields: PartialEq {
    fn differing_fields(&self, b: &Self, fields: &mut Vec<&'static str>);
}

macro_rules! drawing_fields {
    ($ty:ty: $($($f:ident).+),+ $(,)?) => {
        impl DrawingFields for $ty {
            fn differing_fields(&self, b: &Self, fields: &mut Vec<&'static str>) {
                $(if self.$($f).+ != b.$($f).+ {
                    fields.push(drawing_fields!(@name $($f).+));
                })+
            }
        }
    };
    (@name $head:ident $(.$tail:ident)*) => { concat!(stringify!($head) $(, ".", stringify!($tail))*) };
}

drawing_fields!(Anchor: cell, dx, dy, width, height, mode);
drawing_fields!(Shape: kind, anchor, fill, line, text, format.no_line, format.font_size, format.bold, format.italic, format.font, format.text_color,
    format.text_outline, format.text_shadow, format.align, format.anchor, format.rtl, format.left_indent, rotation);
drawing_fields!(Image: anchor, data, mime, alt);
drawing_fields!(DrawingGroup: name, anchor, child_offset, child_extent, flip, rotation, member_rotations, members);
drawing_fields!(FormControl: kind, anchor, name, text, link, value, min, max, step, page, horizontal, action, print, locked, list_range, selected,
    drop_lines, drop_style, drop_display, drop_vml_display, checked, no_three_d, check_lock_text, check_vml_lock_text, check_vml_wrap_tight,
    check_vml_look, check_sheet_auto_flags, kept_macro, caption_markup);

impl DrawingFields for drawing_xml::AnchorKey {
    fn differing_fields(&self, _: &Self, fields: &mut Vec<&'static str>) {
        fields.push("anchor");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn snap(id: u32, pixel: u8, reversed: bool, rotation: f32) -> DrawingSnap {
        use gridcraft_engine::model::{Color, ShapeKind};
        let mut sheet = Sheet::new("Shapes");
        sheet.shapes.push(Shape {
            id,
            kind: ShapeKind::Ellipse,
            anchor: Anchor::default(),
            fill: Color::Auto,
            line: Color::Auto,
            text: String::new(),
            format: Default::default(),
            rotation,
            math: Default::default(),
        });
        sheet.images.push(Image {
            id: id + 1,
            anchor: Anchor::default(),
            data: Arc::new(vec![0, pixel]),
            mime: "image/png".into(),
            alt: String::new(),
        });
        let mut members = vec![DrawingRef::Shape(id), DrawingRef::Image(id + 1)];
        if reversed {
            members.reverse();
        }
        sheet.groups.push(DrawingGroup {
            id: id + 2,
            name: "Group".into(),
            anchor: Anchor::default(),
            child_offset: (0, 0),
            child_extent: (1, 1),
            flip: (false, false),
            rotation: 0,
            member_rotations: vec![],
            file: None,
            members,
        });
        DrawingSnap::take(&mut sheet)
    }

    #[test]
    fn x98_model_compares_full_values_and_group_members_but_not_ids() {
        let before = snap(1, 40, false, 0.);
        let mut d = Diffs::new("drawings", 10);
        before.diff(&snap(4, 40, false, 0.), "Shapes", &mut d);
        assert_eq!(d.done().diffs, 0);
        let mut d = Diffs::new("drawings", 10);
        before.diff(&snap(4, 41, true, 90.), "Shapes", &mut d);
        let d = d.done();
        assert_eq!(d.diffs, 3);
        assert_eq!(d.examples, ["Shapes: shape 1 changed: rotation", "Shapes: picture 1 changed: data", "Shapes: group 1 changed: members"]);
    }
}
