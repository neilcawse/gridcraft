//! Kept DrawingML objects and the part graph rooted at the relationships they name.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use craft_xml::{El, Event, Options};
use gridcraft_model::{Anchor, ChildTransform, DrawingRef, OpaqueDrawing, OpaqueDrawingParts, PreservedRel, Sheet};

use crate::package::{Rel, normalize};
use crate::passthrough::{KeptReader, MAX_FRAGMENT, attribute_spans, raw_drawing_rels};
use crate::read::Ctx;
use crate::xml::{esc_attr, to_utf8};

const DIAGRAM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const STRICT_DIAGRAM: &str = "http://purl.oclc.org/ooxml/drawingml/diagram";
const DSP: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";
const DIAGRAM_DRAWING: &str = "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing";

pub(super) const NAMES: craft_xml::Canonical<'static> =
    craft_xml::Canonical { element: Some(&|n| (n.uri == STRICT_DIAGRAM).then_some("dgm")), ..craft_xlsx::ns::CANONICAL };

/// The original element selected by the worksheet anchor reader. Only used to locate the byte
/// span; the parsed placement and its semantics still come from craft-xlsx.
pub(super) fn source_anchor(e: &El) -> Option<&El> {
    match e.name.as_str() {
        "xdr:twoCellAnchor" | "xdr:oneCellAnchor" if e.child("xdr:from").is_some() => {}
        "xdr:absoluteAnchor" => {}
        _ => return None,
    }
    e.elements().find(|c| !matches!(c.name.as_str(), "xdr:from" | "xdr:to" | "xdr:ext" | "xdr:pos" | "xdr:clientData"))
}

enum Kind<'a> {
    Diagram(&'a El),
    Linked(&'a str),
}

fn kind<'a>(e: &'a El, external_images: &HashSet<&str>) -> Option<Kind<'a>> {
    match e.name.as_str() {
        "xdr:graphicFrame" => {
            let gd = e.path(&["a:graphic", "a:graphicData"])?;
            matches!(gd.attr("uri"), Some(DIAGRAM | STRICT_DIAGRAM)).then_some(())?;
            gd.child("dgm:relIds").map(Kind::Diagram)
        }
        "xdr:pic" => {
            let blip = e.path(&["xdr:blipFill", "a:blip"])?;
            let id = blip.attr("r:link")?;
            (blip.attr("r:embed").is_none() && external_images.contains(id)).then_some(Kind::Linked(id))
        }
        _ => None,
    }
}

pub(super) struct Reader<'a> {
    pub(super) kept: &'a mut KeptReader,
    pub(super) owner: &'a str,
    pub(super) model_rels: &'a [Rel],
    external_images: HashSet<&'a str>,
    fragments: HashMap<*const El, String>,
    rels: Option<Result<HashMap<String, PreservedRel>, String>>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(kept: &'a mut KeptReader, owner: &'a str, bytes: &[u8], root: &El, rels: &'a [Rel], opts: Options<'_>) -> Self {
        let external_images = rels.iter().filter(|r| r.external && r.kind == "image").map(|r| r.id.as_str()).collect();
        let fragments = fragments(bytes, root, &external_images, opts, kept.opaque_drawing_budget()).unwrap_or_default();
        Self { kept, owner, model_rels: rels, external_images, fragments, rels: None }
    }

    pub(super) fn object(&mut self, cx: &mut Ctx<'_>, e: &El, sheet: &mut Sheet, anchor: Anchor) -> Option<Result<u32, String>> {
        let kind = kind(e, &self.external_images)?;
        let allowance = self.kept.opaque_drawing_allowance();
        let kept = self.keep(cx, e, kind).and_then(|(xml, package)| {
            // These are sheet-local temporary IDs, in a variant distinct from visible objects.
            // Finalize them after importing every visible object in the workbook.
            let index = u32::try_from(sheet.opaque_drawings.len()).map_err(|_| "too many kept drawing objects")?;
            sheet.opaque_drawings.push(OpaqueDrawing { id: index, anchor, xml: Arc::from(xml), package: Arc::new(package) });
            Ok(index)
        });
        // A dropped object keeps nothing, so what it charged stays available to the rest.
        if kept.is_err() {
            self.kept.refund_opaque_drawing(allowance);
        }
        Some(kept)
    }

    fn keep(&mut self, cx: &mut Ctx<'_>, e: &El, object: Kind<'_>) -> Result<(String, OpaqueDrawingParts), String> {
        if !self.kept.keeps() {
            return Err("the package has no readable content types".into());
        }
        // A Strict package's fragment is renamed to Transitional, like its kept parts.
        let xml = self.kept.kept_xml(self.fragments.remove(&std::ptr::from_ref(e)).ok_or("its XML is damaged or too large")?);
        let nonvisual = if matches!(object, Kind::Diagram(_)) { "xdr:nvGraphicFramePr" } else { "xdr:nvPicPr" };
        if e.path(&[nonvisual, "xdr:cNvPr"]).and_then(|p| p.attr("id")).is_none() {
            return Err("its nonvisual properties have no object ID".into());
        }
        let rels = self
            .rels
            .get_or_insert_with(|| {
                let mut rels = HashMap::new();
                for r in raw_drawing_rels(cx, self.owner)? {
                    if rels.insert(r.id.clone(), r).is_some() {
                        return Err("the drawing contains duplicate relationship IDs".into());
                    }
                }
                Ok(rels)
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let find = |id: &str| rels.get(id).ok_or_else(|| format!("relationship {id} is missing"));
        let check = |id: &str, name: &str, external: bool| {
            let r = find(id)?;
            if r.external == external && r.rel_type.rsplit('/').next() == Some(name) {
                Ok(r)
            } else {
                Err(format!("relationship {id} is not a {name} relationship of the expected mode"))
            }
        };
        let data = match object {
            Kind::Linked(id) => {
                check(id, "image", true)?;
                None
            }
            Kind::Diagram(ids) => {
                for (attr, name) in [("r:dm", "diagramData"), ("r:lo", "diagramLayout"), ("r:qs", "diagramQuickStyle"), ("r:cs", "diagramColors")] {
                    check(ids.attr(attr).ok_or_else(|| format!("the diagram does not name {name}"))?, name, false)?;
                }
                ids.attr("r:dm")
            }
        };
        let mut pending = vec![e];
        let mut ids = Vec::new();
        let mut distinct = HashSet::new();
        while let Some(e) = pending.pop() {
            for (k, id) in &e.attrs {
                if k.starts_with("r:") && !id.is_empty() && distinct.insert(id.as_str()) {
                    ids.push(id.as_str());
                }
            }
            pending.extend(e.elements());
        }
        let mut roots = Vec::with_capacity(ids.len());
        let mut parts = Vec::new();
        let mut seen = HashSet::new();
        self.kept.charge_opaque_drawing(xml.len())?;
        for id in ids {
            let r = find(id)?;
            let next = self.kept.opaque_drawing_part(cx, self.owner, r, &seen)?;
            seen.extend(next.iter().map(|p| normalize(&p.name)));
            parts.extend(next);
            roots.push(r.clone());
        }
        if let Some(id) = data {
            let r = find(id)?;
            let p = parts.iter().find(|p| p.name.eq_ignore_ascii_case(&r.target)).ok_or("the diagram data part is missing")?;
            for backlink in backlinks(&p.data)? {
                if roots.iter().any(|r| r.id == backlink && r.rel_type == DIAGRAM_DRAWING && !r.external) {
                    continue;
                }
                let r = check(&backlink, "diagramDrawing", false)?;
                if r.rel_type != DIAGRAM_DRAWING {
                    return Err("the cached diagram drawing relationship has the wrong type URI".into());
                }
                let next = self.kept.opaque_drawing_part(cx, self.owner, r, &seen)?;
                seen.extend(next.iter().map(|p| normalize(&p.name)));
                parts.extend(next);
                roots.push(r.clone());
            }
        }
        self.kept.charge_opaque_drawing(roots.iter().map(|r| r.id.len() + r.rel_type.len() + r.target.len()).sum())?;
        Ok((xml, OpaqueDrawingParts { roots, parts }))
    }
}

/// MS-ODRAWXML CT_DataModelExtBlock: `relId` is an unqualified attribute whose target is on the
/// worksheet drawing, not on the diagram data part that contains the attribute.
fn backlinks(data: &[u8]) -> Result<Vec<String>, String> {
    let opts = Options {
        strict_end_tags: true,
        ..Options::canonical(&craft_xml::Canonical { namespaces: &[("dsp", DSP)], unknown: "?", element: None, attr_value: None })
    };
    let utf8 = to_utf8(data);
    let mut events = opts.events(&utf8);
    let mut ids = Vec::new();
    while let Some(e) = events.next().map_err(|e| format!("the diagram data is damaged: {e}"))? {
        if let Event::Start { name, attrs } = e
            && name == "dsp:dataModelExt"
            && let Some((_, id)) = attrs.into_iter().find(|(k, v)| k == "relId" && !v.is_empty())
        {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// Align the canonical tree with its original start and end events by preorder index. The tree
/// and the span reader use the same XML reader and name rules; qualification is never rebuilt
/// from local names. Only matched object elements are copied.
fn fragments(bytes: &[u8], root: &El, external_images: &HashSet<&str>, opts: Options<'_>, mut budget: usize) -> Option<HashMap<*const El, String>> {
    let mut pending = vec![root];
    let mut selected = HashMap::new();
    let mut i = 0;
    while let Some(e) = pending.pop() {
        if kind(e, external_images).is_some() {
            selected.insert(i, std::ptr::from_ref(e));
        }
        pending.extend(e.children.iter().rev().filter_map(|n| match n {
            craft_xml::Node::El(e) => Some(e),
            _ => None,
        }));
        i += 1;
    }
    let mut out = HashMap::new();
    if selected.is_empty() {
        return Some(out);
    }
    let opts = Options { ns_decls: true, strict_end_tags: true, ..opts };
    let utf8 = to_utf8(bytes);
    let text = std::str::from_utf8(&utf8).ok()?;
    let mut events = opts.events(&utf8);
    let mut declarations = Vec::new();
    let mut stack = Vec::new();
    let mut i = 0;
    while let Some(event) = events.next().ok()? {
        match event {
            Event::Start { attrs, .. } => {
                let span = events.span();
                let inherited = declarations.len();
                declarations.extend(attrs.into_iter().filter(|(k, _)| k == "xmlns" || k.starts_with("xmlns:")));
                stack.push((inherited, span, selected.remove(&i)));
                i += 1;
            }
            Event::End { .. } => {
                let (inherited, start, selected) = stack.pop()?;
                if let Some(key) = selected {
                    let end = events.span().end;
                    let limit = MAX_FRAGMENT.min(budget);
                    if end.checked_sub(start.start)? <= limit {
                        let tag = text.get(start.clone())?;
                        let name_end = tag.bytes().position(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))?;
                        let mut fragment = String::from(tag.get(..name_end)?);
                        let mut scope = BTreeMap::new();
                        for (k, v) in &declarations[..inherited] {
                            scope.insert(k, v);
                        }
                        for (k, _) in &declarations[inherited..] {
                            scope.remove(k);
                        }
                        for (k, v) in scope {
                            let _ = write!(fragment, " {k}=\"{}\"", esc_attr(v));
                            if fragment.len() > limit {
                                break;
                            }
                        }
                        let rest = text.get(start.start + name_end..end)?;
                        if fragment.len().saturating_add(rest.len()) <= limit {
                            fragment.push_str(rest);
                            budget -= fragment.len();
                            out.insert(key, fragment);
                        }
                    }
                }
                declarations.truncate(inherited);
            }
            _ => {}
        }
    }
    Some(out)
}

pub(crate) fn finish_opaque_ids(cx: &mut Ctx<'_>, sheet: &mut Sheet) {
    let mut remap = HashMap::with_capacity(sheet.opaque_drawings.len());
    for o in &mut sheet.opaque_drawings {
        let old = DrawingRef::Opaque(o.id);
        o.id = cx.next_object_id();
        let new = DrawingRef::Opaque(o.id);
        remap.insert(old, new);
    }
    fn remap_keys<T>(map: &mut HashMap<DrawingRef, T>, remap: &HashMap<DrawingRef, DrawingRef>) {
        let moved: Vec<_> = remap.iter().filter_map(|(old, new)| Some((*new, map.remove(old)?))).collect();
        map.extend(moved);
    }
    remap_keys(&mut sheet.drawing_files, &remap);
    remap_keys(&mut sheet.drawing_names, &remap);
    remap_keys(&mut sheet.drawing_order, &remap);
    let map = |r: &mut DrawingRef| {
        if let Some(new) = remap.get(r) {
            *r = *new;
        }
    };
    for g in &mut sheet.groups {
        g.members.iter_mut().for_each(map);
        g.member_rotations.iter_mut().for_each(|(r, _)| map(r));
        if let Some(f) = &mut g.file {
            f.members.iter_mut().for_each(|m| map(&mut m.reference));
            f.member_rotations.iter_mut().for_each(|(r, _)| map(r));
        }
    }
}

/// Copy the retained object out, changing only its cNvPr ID and group-local placement. Find
/// these fields by qualified name and exact parent, not by searching the kept payload text.
pub(super) fn write(out: &mut String, o: &OpaqueDrawing, id: usize, transform: Option<ChildTransform>) {
    let xml = &o.xml;
    let opts = Options::canonical(&craft_xlsx::ns::CANONICAL);
    let mut events = opts.events(xml.as_bytes());
    let mut path = Vec::new();
    let mut pos = 0;
    let mut xfrm_end = None;
    while let Ok(Some(e)) = events.next() {
        match e {
            Event::Start { name, attrs } => {
                path.push(name);
                let span = events.span();
                let eligible = |a: &str, b: &str, c: &str| path.iter().map(String::as_str).eq([a, b, c]);
                if eligible("xdr:graphicFrame", "xdr:nvGraphicFramePr", "xdr:cNvPr") || eligible("xdr:pic", "xdr:nvPicPr", "xdr:cNvPr") {
                    if attrs.iter().find(|(k, _)| k == "id").and_then(|(_, v)| v.parse::<usize>().ok()) != Some(id)
                        && let Some((_, r, _)) = attribute_spans(&xml[span.clone()]).into_iter().find(|(name, _, _)| *name == "id")
                    {
                        let r = span.start + r.start..span.start + r.end;
                        out.push_str(&xml[pos..r.start]);
                        let _ = write!(out, "{id}");
                        pos = r.end;
                    }
                } else if transform.is_some()
                    && (eligible("xdr:pic", "xdr:spPr", "a:xfrm") || path.iter().map(String::as_str).eq(["xdr:graphicFrame", "xdr:xfrm"]))
                {
                    xfrm_end = Some(path.len());
                } else if let (Some(t), Some(depth)) = (transform, xfrm_end)
                    && path.len() == depth + 1
                {
                    let values = match path.last().map(String::as_str) {
                        Some("a:off") => [("x", t.off.0), ("y", t.off.1)],
                        Some("a:ext") => [("cx", t.ext.0.max(0)), ("cy", t.ext.1.max(0))],
                        _ => continue,
                    };
                    for (name, r, _) in attribute_spans(&xml[span.clone()]) {
                        if let Some((_, value)) = values.iter().find(|(key, value)| {
                            *key == name && attrs.iter().find(|(k, _)| k == name).and_then(|(_, v)| v.parse::<i64>().ok()) != Some(*value)
                        }) {
                            let r: Range<usize> = span.start + r.start..span.start + r.end;
                            out.push_str(&xml[pos..r.start]);
                            let _ = write!(out, "{value}");
                            pos = r.end;
                        }
                    }
                }
            }
            Event::End { .. } => {
                if xfrm_end == Some(path.len()) {
                    xfrm_end = None;
                }
                path.pop();
            }
            _ => {}
        }
    }
    out.push_str(&xml[pos..]);
}
