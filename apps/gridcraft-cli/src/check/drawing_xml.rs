//! Structural comparison of worksheet DrawingML, independent of the XLSX model projection.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use gridcraft_engine::model::Theme;
use quick_xml::{
    NsReader, XmlVersion,
    events::{BytesStart, Event},
    name::ResolveResult,
};

use super::drawing_vocab::{DML_ATTRIBUTES, DML_ELEMENTS, PRESET_GEOMETRY};
use super::{Category, Diffs, package, rels};

pub(super) const DML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
/// [MS-ODRAWXML] 2010 and 2014 drawing extensions: `a14:compatExt@spid` and `a16:creationId`
/// identify an object (its legacy shape and its creation), like `cNvPr@id`.
const A14: &str = "http://schemas.microsoft.com/office/drawing/2010/main";
const A16: &str = "http://schemas.microsoft.com/office/drawing/2014/main";
const CREATION_ID_URI: &str = "{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}";
const MAX_DEPTH: usize = 256;
const MAX_NODES: usize = 1_000_000;
const NAMES: [&str; 6] = ["drawingGeometry", "drawingFill", "drawingLine", "drawingEffects", "drawingText", "drawingOther"];
const GEOM: usize = 0;
const FILL: usize = 1;
const LINE: usize = 2;
const EFFECT: usize = 3;
const TEXT: usize = 4;
const OTHER: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Limit,
    Unreadable,
}

impl Status {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Limit => "package or XML limit",
            Self::Unreadable => "unreadable drawing markup",
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq)]
pub(super) struct Audit {
    pub(super) model_present: bool,
    pub(super) objects: usize,
    pub(super) skipped: Option<Status>,
    /// Uncapped property tallies; category examples still obey --max-report.
    pub(super) losses: [BTreeMap<String, usize>; 6],
}

impl Audit {
    pub(super) fn loss_json(&self) -> BTreeMap<&'static str, &BTreeMap<String, usize>> {
        NAMES.into_iter().zip(&self.losses).filter(|(_, losses)| !losses.is_empty()).collect()
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Node {
    pub(super) ns: String,
    pub(super) name: String,
    attrs: Vec<(String, String, String)>,
    pub(super) kids: Vec<Node>,
    text: String,
}

fn text(b: &[u8]) -> Result<&str, Status> {
    std::str::from_utf8(b).map_err(|_| Status::Unreadable)
}

fn namespace(r: ResolveResult<'_>) -> Result<&str, Status> {
    let s = match r {
        ResolveResult::Unbound => return Ok(""),
        ResolveResult::Bound(ns) => text(ns.into_inner())?,
        ResolveResult::Unknown(_) => return Err(Status::Unreadable),
    };
    // ECMA-376 Part 4 Annex B: corresponding Strict/Transitional namespace names.
    Ok(match s {
        "http://purl.oclc.org/ooxml/drawingml/spreadsheetDrawing" => XDR,
        "http://purl.oclc.org/ooxml/drawingml/main" => DML,
        "http://purl.oclc.org/ooxml/drawingml/chart" => "http://schemas.openxmlformats.org/drawingml/2006/chart",
        "http://purl.oclc.org/ooxml/drawingml/diagram" => "http://schemas.openxmlformats.org/drawingml/2006/diagram",
        "http://purl.oclc.org/ooxml/officeDocument/relationships" => REL,
        "http://purl.oclc.org/ooxml/spreadsheetml/main" => MAIN,
        s => s,
    })
}

impl Node {
    fn read(r: &NsReader<&[u8]>, e: &BytesStart<'_>) -> Result<Self, Status> {
        let (ns, name) = r.resolver().resolve_element(e.name());
        let mut node = Self { ns: namespace(ns)?.into(), name: text(name.as_ref())?.into(), ..Self::default() };
        for a in e.attributes() {
            let a = a.map_err(|_| Status::Unreadable)?;
            if a.key.as_ref() == b"xmlns" || a.key.as_ref().starts_with(b"xmlns:") {
                continue;
            }
            let (ns, name) = r.resolver().resolve_attribute(a.key);
            let (ns, name) = (namespace(ns)?, text(name.as_ref())?);
            if ns == REL
                || (ns.is_empty() && node.is(DML, &["stCxn", "endCxn"]) && name == "id")
                || (ns.is_empty() && node.name == "cNvPr" && name == "id")
                || (ns.is_empty() && node.is(A14, &["compatExt"]) && name == "spid")
            {
                continue;
            }
            let value = a.normalized_value(XmlVersion::Explicit1_0).map_err(|_| Status::Unreadable)?;
            if !ns.is_empty() || text_property(&node) || !default_attr(&node, name, &value) {
                node.attrs.push((ns.into(), name.into(), value.into_owned()));
            }
        }
        node.attrs.sort_unstable();
        Ok(node)
    }

    fn is(&self, ns: &str, names: &[&str]) -> bool {
        self.ns == ns && names.contains(&self.name.as_str())
    }
    pub(super) fn a(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(ns, k, _)| ns.is_empty() && k == name).map(|(_, _, v)| v.as_str())
    }
    fn child(&self, ns: &str, name: &str) -> Option<&Self> {
        self.kids.iter().find(|n| n.ns == ns && n.name == name)
    }
}

// ECMA-376 Part 1 Annex A.4.1 and §§20.1.7, 21.1.2.1 (explicit defaults only, not inheritance);
// for `pPr` and run properties, the values §21.1.2.2.7 and §21.1.2.3.9 say an omitted attribute implies.
fn default_attr(n: &Node, k: &str, v: &str) -> bool {
    if n.ns != DML && n.ns != XDR {
        return false;
    }
    let default = match (n.name.as_str(), k) {
        ("xfrm", "rot") | ("glow" | "outerShdw" | "innerShdw" | "blur", "rad" | "blurRad" | "dist" | "dir" | "kx" | "ky") => "0",
        ("xfrm", "flipH" | "flipV") | ("cNvPr", "hidden") | ("cNvSpPr", "txBox") | ("bodyPr", "upright") => "false",
        ("sp" | "cxnSp" | "pic" | "graphicFrame", "fPublished") => "false",
        ("pic", "macro") | ("cNvPr", "descr" | "title") => "",
        ("sp", "fLocksText") => "true",
        // Only the schema's attributes of each lock type default to false (Annex A.4.1).
        (
            "spLocks" | "cxnSpLocks" | "picLocks" | "grpSpLocks" | "graphicFrameLocks",
            "noGrp" | "noSelect" | "noChangeAspect" | "noMove" | "noResize",
        )
        | ("spLocks" | "cxnSpLocks" | "picLocks" | "grpSpLocks", "noRot")
        | ("spLocks" | "cxnSpLocks" | "picLocks", "noEditPoints" | "noAdjustHandles" | "noChangeArrowheads" | "noChangeShapeType")
        | ("spLocks", "noTextEdit")
        | ("picLocks", "noCrop")
        | ("grpSpLocks", "noUngrp")
        | ("graphicFrameLocks", "noDrilldown") => "false",
        // Part 1 §20.1.2.2.24 defines these even though the XSD makes them optional.
        ("ln", "cap") => "sq",
        ("ln", "cmpd") => "sng",
        ("ln", "w") => "0",
        // Part 1 §21.1.2.1.1: defaults on a present bodyPr, not on an absent text body.
        ("bodyPr", "anchorCtr" | "compatLnSpc" | "forceAA" | "fromWordArt" | "rtlCol" | "spcFirstLastPara") => "false",
        ("bodyPr", "anchor") => "t",
        ("bodyPr", "rot" | "spcCol") => "0",
        ("bodyPr", "numCol") => "1",
        ("bodyPr", "horzOverflow" | "vertOverflow") => "overflow",
        ("bodyPr", "vert") => "horz",
        ("bodyPr", "wrap") => "square",
        ("bodyPr", "bIns" | "tIns") => "45720",
        ("bodyPr", "lIns" | "rIns") => "91440",
        ("normAutofit", "fontScale") => "100%",
        ("normAutofit", "lnSpcReduction") => "0%",
        ("outerShdw", "rotWithShape") => "true",
        ("outerShdw", "algn") => "b",
        ("outerShdw", "sx" | "sy") => "100%",
        ("headEnd" | "tailEnd", "type") => "none",
        (_, "rtl") if paragraph_property(n) => "false",
        (_, "algn") if paragraph_property(n) => "l",
        (_, "marR") if paragraph_property(n) => "0",
        ("rPr" | "defRPr" | "endParaRPr", "b" | "i" | "kumimoji" | "noProof" | "normalizeH") => "false",
        ("rPr" | "defRPr" | "endParaRPr", "kern" | "spc") => "0",
        ("rPr" | "defRPr" | "endParaRPr", "u") => "none",
        ("rPr" | "defRPr" | "endParaRPr", "strike") => "noStrike",
        ("rPr" | "defRPr" | "endParaRPr", "cap") => "none",
        ("rPr" | "defRPr" | "endParaRPr", "dirty" | "smtClean") => "true",
        ("rPr" | "defRPr" | "endParaRPr", "err") => "false",
        ("rPr" | "defRPr" | "endParaRPr", "smtId") => "0",
        _ => return false,
    };
    match default {
        "true" => matches!(v, "1" | "true"),
        "false" => matches!(v, "0" | "false"),
        "100%" => pct(v) == Some(1.0),
        "0%" => pct(v) == Some(0.0),
        "0" | "1" | "45720" | "91440" => v.parse::<i64>().ok() == default.parse::<i64>().ok(),
        _ => v == default,
    }
}

const LIST_LEVELS: [&str; 9] = ["lvl1pPr", "lvl2pPr", "lvl3pPr", "lvl4pPr", "lvl5pPr", "lvl6pPr", "lvl7pPr", "lvl8pPr", "lvl9pPr"];

fn paragraph_property(n: &Node) -> bool {
    n.is(DML, &["pPr", "defPPr"]) || n.is(DML, &LIST_LEVELS)
}

fn text_property(n: &Node) -> bool {
    paragraph_property(n) || n.is(DML, &["rPr", "defRPr", "endParaRPr"])
}

/// Text attributes in effect from list and paragraph styles, the nearer declaration winning.
/// Paragraph and run attribute names don't overlap, so one map holds both.
type Declared = HashMap<String, String>;

/// `under` with the unqualified attributes of `n` and of its `defRPr` declared over it.
fn declared(under: &Declared, n: Option<&Node>) -> Declared {
    let mut out = under.clone();
    for n in n.into_iter().flat_map(|n| std::iter::once(n).chain(n.child(DML, "defRPr"))) {
        out.extend(n.attrs.iter().filter(|(ns, _, _)| ns.is_empty()).map(|(_, k, v)| (k.clone(), v.clone())));
    }
    out
}

/// Whether an explicit default for `k` overrides a style that makes it something else.
fn overrides(n: &Node, k: &str, inherited: &Declared) -> bool {
    inherited.get(k).is_some_and(|v| !default_attr(n, k, v))
}

fn normalize_text_attrs(n: &mut Node, inherited: &Declared) {
    // Inspect the raw style declarations before normalizing them: an explicit default only
    // matters where the style it would otherwise inherit from says something else.
    let mut attrs = std::mem::take(&mut n.attrs);
    attrs.retain(|(ns, k, v)| !ns.is_empty() || !default_attr(n, k, v) || overrides(n, k, inherited));
    n.attrs = attrs;
}

fn normalize_paragraph_props(n: &mut Node, inherited: &Declared) {
    normalize_text_attrs(n, inherited);
    if let Some(run) = n.kids.iter_mut().find(|r| r.is(DML, &["defRPr"])) {
        normalize_text_attrs(run, inherited);
    }
}

/// Normalizes the paragraph's text attributes; returns what its `pPr` inherits.
fn normalize_paragraph<'a>(n: &mut Node, base: &'a Declared, levels: &'a [Declared; 9]) -> &'a Declared {
    let ppr = n.child(DML, "pPr");
    // No level means level one. An invalid level selects no level-specific style.
    let inherited = match ppr.and_then(|p| p.a("lvl")) {
        None => &levels[0],
        Some(s) => s.trim().parse::<usize>().ok().and_then(|level| levels.get(level)).unwrap_or(base),
    };
    let paragraph = ppr.map(|p| declared(inherited, Some(p)));
    let run = paragraph.as_ref().unwrap_or(inherited);
    for child in &mut n.kids {
        if child.is(DML, &["pPr"]) {
            normalize_paragraph_props(child, inherited);
        } else if child.is(DML, &["endParaRPr"]) {
            normalize_text_attrs(child, run);
        } else if child.is(DML, &["r", "fld", "br"]) {
            let field = child.child(DML, "pPr").map(|p| declared(run, Some(p)));
            for props in &mut child.kids {
                if props.is(DML, &["pPr"]) {
                    normalize_paragraph_props(props, run);
                }
                if props.is(DML, &["rPr"]) {
                    normalize_text_attrs(props, field.as_ref().unwrap_or(run));
                }
            }
        }
    }
    inherited
}

fn parse(xml: &[u8], nodes: &mut usize) -> Result<Node, Status> {
    let mut r = NsReader::from_reader(xml);
    let mut stack = vec![Node::default()];
    loop {
        let event = r.read_event().map_err(|_| Status::Unreadable)?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                *nodes = nodes.checked_sub(1).ok_or(Status::Limit)?;
                if stack.len() > MAX_DEPTH {
                    return Err(Status::Limit);
                }
                let node = Node::read(&r, e)?;
                if matches!(event, Event::Start(_)) {
                    stack.push(node);
                } else if let Some(p) = stack.last_mut() {
                    p.kids.push(node);
                }
            }
            Event::End(_) => {
                let n = stack.pop().ok_or(Status::Unreadable)?;
                stack.last_mut().ok_or(Status::Unreadable)?.kids.push(n);
            }
            Event::Text(t) => {
                let t = t.xml10_content().map_err(|_| Status::Unreadable)?;
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&t);
                }
            }
            Event::CData(t) => {
                let t = t.xml10_content().map_err(|_| Status::Unreadable)?;
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(&t);
                }
            }
            Event::GeneralRef(t) => {
                let mut buf = [0; 4];
                let c = if let Some(c) = t.resolve_char_ref().map_err(|_| Status::Unreadable)? {
                    c.encode_utf8(&mut buf)
                } else {
                    quick_xml::escape::resolve_xml_entity(text(t.as_ref())?).ok_or(Status::Unreadable)?
                };
                if let Some(n) = stack.last_mut() {
                    n.text.push_str(c);
                }
            }
            Event::DocType(_) => return Err(Status::Unreadable),
            Event::Eof => {
                let mut root = stack.pop().ok_or(Status::Unreadable)?;
                return if stack.is_empty() && root.kids.len() == 1 { root.kids.pop().ok_or(Status::Unreadable) } else { Err(Status::Unreadable) };
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, Hash, PartialEq, Eq)]
pub(super) struct AnchorKey {
    /// A cell origin is stable across EMU conversion. Offsets only disambiguate when exact.
    cell: Option<(i64, i64)>,
    placement: [Option<i64>; 8],
    mode: String,
}

impl AnchorKey {
    fn read(n: &Node) -> Self {
        let marker = |side, name| n.child(XDR, side).and_then(|m| m.child(XDR, name)).and_then(|v| v.text.trim().parse().ok());
        let coords = |side, k| n.child(XDR, side).and_then(|m| m.a(k)).and_then(|v| v.parse().ok());
        let from = (marker("from", "row"), marker("from", "col"));
        let placement = if n.name == "absoluteAnchor" {
            [coords("pos", "x"), coords("pos", "y"), coords("ext", "cx"), coords("ext", "cy"), None, None, None, None]
        } else if n.name == "oneCellAnchor" {
            [from.0, from.1, marker("from", "rowOff"), marker("from", "colOff"), coords("ext", "cx"), coords("ext", "cy"), None, None]
        } else {
            [
                from.0,
                from.1,
                marker("from", "rowOff"),
                marker("from", "colOff"),
                marker("to", "row"),
                marker("to", "col"),
                marker("to", "rowOff"),
                marker("to", "colOff"),
            ]
        };
        let mode = match n.name.as_str() {
            "twoCellAnchor" => n.a("editAs").unwrap_or("twoCell"),
            "oneCellAnchor" => "oneCell",
            _ => "absolute",
        };
        Self { cell: from.0.zip(from.1), placement, mode: mode.into() }
    }
}

fn active(n: &Node) -> impl Iterator<Item = &Node> {
    n.kids.iter().flat_map(|k| {
        if k.is(MC, &["AlternateContent"]) {
            k.child(MC, "Choice").or_else(|| k.child(MC, "Fallback")).map_or(&[][..], |c| c.kids.as_slice())
        } else {
            std::slice::from_ref(k)
        }
    })
}
fn is_anchor(n: &Node) -> bool {
    n.is(XDR, &["absoluteAnchor", "oneCellAnchor", "twoCellAnchor"])
}
fn is_object(n: &Node) -> bool {
    n.is(XDR, &["sp", "pic", "cxnSp", "grpSp", "graphicFrame", "contentPart"])
}

pub(super) fn proxy_anchor(xml: &str) -> Option<AnchorKey> {
    let mut nodes = MAX_NODES;
    let n = parse(xml.as_bytes(), &mut nodes).ok()?;
    if is_anchor(&n) { Some(AnchorKey::read(&n)) } else { active(&n).find(|e| is_anchor(e)).map(AnchorKey::read) }
}

pub(super) fn pct(s: &str) -> Option<f64> {
    let p = if let Some(s) = s.strip_suffix('%') { s.parse::<f64>().ok()? / 100. } else { s.parse::<i32>().ok()? as f64 / 100_000. };
    p.is_finite().then_some(p)
}

fn creation_id_extension(n: &Node) -> bool {
    n.is(DML, &["ext"])
        && n.attrs.len() == 1
        && n.a("uri").is_some_and(|uri| uri.eq_ignore_ascii_case(CREATION_ID_URI))
        && n.text.trim().is_empty()
        && matches!(n.kids.as_slice(), [id] if id.is(A16, &["creationId"]) && id.kids.is_empty()
            && id.text.trim().is_empty() && id.attrs.iter().all(|(ns, k, _)| ns.is_empty() && k == "id"))
}

fn normalized(mut n: Node) -> Node {
    if !n.is(DML, &["t"]) && n.text.trim().is_empty() {
        n.text.clear();
    }
    n.kids = n
        .kids
        .into_iter()
        .filter_map(|child| {
            let child = normalized(child);
            let empty = child.attrs.is_empty() && child.kids.is_empty() && child.text.is_empty();
            let containers = ["extLst", "avLst", "lstStyle", "effectLst", "spLocks", "cxnSpLocks", "picLocks", "grpSpLocks", "graphicFrameLocks"];
            if (empty && child.is(DML, &containers)) || creation_id_extension(&child) { None } else { Some(child) }
        })
        .collect();
    n
}

#[derive(Debug, PartialEq, Eq)]
enum Value {
    Xml(Node),
    Number(usize),
    Color([u8; 3], u32),
    Kind,
}

#[derive(Debug, PartialEq, Eq)]
struct Property {
    key: &'static str,
    label: String,
    value: Value,
}

#[derive(Debug)]
struct Object {
    kind: String,
    anchor: AnchorKey,
    properties: [Vec<Property>; 6],
    members: Vec<Self>,
}

impl Object {
    fn add(&mut self, category: usize, key: &'static str, label: String, value: Value) {
        self.properties[category].push(Property { key, label, value });
    }
    fn node(&mut self, category: usize, key: &'static str, label: String, n: Node) {
        self.add(category, key, label, Value::Xml(normalized(n)));
    }
    fn count(&self) -> usize {
        1 + self.members.iter().map(Self::count).sum::<usize>()
    }
}

fn token<'a>(value: &'a str, vocabulary: &[&str]) -> &'a str {
    if vocabulary.binary_search(&value).is_ok() { value } else { "(other)" }
}

fn shape_props(o: &mut Object, n: Node, theme: &Theme) {
    if !n.attrs.is_empty() {
        o.node(OTHER, "spPr attributes", "spPr attributes".into(), Node { kids: vec![], ..n_without_kids(&n) });
    }
    for mut c in n.kids {
        if c.is(DML, &["prstGeom", "custGeom"]) {
            let label =
                if c.name == "prstGeom" { format!("preset {}", token(c.a("prst").unwrap_or(""), PRESET_GEOMETRY)) } else { "custom geometry".into() };
            if c.name == "prstGeom" {
                let mut rest = Vec::new();
                for a in std::mem::take(&mut c.kids) {
                    if a.is(DML, &["avLst"]) && a.kids.is_empty() && a.attrs.is_empty() {
                        continue;
                    }
                    if a.is(DML, &["avLst"]) {
                        o.node(GEOM, "adjustments", format!("{label} adjustments"), a);
                    } else {
                        rest.push(a);
                    }
                }
                c.kids = rest;
            }
            o.node(GEOM, "geometry", label, c);
        } else if c.is(DML, &["noFill", "solidFill", "gradFill", "pattFill", "blipFill", "grpFill"]) {
            fill(o, c, theme);
        } else if c.is(DML, &["ln"]) {
            line(o, c, theme);
        } else if c.is(DML, &["effectLst", "effectDag", "scene3d", "sp3d"]) {
            effects(o, c);
        } else if c.is(DML, &["xfrm"]) {
            // The model comparison owns position and rotation, but not imported flips on leaves.
            c.kids.retain(|n| !n.is(DML, &["off", "ext", "chOff", "chExt"]));
            c.attrs.retain(|(ns, k, _)| !(ns.is_empty() && k == "rot"));
            if !c.kids.is_empty() || !c.attrs.is_empty() {
                o.node(OTHER, "transform", "transform".into(), c);
            }
        } else {
            other(o, "spPr child", c);
        }
    }
}

fn n_without_kids(n: &Node) -> Node {
    Node { ns: n.ns.clone(), name: n.name.clone(), attrs: n.attrs.clone(), ..Node::default() }
}

fn fill(o: &mut Object, n: Node, theme: &Theme) {
    let label = n.name.clone();
    if n.name == "solidFill" {
        let color = color_value(n, theme);
        o.add(FILL, "fill", label, color);
    } else {
        o.add(FILL, "fill", label, Value::Kind);
    }
}

fn line(o: &mut Object, n: Node, theme: &Theme) {
    for (ns, k, v) in n.attrs {
        let key = if ns.is_empty() {
            match k.as_str() {
                "w" => "width",
                "cmpd" => "compound",
                "cap" => "cap",
                "algn" => "alignment",
                _ => "line attribute",
            }
        } else {
            "line attribute"
        };
        o.node(LINE, key, key.into(), Node { attrs: vec![(ns, k, v)], ..Node::default() });
    }
    for c in n.kids {
        let key = if c.ns == DML {
            match c.name.as_str() {
                "prstDash" | "custDash" => "dash",
                "round" | "bevel" | "miter" => "join",
                "headEnd" => "headEnd",
                "tailEnd" => "tailEnd",
                "noFill" | "solidFill" | "gradFill" | "pattFill" => "line fill",
                _ => "line child",
            }
        } else {
            "line child"
        };
        if c.is(DML, &["extLst"]) {
            other(o, "line extension", c);
        } else if c.is(DML, &["solidFill"]) {
            o.add(LINE, key, c.name.clone(), color_value(c, theme));
        } else {
            o.node(LINE, key, c.name.clone(), c);
        }
    }
}

fn effects(o: &mut Object, n: Node) {
    if n.name == "effectLst" && n.attrs.is_empty() {
        for c in n.kids {
            o.node(EFFECT, "effect", n_label(&c), c);
        }
    } else {
        o.node(EFFECT, "effect", n.name.clone(), n);
    }
}

fn other(o: &mut Object, key: &'static str, n: Node) {
    if n.name == "extLst" && (n.ns == DML || n.ns == XDR) {
        for c in n.kids {
            if creation_id_extension(&c) {
                continue;
            }
            if c.name == "ext"
                && let Some(uri) = c.a("uri")
            {
                // The URI can contain arbitrary workbook text. Compare it, never publish it.
                o.add(OTHER, "extension", "extension URI".into(), Value::Xml(Node { text: uri.into(), ..Node::default() }));
            } else {
                o.node(OTHER, key, n_label(&c), c);
            }
        }
    } else {
        o.node(OTHER, key, n_label(&n), n);
    }
}

// Extension elements can be workbook-authored. Do not copy their names into metadata.
fn n_label(n: &Node) -> String {
    if matches!(n.ns.as_str(), DML | XDR) { token(&n.name, DML_ELEMENTS).into() } else { "extension element".into() }
}

/// The model keeps only part of the first run's `rPr` (`ShapeFormat`: size, bold, italic, Latin
/// typeface, solid text fill, outline and shadow); the rest of it is measured here.
fn first_run(o: &mut Object, rpr: Node) {
    for (ns, k, v) in rpr.attrs {
        // A remaining explicit false differs from inheriting the local default, although
        // the reader's model stores false in both cases.
        if ns.is_empty() && (k == "sz" || (matches!(k.as_str(), "b" | "i") && !matches!(v.as_str(), "0" | "false"))) {
            continue;
        }
        let label = if ns.is_empty() { token(&k, DML_ATTRIBUTES) } else { "(other)" };
        o.node(TEXT, "first run", format!("first run {label}"), Node { attrs: vec![(ns, k, v)], ..Node::default() });
    }
    for mut c in rpr.kids {
        if c.is(DML, &["latin", "solidFill", "ln"]) {
            continue;
        }
        if c.is(DML, &["effectLst"]) {
            c.kids.retain(|e| !e.is(DML, &["outerShdw"]));
            if c.kids.is_empty() && c.attrs.is_empty() {
                continue;
            }
        }
        o.node(TEXT, "first run", format!("first run {}", n_label(&c)), c);
    }
}

fn text_body(o: &mut Object, n: Node) {
    let mut paragraphs = 0;
    let mut runs = 0;
    let mut selected_formatting_run = false;
    let list = n.child(DML, "lstStyle");
    let base = declared(&Declared::new(), list.and_then(|l| l.child(DML, "defPPr")));
    let levels = LIST_LEVELS.map(|name| declared(&base, list.and_then(|l| l.child(DML, name))));
    for mut c in n.kids {
        if c.is(DML, &["bodyPr"]) {
            for (ns, k, v) in c.attrs {
                let label = if ns.is_empty() { token(&k, DML_ATTRIBUTES) } else { "(other)" };
                o.node(TEXT, "body property", format!("bodyPr {label}"), Node { attrs: vec![(ns, k, v)], ..Node::default() });
            }
            for x in c.kids {
                if x.is(DML, &["scene3d", "sp3d"]) {
                    effects(o, x);
                } else if x.is(DML, &["extLst"]) {
                    other(o, "body extension", x);
                } else if !(x.is(DML, &["noAutofit"]) && x.attrs.is_empty() && x.kids.is_empty()) {
                    o.node(TEXT, "body child", n_label(&x), x);
                }
            }
        } else if c.is(DML, &["p"]) {
            paragraphs += 1;
            let inherited = normalize_paragraph(&mut c, &base, &levels);
            let mut para_runs = 0;
            for mut x in std::mem::take(&mut c.kids) {
                if x.is(DML, &["r", "fld", "br"]) {
                    if x.name != "br" {
                        runs += 1;
                        para_runs += 1;
                    }
                    if !selected_formatting_run
                        && x.name != "br"
                        && let Some(i) = x.kids.iter().position(|k| k.is(DML, &["rPr"]))
                    {
                        selected_formatting_run = true;
                        first_run(o, x.kids.remove(i));
                    }
                    x.kids.retain(|k| !k.is(DML, &["t"]));
                    // Keep a slot for every run after the first, even when it is unformatted:
                    // moving typography between runs is a loss, not a matching multiset.
                    if runs > 1 || x.name != "r" || !x.kids.is_empty() {
                        o.node(TEXT, "run properties", n_label(&x), x);
                    }
                } else if x.is(DML, &["pPr"]) {
                    // Paragraph alignment is already represented in the model's first paragraph.
                    if paragraphs == 1 && !overrides(&x, "algn", inherited) {
                        x.attrs.retain(|(ns, k, _)| !(ns.is_empty() && k == "algn"));
                    }
                    for p in std::mem::take(&mut x.kids) {
                        if p.is(
                            DML,
                            &["buClrTx", "buClr", "buSzTx", "buSzPct", "buSzPts", "buFontTx", "buFont", "buNone", "buAutoNum", "buChar", "buBlip"],
                        ) {
                            o.node(TEXT, "bullet", n_label(&p), p);
                        } else {
                            other(o, "paragraph child", p);
                        }
                    }
                    if !x.attrs.is_empty() {
                        other(o, "paragraph attributes", x);
                    }
                } else {
                    other(o, "paragraph child", x);
                }
            }
            o.add(TEXT, "runs per paragraph", "run count".into(), Value::Number(para_runs));
        } else if c.is(DML, &["lstStyle"]) {
            for props in &mut c.kids {
                if props.is(DML, &["defPPr"]) {
                    normalize_paragraph_props(props, &Declared::new());
                } else if props.is(DML, &LIST_LEVELS) {
                    normalize_paragraph_props(props, &base);
                }
            }
            if !c.kids.is_empty() || !c.attrs.is_empty() {
                other(o, "text-body child", c);
            }
        } else {
            other(o, "text-body child", c);
        }
    }
    o.add(TEXT, "paragraph count", "paragraph count".into(), Value::Number(paragraphs));
}

fn object(mut n: Node, anchor: AnchorKey, theme: &Theme) -> Object {
    let mut o = Object { kind: n.name.clone(), anchor, properties: Default::default(), members: vec![] };
    if !n.attrs.is_empty() {
        o.node(OTHER, "object attributes", "object attributes".into(), n_without_kids(&n));
    }
    for mut c in std::mem::take(&mut n.kids) {
        if is_object(&c) {
            o.members.push(object(c, AnchorKey::default(), theme));
        } else if c.is(XDR, &["spPr", "grpSpPr"]) {
            shape_props(&mut o, c, theme);
        } else if c.is(XDR, &["blipFill"]) {
            // The raster/link itself is measured in the model and relationship audit; inspect the wrapper's other content.
            o.add(FILL, "fill", c.name.clone(), Value::Kind);
            for x in c.kids {
                other(&mut o, "picture fill child", x);
            }
        } else if c.is(XDR, &["txBody"]) {
            text_body(&mut o, c);
        } else if c.is(XDR, &["style"]) {
            for x in c.kids {
                other(&mut o, "style child", x);
            }
        } else if c.is(XDR, &["xfrm"]) {
            c.kids.retain(|n| !n.is(DML, &["off", "ext", "chOff", "chExt"]));
            if !c.attrs.is_empty() || !c.kids.is_empty() {
                other(&mut o, "object child", c);
            }
        } else {
            other(&mut o, "object child", c);
        }
    }
    o
}

fn color_value(n: Node, theme: &Theme) -> Value {
    let rgba = n.kids.first().and_then(|c| super::drawing_color::resolve(c, theme));
    rgba.map_or_else(|| Value::Xml(normalized(n)), |(rgb, alpha)| Value::Color(rgb, alpha))
}

fn part_read(zip: &mut package::Zip<'_>, index: usize, budget: &mut u64) -> Result<Vec<u8>, Status> {
    package::read_zip_part_within(zip, index, budget).map_err(|e| match e {
        package::PartError::OverBudget => Status::Limit,
        package::PartError::Unreadable => Status::Unreadable,
    })
}

pub(super) struct DrawingPackage(Vec<(String, Vec<Object>)>);

pub(super) fn collect(bytes: &[u8], theme: &Theme, limits: rels::Limits) -> Result<DrawingPackage, Status> {
    let Some(mut z) = package::zip_package(bytes) else { return Err(Status::Unreadable) };
    if z.len() > limits.entries || z.len() > package::MAX_ENTRIES {
        return Err(Status::Limit);
    }
    let names = package::zip_names(&mut z);
    let by_key: HashMap<_, _> = names.iter().map(|(i, n)| (package::part_key(n), *i)).collect();
    let mut budget = limits.bytes;
    let mut work = limits.relationships;
    let mut children = |z: &mut package::Zip<'_>, source: &str, budget: &mut u64| {
        let Some(i) = by_key.get(&rels::rels_part_key(source)) else { return Ok(Vec::new()) };
        let data = part_read(z, *i, budget)?;
        let rels = rels::parse_rels(&data).map_err(|_| Status::Unreadable)?;
        work = work.checked_sub(rels.len()).ok_or(Status::Limit)?;
        Ok(rels)
    };
    let roots = children(&mut z, "", &mut budget)?;
    let wb = roots.iter().find(|r| !r.external && r.kind == "officeDocument").map_or_else(|| "xl/workbook.xml".into(), |r| part_key("", &r.target));
    let Some(i) = by_key.get(&wb) else {
        return Ok(DrawingPackage(vec![]));
    };
    let sheets = children(&mut z, &wb, &mut budget)?;
    let mut sheets_map = HashMap::new();
    for s in sheets.iter().filter(|r| !r.external && matches!(r.kind.as_str(), "worksheet" | "chartsheet" | "dialogsheet")) {
        let key = part_key(&wb, &s.target);
        let draws = children(&mut z, &key, &mut budget)?.into_iter().filter(|r| !r.external && r.kind == "drawing").collect::<Vec<_>>();
        if !draws.is_empty() {
            sheets_map.insert(s.id.as_str(), (key, draws));
        }
    }
    if sheets_map.is_empty() {
        return Ok(DrawingPackage(vec![]));
    }
    if limits.depth < 3 || sheets_map.len() > limits.owners {
        return Err(Status::Limit);
    }
    let wb_xml = part_read(&mut z, *i, &mut budget)?;
    let labels = references(&wb_xml, "sheet")?;
    let mut out = Vec::new();
    let mut owners = sheets_map.len();
    let mut nodes = MAX_NODES;
    for (id, name) in labels {
        let Some((key, draws)) = sheets_map.remove(id.as_str()) else { continue };
        let Some(i) = by_key.get(&key) else { return Err(Status::Unreadable) };
        let sheet_xml = part_read(&mut z, *i, &mut budget)?;
        let used = references(&sheet_xml, "drawing")?;
        let by_id: HashMap<_, _> = draws.iter().map(|r| (r.id.as_str(), r.target.as_str())).collect();
        let mut objects = Vec::new();
        for (id, _) in used {
            let Some(target) = by_id.get(id.as_str()) else { return Err(Status::Unreadable) };
            let Some(i) = by_key.get(&part_key(&key, target)) else { return Err(Status::Unreadable) };
            owners += 1;
            if owners > limits.owners {
                return Err(Status::Limit);
            }
            let data = part_read(&mut z, *i, &mut budget)?;
            objects.extend(drawing_objects_within(&data, theme, &mut nodes)?);
        }
        if !objects.is_empty() {
            out.push((name, objects));
        }
    }
    Ok(DrawingPackage(out))
}

fn part_key(source: &str, target: &str) -> String {
    package::part_key(&package::resolve_target(source.rsplit_once('/').map_or("", |(d, _)| d), target))
}

fn references(xml: &[u8], tag: &str) -> Result<Vec<(String, String)>, Status> {
    let mut r = NsReader::from_reader(xml);
    let mut depth = 0usize;
    let mut out = Vec::new();
    loop {
        let e = r.read_event().map_err(|_| Status::Unreadable)?;
        match &e {
            Event::Start(n) | Event::Empty(n) => {
                if depth >= MAX_DEPTH {
                    return Err(Status::Limit);
                }
                if n.local_name().as_ref() == tag.as_bytes() && namespace(r.resolver().resolve_element(n.name()).0)? == MAIN {
                    let mut id = None;
                    let mut name = String::new();
                    for a in n.attributes() {
                        let a = a.map_err(|_| Status::Unreadable)?;
                        let (ns, k) = r.resolver().resolve_attribute(a.key);
                        if k.as_ref() == b"id" && namespace(ns)? == REL {
                            id = Some(a.normalized_value(XmlVersion::Explicit1_0).map_err(|_| Status::Unreadable)?.into_owned());
                        } else if a.key.as_ref() == b"name" {
                            name = a.normalized_value(XmlVersion::Explicit1_0).map_err(|_| Status::Unreadable)?.into_owned();
                        }
                    }
                    if let Some(id) = id {
                        out.push((id, name));
                    }
                }
                depth += usize::from(matches!(e, Event::Start(_)));
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or(Status::Unreadable)?,
            Event::Eof => return if depth == 0 { Ok(out) } else { Err(Status::Unreadable) },
            _ => {}
        }
    }
}

fn drawing_objects_within(xml: &[u8], theme: &Theme, nodes: &mut usize) -> Result<Vec<Object>, Status> {
    let root = parse(xml, nodes)?;
    if !root.is(XDR, &["wsDr"]) {
        return Err(Status::Unreadable);
    }
    let mut objects = Vec::new();
    for n in root.kids {
        let anchors = if n.is(MC, &["AlternateContent"]) {
            n.kids.into_iter().find(|c| c.is(MC, &["Choice", "Fallback"])).map_or_else(Vec::new, |c| c.kids)
        } else {
            vec![n]
        };
        for a in anchors.into_iter().filter(is_anchor) {
            let key = AnchorKey::read(&a);
            for n in a.kids {
                if is_object(&n) {
                    objects.push(object(n, key.clone(), theme));
                } else if n.is(MC, &["AlternateContent"])
                    && let Some(c) = n.kids.into_iter().find(|c| c.is(MC, &["Choice", "Fallback"]))
                {
                    objects.extend(c.kids.into_iter().filter(is_object).map(|n| object(n, key.clone(), theme)));
                }
            }
        }
    }
    Ok(objects)
}

#[cfg(test)]
fn drawing_objects(xml: &[u8], theme: &Theme) -> Result<Vec<Object>, Status> {
    let mut nodes = MAX_NODES;
    drawing_objects_within(xml, theme, &mut nodes)
}

pub(super) fn compare(a: DrawingPackage, b: DrawingPackage, max: usize) -> (Audit, Vec<Category>) {
    let mut audit = Audit::default();
    let mut diffs = NAMES.map(|n| Diffs::new(n, max));
    // Only drawing-bearing sheets occur here, so don't pair across different sheet names.
    let mut remaining: BTreeMap<_, _> = b.0.iter().map(|(s, os)| (s.to_lowercase(), (s, os))).collect();
    for (name, os) in &a.0 {
        let after = remaining.remove(&name.to_lowercase()).map_or(&[][..], |(_, v)| v.as_slice());
        audit.objects += os.iter().map(Object::count).sum::<usize>().max(after.iter().map(Object::count).sum());
        compare_objects(os, after, name, &mut diffs, &mut audit.losses);
    }
    for (_, (name, os)) in remaining {
        audit.objects += os.iter().map(Object::count).sum::<usize>();
        compare_objects(&[], os, name, &mut diffs, &mut audit.losses);
    }
    if audit.objects == 0 {
        return (audit, vec![]);
    }
    (audit, diffs.into_iter().map(Diffs::done).collect())
}

fn compare_objects(a: &[Object], b: &[Object], sheet: &str, diffs: &mut [Diffs; 6], losses: &mut [BTreeMap<String, usize>; 6]) {
    let mut pairs = vec![None; a.len()];
    let mut used = BTreeSet::new();
    // Reserve all exact matches before trying cell origin and finally order within kind.
    fn pair<K: std::hash::Hash + Eq>(
        a: &[Object],
        b: &[Object],
        pairs: &mut [Option<usize>],
        used: &mut BTreeSet<usize>,
        key: impl Fn(&Object) -> K,
    ) {
        let mut slots = HashMap::<K, VecDeque<usize>>::new();
        for (j, o) in b.iter().enumerate().filter(|(j, _)| !used.contains(j)) {
            slots.entry(key(o)).or_default().push_back(j);
        }
        for (o, p) in a.iter().zip(pairs).filter(|(_, p)| p.is_none()) {
            if let Some(j) = slots.get_mut(&key(o)).and_then(VecDeque::pop_front) {
                *p = Some(j);
                used.insert(j);
            }
        }
    }
    pair(a, b, &mut pairs, &mut used, |o| (o.kind.clone(), o.anchor.clone()));
    pair(a, b, &mut pairs, &mut used, |o| (o.kind.clone(), o.anchor.cell));
    pair(a, b, &mut pairs, &mut used, |o| o.kind.clone());
    for (i, (o, p)) in a.iter().zip(pairs).enumerate() {
        diff_object(Some(o), p.map(|j| &b[j]), sheet, i, diffs, losses);
    }
    for (i, o) in b.iter().enumerate().filter(|(j, _)| !used.contains(j)) {
        diff_object(None, Some(o), sheet, i, diffs, losses);
    }
}

fn diff_object(a: Option<&Object>, b: Option<&Object>, sheet: &str, i: usize, diffs: &mut [Diffs; 6], losses: &mut [BTreeMap<String, usize>; 6]) {
    for j in 0..NAMES.len() {
        let a = a.map_or(&[][..], |o| o.properties[j].as_slice());
        let b = b.map_or(&[][..], |o| o.properties[j].as_slice());
        if a == b {
            continue;
        }
        let mut after: HashMap<_, VecDeque<_>> = HashMap::new();
        for (k, p) in b.iter().enumerate() {
            after.entry((p.key, &p.label)).or_default().push_back(k);
        }
        let mut unmatched = Vec::new();
        let mut used = BTreeSet::new();
        // First align like properties by label so losing one effect doesn't shift its siblings.
        for p in a {
            if let Some(k) = after.get_mut(&(p.key, &p.label)).and_then(VecDeque::pop_front) {
                used.insert(k);
                if p != &b[k] {
                    difference(&mut diffs[j], &mut losses[j], sheet, i, Some(p), Some(&b[k]));
                }
            } else {
                unmatched.push(p);
            }
        }
        let mut by_key = HashMap::<_, VecDeque<usize>>::new();
        for (k, p) in b.iter().enumerate().filter(|(k, _)| !used.contains(k)) {
            by_key.entry(p.key).or_default().push_back(k);
        }
        for p in unmatched {
            let k = by_key.get_mut(p.key).and_then(VecDeque::pop_front);
            if let Some(k) = k {
                used.insert(k);
            }
            difference(&mut diffs[j], &mut losses[j], sheet, i, Some(p), k.map(|k| &b[k]));
        }
        for (_, p) in b.iter().enumerate().filter(|(k, _)| !used.contains(k)) {
            difference(&mut diffs[j], &mut losses[j], sheet, i, None, Some(p));
        }
    }
    let kids_a = a.map_or(&[][..], |o| o.members.as_slice());
    let kids_b = b.map_or(&[][..], |o| o.members.as_slice());
    if !(kids_a.is_empty() && kids_b.is_empty()) {
        compare_objects(kids_a, kids_b, &format!("{sheet} object {}", i + 1), diffs, losses);
    }
}

fn difference(d: &mut Diffs, losses: &mut BTreeMap<String, usize>, sheet: &str, i: usize, a: Option<&Property>, b: Option<&Property>) {
    if let Some(p) = a {
        *losses.entry(p.label.clone()).or_default() += 1;
    }
    d.push(|| match (a, b) {
        (Some(a), Some(b)) if a.label != b.label => format!("{sheet} object {}: {} → {}", i + 1, a.label, b.label),
        (Some(a), Some(_)) => format!("{sheet} object {}: changed {}", i + 1, a.label),
        (Some(a), None) => format!("{sheet} object {}: lost {}", i + 1, a.label),
        (None, Some(b)) => format!("{sheet} object {}: gained {}", i + 1, b.label),
        (None, None) => String::new(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(sp_pr: &str, body: &str, extra: &str) -> DrawingPackage {
        let xml = format!(
            r#"<x:wsDr xmlns:x="{XDR}" xmlns:a="{DML}"><x:twoCellAnchor><x:sp><x:spPr>{sp_pr}</x:spPr>{body}{extra}</x:sp></x:twoCellAnchor></x:wsDr>"#
        );
        DrawingPackage(vec![("Drawn".into(), drawing_objects(xml.as_bytes(), &Theme::default()).unwrap())])
    }

    fn changed(a: DrawingPackage, b: DrawingPackage, category: usize, key: &str) {
        let (audit, cats) = compare(a, b, 1);
        assert_eq!(cats.iter().filter(|c| c.diffs != 0).map(|c| c.name).collect::<Vec<_>>(), [NAMES[category]]);
        assert!(audit.losses[category].contains_key(key), "{:?}", audit.losses[category]);
    }

    #[test]
    fn x98_geometry_distinguishes_preset_and_adjustments() {
        changed(drawing(r#"<a:prstGeom prst="star5"/>"#, "", ""), drawing(r#"<a:prstGeom prst="rect"/>"#, "", ""), GEOM, "preset star5");
        changed(
            drawing(r#"<a:prstGeom prst="star5"><a:avLst><a:gd name="adj" fmla="val 12000"/></a:avLst></a:prstGeom>"#, "", ""),
            drawing(r#"<a:prstGeom prst="star5"><a:avLst/></a:prstGeom>"#, "", ""),
            GEOM,
            "preset star5 adjustments",
        );
    }

    #[test]
    fn x98_fill_tracks_kind_and_resolved_color() {
        let tint = r#"<a:solidFill><a:srgbClr val="00FF00"><a:tint val="50%"/></a:srgbClr></a:solidFill>"#;
        let baked = r#"<a:solidFill><a:srgbClr val="BCFFBC"/></a:solidFill>"#;
        assert!(compare(drawing(tint, "", ""), drawing(baked, "", ""), 1).1.iter().all(|c| c.diffs == 0));
        changed(drawing(tint, "", ""), drawing(r#"<a:solidFill><a:srgbClr val="00FF00"/></a:solidFill>"#, "", ""), FILL, "solidFill");
        changed(drawing("<a:gradFill/>", "", ""), drawing("<a:noFill/>", "", ""), FILL, "gradFill");
    }

    #[test]
    fn x98_line_tracks_dash_and_ends() {
        changed(
            drawing(r#"<a:ln w="20000"><a:prstDash val="dot"/><a:headEnd type="triangle"/></a:ln>"#, "", ""),
            drawing(r#"<a:ln w="20000"><a:prstDash val="solid"/><a:headEnd/></a:ln>"#, "", ""),
            LINE,
            "prstDash",
        );
        assert!(
            compare(drawing(r#"<a:ln><a:tailEnd type="none"/></a:ln>"#, "", ""), drawing("<a:ln><a:tailEnd/></a:ln>", "", ""), 1)
                .1
                .iter()
                .all(|c| c.diffs == 0)
        );
    }

    #[test]
    fn x98_effects_track_effects_inside_the_list() {
        changed(
            drawing(r#"<a:effectLst><a:glow rad="20000"><a:srgbClr val="133456"/></a:glow></a:effectLst>"#, "", ""),
            drawing("<a:effectLst/>", "", ""),
            EFFECT,
            "glow",
        );
    }

    #[test]
    fn x98_text_tracks_later_runs_and_body_properties() {
        let body = |vert, bold| {
            format!(
                r#"<x:txBody><a:bodyPr vert="{vert}"/><a:p><a:r><a:rPr b="1"/><a:t>Hello</a:t></a:r><a:r><a:rPr b="{bold}"/><a:t>there</a:t></a:r></a:p></x:txBody>"#
            )
        };
        changed(drawing("", &body("vert", "1"), ""), drawing("", &body("vert", "0"), ""), TEXT, "r");
        changed(drawing("", &body("vert", "1"), ""), drawing("", &body("horz", "1"), ""), TEXT, "bodyPr vert");
    }

    #[test]
    fn x98_text_measures_the_first_run_beyond_the_model() {
        let body = |rpr| format!(r#"<x:txBody><a:bodyPr/><a:p><a:r><a:rPr {rpr}/><a:t>Hello</a:t></a:r></a:p></x:txBody>"#);
        changed(drawing("", &body(r#"b="1" u="sng""#), ""), drawing("", &body(r#"b="1""#), ""), TEXT, "first run u");
        // Size and weight belong to the model comparison.
        assert!(compare(drawing("", &body(r#"sz="1200""#), ""), drawing("", &body(r#"sz="1400" b="1""#), ""), 1).1.iter().all(|c| c.diffs == 0));
    }

    #[test]
    fn x98_object_ids_and_implied_defaults_are_not_losses() {
        let nv = |exts: &str, locks: &str| {
            format!(r#"<x:nvSpPr><x:cNvPr id="1" name="Box"><a:extLst>{exts}</a:extLst></x:cNvPr><x:cNvSpPr>{locks}</x:cNvSpPr></x:nvSpPr>"#)
        };
        let created = format!(r#"<a:ext uri="{{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}}"><a16:creationId xmlns:a16="{A16}" id="{{6A}}"/></a:ext>"#);
        let compat =
            |spid| format!(r#"<a:ext uri="{{63B3BB69-23CF-44E3-9099-C40C66FF867C}}"><a14:compatExt xmlns:a14="{A14}" spid="{spid}"/></a:ext>"#);
        let body = |ppr, rpr| {
            format!(r#"<x:txBody><a:bodyPr/><a:p><a:pPr {ppr}/><a:r><a:t>a</a:t></a:r><a:r><a:rPr {rpr}/><a:t>b</a:t></a:r></a:p></x:txBody>"#)
        };
        let source = || {
            let ids = nv(&format!("{created}{}", compat("_x0000_s1025")), r#"<a:spLocks noGrp="0"/>"#);
            drawing("", &body(r#"algn="l" rtl="0""#, r#"u="none" strike="noStrike" i="0""#), &ids)
        };
        let saved = drawing("", &body("", ""), &nv(&compat("_x0000_s63489"), ""));
        assert!(compare(source(), saved, 1).1.iter().all(|c| c.diffs == 0));
        // Losing the control link or a real lock is still a loss.
        changed(source(), drawing("", &body("", ""), &nv("", "")), OTHER, "nvSpPr");
        let locked = drawing("", &body("", ""), &nv(&compat("_x0000_s9"), r#"<a:spLocks noGrp="1"/>"#));
        changed(locked, drawing("", &body("", ""), &nv(&compat("_x0000_s9"), "")), OTHER, "nvSpPr");
    }

    #[test]
    fn x98_text_defaults_do_not_hide_local_overrides() {
        let body = |ppr, first, later| {
            format!(
                r#"<x:txBody><a:bodyPr/><a:lstStyle><a:defPPr rtl="1"><a:defRPr b="1"/></a:defPPr></a:lstStyle><a:p><a:pPr {ppr}><a:defRPr i="1" u="sng"/></a:pPr><a:r><a:rPr {first}/><a:t>a</a:t></a:r><a:r><a:rPr {later}/><a:t>b</a:t></a:r></a:p></x:txBody>"#
            )
        };
        changed(drawing("", &body("", "", r#"b="0" i="0""#), ""), drawing("", &body("", "", ""), ""), TEXT, "r");
        changed(drawing("", &body("", r#"b="0" u="none""#, ""), ""), drawing("", &body("", "", ""), ""), TEXT, "first run b");
        changed(drawing("", &body(r#"rtl="0""#, "", ""), ""), drawing("", &body("", "", ""), ""), OTHER, "pPr");
    }

    #[test]
    fn x98_text_defaults_count_only_against_the_nearest_style_value() {
        let body = |list: &str, ppr: &str, later: &str| {
            format!(
                r#"<x:txBody><a:bodyPr/><a:lstStyle>{list}</a:lstStyle><a:p><a:pPr {ppr}/><a:r><a:t>a</a:t></a:r><a:r><a:rPr {later}/><a:t>b</a:t></a:r></a:p></x:txBody>"#
            )
        };
        let same = |a: String, b: String| assert!(compare(drawing("", &a, ""), drawing("", &b, ""), 1).1.iter().all(|c| c.diffs == 0), "{a}");
        // A style that itself says the default leaves an explicit default with nothing to override.
        let office = r#"<a:lvl1pPr algn="l" rtl="0"><a:defRPr b="0" kern="0"/></a:lvl1pPr>"#;
        same(body(office, r#"rtl="0""#, r#"b="0""#), body(office, "", ""));
        // The level nearer the paragraph wins over the list default.
        let nearer = r#"<a:defPPr><a:defRPr b="1"/></a:defPPr><a:lvl1pPr><a:defRPr b="0"/></a:lvl1pPr>"#;
        same(body(nearer, "", r#"b="0""#), body(nearer, "", ""));
        // The paragraph's level selects its list level.
        let second = r#"<a:lvl2pPr><a:defRPr b="1"/></a:lvl2pPr>"#;
        same(body(second, "", r#"b="0""#), body(second, "", ""));
        // (The unformatted first run leaves this as the run the model's format comes from.)
        changed(drawing("", &body(second, r#"lvl="1""#, r#"b="0""#), ""), drawing("", &body(second, r#"lvl="1""#, ""), ""), TEXT, "first run b");
    }

    #[test]
    fn x98_invalid_list_levels_do_not_select_level_one() {
        let body = |level, attrs| {
            format!(
                r#"<x:txBody><a:bodyPr/><a:lstStyle><a:defPPr><a:defRPr b="1"/></a:defPPr><a:lvl1pPr><a:defRPr b="0"/></a:lvl1pPr></a:lstStyle><a:p><a:pPr {level}/><a:r><a:rPr {attrs}/><a:t>a</a:t></a:r></a:p></x:txBody>"#
            )
        };
        for level in [r#"lvl="9""#, r#"lvl="-1""#] {
            changed(drawing("", &body(level, r#"b="0""#), ""), drawing("", &body(level, ""), ""), TEXT, "first run b");
        }
        assert!(compare(drawing("", &body("", r#"b="0""#), ""), drawing("", &body("", ""), ""), 1).1.iter().all(|c| c.diffs == 0));
    }

    #[test]
    fn x98_field_paragraph_defaults_override_the_enclosing_paragraph() {
        let body = |field| {
            format!(
                r#"<x:txBody><a:bodyPr/><a:p><a:pPr rtl="1"><a:defRPr b="1"/></a:pPr><a:fld id="{{6A}}"><a:rPr b="0"/><a:pPr {field}><a:defRPr b="0"/></a:pPr><a:t>a</a:t></a:fld></a:p></x:txBody>"#
            )
        };
        changed(drawing("", &body(r#"rtl="0""#), ""), drawing("", &body(""), ""), TEXT, "fld");
    }

    #[test]
    fn x98_text_inheritance_takes_the_nearest_value_and_reads_lvl_as_an_int() {
        let differs = |a: String, b: String| compare(drawing("", &a, ""), drawing("", &b, ""), 1).1.iter().any(|c| c.diffs != 0);
        // Level one says bold; the paragraph, then the field, may restate it.
        let body = |para: &str, kid: &str, own: &str, b: &str| {
            format!(
                r#"<x:txBody><a:bodyPr/><a:lstStyle><a:lvl1pPr><a:defRPr b="1"/></a:lvl1pPr></a:lstStyle><a:p><a:pPr><a:defRPr b="{para}"/></a:pPr><a:{kid}><a:rPr {b}/>{own}<a:t>a</a:t></a:{kid}></a:p></x:txBody>"#
            )
        };
        let fld = r#"fld id="{6A}""#;
        let cases = [
            (fld, "0", r#"<a:pPr><a:defRPr b="1"/></a:pPr>"#, true),
            (fld, "1", r#"<a:pPr><a:defRPr b="0"/></a:pPr>"#, false),
            // A field pPr that doesn't restate the property leaves the paragraph's value.
            (fld, "0", r#"<a:pPr algn="l"/>"#, false),
            (fld, "1", r#"<a:pPr algn="l"/>"#, true),
            // A field without its own pPr is a run.
            (fld, "0", "", false),
            (fld, "1", "", true),
            ("r", "0", "", false),
            ("r", "1", "", true),
        ];
        for (kid, para, own, counted) in cases {
            let kid_close = kid.split(' ').next().unwrap();
            let at = |b: &str| body(para, kid, own, b).replace(&format!("</a:{kid}>"), &format!("</a:{kid_close}>"));
            assert_eq!(differs(at(r#"b="0""#), at("")), counted, "{kid} {para} {own}");
        }
        // `lvl` is an xsd:int 0..8: zero and omitted pick level one; anything else picks none.
        let level = |lvl: &str, b: &str| {
            format!(
                r#"<x:txBody><a:bodyPr/><a:lstStyle><a:defPPr><a:defRPr b="1"/></a:defPPr><a:lvl1pPr><a:defRPr b="0"/></a:lvl1pPr></a:lstStyle><a:p><a:pPr {lvl}/><a:r><a:rPr {b}/><a:t>a</a:t></a:r></a:p></x:txBody>"#
            )
        };
        for (lvl, counted) in
            [("", false), (r#"lvl="0""#, false), (r#"lvl=" 0 ""#, false), (r#"lvl="""#, true), (r#"lvl="x""#, true), (r#"lvl="1.0""#, true)]
        {
            assert_eq!(differs(level(lvl, r#"b="0""#), level(lvl, "")), counted, "{lvl}");
        }
    }

    #[test]
    fn x98_first_formatting_run_can_follow_unformatted_runs_and_be_a_field() {
        let body = |attrs| {
            format!(
                r#"<x:txBody><a:bodyPr/><a:p><a:r><a:t>a</a:t></a:r></a:p><a:p><a:fld id="{{6A}}"><a:rPr {attrs}/><a:t>b</a:t></a:fld></a:p></x:txBody>"#
            )
        };
        let a = || drawing("", &body(r#"sz="1200" u="sng""#), "");
        assert!(compare(a(), drawing("", &body(r#"sz="1400" u="sng""#), ""), 1).1.iter().all(|c| c.diffs == 0));
        changed(a(), drawing("", &body(r#"sz="1200""#), ""), TEXT, "first run u");
    }

    #[test]
    fn x98_id_only_extensions_do_not_hide_other_metadata() {
        let creation = |uri: &str| format!(r#"<a:ext uri="{uri}"><a16:creationId xmlns:a16="{A16}" id="{{6A}}"/></a:ext>"#);
        let direct = |ext: &str| drawing("", "", &format!("<x:extLst>{ext}</x:extLst>"));
        assert!(compare(direct(&creation("{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}")), drawing("", "", ""), 1).1.iter().all(|c| c.diffs == 0));
        let nested = |ext: &str, lock: &str| drawing("", "", &format!("<x:nvSpPr><a:extLst>{ext}</a:extLst>{lock}</x:nvSpPr>"));
        changed(nested(&creation("other-extension"), ""), nested("", ""), OTHER, "nvSpPr");
        changed(nested("", r#"<a:spLocks opaque="0"/>"#), nested("", ""), OTHER, "nvSpPr");
    }

    #[test]
    fn x98_other_compares_extension_uris_without_reporting_their_values() {
        let extra = |v| format!("<x:extLst><a:ext uri=\"{v}\"/></x:extLst>");
        changed(drawing("", "", &extra("synthetic-one")), drawing("", "", &extra("synthetic-two")), OTHER, "extension URI");
    }

    #[test]
    fn x98_markup_ignores_renumbering_and_reports_limits_without_a_score() {
        let xml = |id, rel, prefix| {
            format!(
                r#"<{prefix}:wsDr xmlns:{prefix}="{XDR}" xmlns:r="{REL}"><{prefix}:twoCellAnchor><{prefix}:pic><{prefix}:nvPicPr><{prefix}:cNvPr id="{id}" r:id="{rel}"/></{prefix}:nvPicPr></{prefix}:pic></{prefix}:twoCellAnchor></{prefix}:wsDr>"#
            )
        };
        let read = |xml: String| DrawingPackage(vec![("Drawn".into(), drawing_objects(xml.as_bytes(), &Theme::default()).unwrap())]);
        assert!(compare(read(xml(1, "rId1", "x")), read(xml(30, "rId9", "d")), 1).1.iter().all(|c| c.diffs == 0));
        let nested = format!("{}{}", "<n>".repeat(MAX_DEPTH + 1), "</n>".repeat(MAX_DEPTH + 1));
        let mut nodes = MAX_NODES;
        assert_eq!(parse(nested.as_bytes(), &mut nodes).unwrap_err(), Status::Limit);
    }
}
