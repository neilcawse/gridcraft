//! The relationships a package keeps, grouped by the chain of parts that owns them.
//!
//! A round trip is compared owner by owner: a sheet with the sheet of the same name, its drawing
//! with the drawing it came back as. Losing one of four drawings is as visible as losing all of
//! them, which a count of kinds over the whole package can't show.

use std::collections::VecDeque;

use super::package::{
    MAX_ENTRIES, PartError, Zip, attr, holds_something, part_key, read_zip_part, read_zip_part_within, resolve_target, xml_elements, zip_names,
};
use super::{BTreeMap, BTreeSet, Cursor, HashMap, HashSet};

/// The calculation chain is the only kind Excel can always rebuild when it is absent.
const REBUILT_KIND: &str = "calcchain";

/// Kinds whose number per owner is compared. Each relationship of these kinds is one part that
/// GridCraft writes once per object (a chart, a table, a pivot table, a sheet that isn't a
/// worksheet), so fewer after a save means an object was dropped. Every other kind only has to be
/// present at its owner: images and hyperlinks are shared when equal, pivot caches are merged,
/// and the numbers differ without anything being lost. Worksheets are compared cell by cell.
const COUNTED_KINDS: [&str; 8] = ["chart", "chartsheet", "diagramdrawing", "dialogsheet", "pivottable", "table", "xlintlmacrosheet", "xlmacrosheet"];

/// What the relationship check of one package may spend before it gives up. A check that gave up
/// has listed only the relationships it reached: what it lists can't be compared, as a
/// relationship it never reached is neither kept nor lost. It says which limit it stopped at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// The deepest chain of owners followed from the package root.
    pub depth: usize,
    /// Most relationships looked at in one package, over all owners.
    pub relationships: usize,
    /// Most entries in the zip package.
    pub entries: usize,
    /// Most owners followed (a part reached through two chains of owners is two).
    pub owners: usize,
    /// Decompressed bytes that comparing one package's relationships may read in total: the
    /// relationship parts themselves and the targets whose content is checked.
    pub bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { depth: 12, relationships: 5_000_000, entries: MAX_ENTRIES, owners: MAX_ENTRIES, bytes: 512 * 1024 * 1024 }
    }
}

/// Owners, by the folded kind that leads to them, whose every relationship is explicit: the
/// DrawingML parts of a drawing and a chart name each part they use by its relationship id
/// (`r:embed`, `r:link`, `r:id`), except where a specification delegates the reference to
/// another part. An unnamed relationship may be dropped (ECMA-376 Part 1, §9.2).
const EXPLICIT_OWNERS: [&str; 2] = ["drawing", "chart"];

/// The relationship kinds of the parts a workbook lists as its sheets.
const SHEET_KINDS: [&str; 5] = ["worksheet", "chartsheet", "dialogsheet", "xlmacrosheet", "xlintlmacrosheet"];

/// A relationship kind with case and the `-`/`_` separators dropped, so that the Strict OOXML
/// spelling of a type (`extendedProperties`, `customProperties`) and the transitional one
/// (`extended-properties`, `custom-properties`) name the same kind.
pub(super) fn fold_kind(kind: &str) -> String {
    kind.chars().filter(|c| !matches!(c, '-' | '_')).flat_map(char::to_lowercase).collect()
}

/// The relationships of a package, by owner.
///
/// An owner is a chain of segments from the package root: `[]` is the package itself,
/// `[officedocument]` the workbook part, `[officedocument, sheet "Data", drawing]` the drawing of
/// the sheet named Data. A segment is the folded kind of the relationship that leads to the part
/// (or `sheet "name"` for the parts the workbook lists as sheets); parts of one kind under one
/// owner share a segment, so their relationships are added up.
#[derive(Debug, Default)]
pub(super) struct RelTree {
    /// Owner → folded kind → number of relationships of that kind.
    owners: BTreeMap<Vec<String>, BTreeMap<String, usize>>,
    /// Every owner some relationship leads to, whether or not it has relationships itself.
    reached: BTreeSet<Vec<String>>,
    /// Folded kind → the kind as first written.
    labels: HashMap<String, String>,
    /// Whether every definition grouped under an owner explicitly requests a refresh on open.
    refreshing_caches: BTreeMap<Vec<String>, bool>,
}

/// One relationship of a rels part.
pub(super) struct Rel {
    pub(super) id: String,
    /// Last segment of the type URI as written.
    pub(super) kind: String,
    pub(super) target: String,
    pub(super) external: bool,
}

/// A part still to follow: its owner, its name, and the parts it was reached through.
struct Pending {
    path: Vec<String>,
    source: String,
    chain: Vec<String>,
}

/// The key of the rels part of `source` (the package for ""), e.g. `xl/_rels/workbook.xml.rels`.
pub(super) fn rels_part_key(source: &str) -> String {
    match source.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None if source.is_empty() => "_rels/.rels".to_string(),
        None => format!("_rels/{source}.rels"),
    }
}

/// The directory of a part, empty for the package.
fn part_dir(source: &str) -> &str {
    source.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn rels_of(zip: &mut Zip<'_>, (index, name): &(usize, String)) -> Vec<Rel> {
    read_zip_part(zip, *index, name).map(|xml| rels_in(&xml)).unwrap_or_default()
}

/// The relationships a rels part's XML lists.
fn rels_in(xml: &[u8]) -> Vec<Rel> {
    parse_rels(xml).unwrap_or_default()
}

pub(super) fn parse_rels(xml: &[u8]) -> Result<Vec<Rel>, String> {
    let els = xml_elements(xml)?;
    Ok(els
        .iter()
        .filter(|(el, _)| el == "Relationship")
        .filter_map(|(_, attrs)| {
            let kind = attr(attrs, "Type").and_then(|t| t.rsplit('/').next())?;
            let id = attr(attrs, "Id").unwrap_or("");
            let target = attr(attrs, "Target").unwrap_or("");
            if id.is_empty() || target.is_empty() {
                return None;
            }
            let external = attr(attrs, "TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External"));
            Some(Rel { id: id.to_string(), kind: kind.to_string(), target: target.to_string(), external })
        })
        .collect())
}

/// `relationship id → sheet name` of the sheets the workbook part `name` lists.
fn sheet_names(zip: &mut Zip<'_>, (index, name): &(usize, String)) -> HashMap<String, String> {
    let Ok(els) = read_zip_part(zip, *index, name).and_then(|xml| xml_elements(&xml)) else { return HashMap::new() };
    els.iter()
        .filter(|(el, _)| el == "sheet")
        .filter_map(|(_, attrs)| Some((attr(attrs, "id")?.to_string(), attr(attrs, "name")?.to_string())))
        .collect()
}

/// Unlike the display-name map, a proof of non-use cannot accept a partial or ambiguous list.
fn complete_sheet_ids(xml: &[u8]) -> Option<HashSet<String>> {
    use quick_xml::{NsReader, events::Event};

    let mut reader = NsReader::from_reader(xml);
    let (mut depth, mut root, mut listed, mut in_sheets) = (0usize, false, false, false);
    let mut ids = HashSet::new();
    loop {
        match reader.read_event().ok()? {
            event @ (Event::Start(_) | Event::Empty(_)) => {
                let (e, opens) = match event {
                    Event::Start(e) => (e, true),
                    Event::Empty(e) => (e, false),
                    _ => return None,
                };
                let name = e.local_name();
                let name = name.as_ref();
                match (depth, name) {
                    (0, b"workbook") if !root => root = true,
                    (0, _) => return None,
                    (1, b"sheets") if !listed => {
                        listed = true;
                        in_sheets = opens;
                    }
                    (1, b"sheets") => return None,
                    (2, b"sheet") if in_sheets => {
                        if !ids.insert(sheet_relationship_id(&reader, &e)?) {
                            return None;
                        }
                    }
                    (_, b"sheet") => return None,
                    _ if in_sheets => return None,
                    _ => {}
                }
                depth += usize::from(opens);
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if depth == 1 {
                    in_sheets = false;
                }
            }
            Event::Text(text) if (depth == 0 || in_sheets) && !text.iter().all(u8::is_ascii_whitespace) => return None,
            Event::DocType(_) => return None,
            Event::Eof => return (depth == 0 && !ids.is_empty()).then_some(ids),
            _ => {}
        }
    }
}

fn sheet_relationship_id(reader: &quick_xml::NsReader<&[u8]>, sheet: &quick_xml::events::BytesStart<'_>) -> Option<String> {
    use quick_xml::name::ResolveResult;

    let mut id = None;
    for a in sheet.attributes() {
        let a = a.ok()?;
        let (ns, key) = reader.resolver().resolve_attribute(a.key);
        if key.as_ref() == b"id"
            && matches!(ns, ResolveResult::Bound(ns) if matches!(ns.as_ref(),
                b"http://schemas.openxmlformats.org/officeDocument/2006/relationships" | b"http://purl.oclc.org/ooxml/officeDocument/relationships"))
        {
            if id.is_some() {
                return None;
            }
            id = Some(a.normalized_value(quick_xml::XmlVersion::Explicit1_0).ok()?.into_owned());
        }
    }
    id.filter(|id| !id.is_empty())
}

/// `(sheet name, part name)` of every sheet the workbook part `workbook` lists whose relationship
/// leads to a part of the package.
pub(super) fn sheet_parts<'n>(zip: &mut Zip<'_>, names: &'n [(usize, String)], workbook: &(usize, String)) -> Vec<(String, &'n (usize, String))> {
    let ids = sheet_names(zip, workbook);
    let key = part_key(&workbook.1);
    let rels_key = rels_part_key(&key);
    let Some(rels_name) = names.iter().find(|(_, n)| part_key(n) == rels_key) else { return Vec::new() };
    let dir = part_dir(&key).to_string();
    let by_key: HashMap<_, _> = names.iter().map(|entry| (part_key(&entry.1), entry)).collect();
    rels_of(zip, rels_name)
        .into_iter()
        .filter(|r| !r.external)
        .filter_map(|r| {
            let sheet = ids.get(&r.id)?;
            let part = by_key.get(&resolve_target(&dir, &r.target).to_ascii_lowercase())?;
            Some((sheet.clone(), *part))
        })
        .collect()
}

/// The part of the package that `source` reaches by its first internal relationship of `kind`
/// (compared by [`fold_kind`], so Strict and Transitional spellings are one kind).
pub(super) fn related_part<'n>(zip: &mut Zip<'_>, names: &'n [(usize, String)], source: &str, kind: &str) -> Option<&'n (usize, String)> {
    let key = part_key(source);
    let rels_key = rels_part_key(&key);
    let rels_name = names.iter().find(|(_, n)| part_key(n) == rels_key)?;
    let wanted = fold_kind(kind);
    let rel = rels_of(zip, rels_name).into_iter().find(|r| !r.external && fold_kind(&r.kind) == wanted)?;
    let target = resolve_target(part_dir(&key), &rel.target).to_ascii_lowercase();
    names.iter().find(|(_, n)| part_key(n) == target)
}

/// The message of a check that gave up at `limit`.
fn stopped(limit: impl std::fmt::Display) -> String {
    format!("relationship check stopped at its {limit}")
}

/// The message of a check that gave up because reading `part` would have spent more than the
/// decompression it may cause.
fn over_budget(part: &str) -> String {
    format!("{part}: {}", stopped("decompression limit"))
}

fn target_content<'a>(
    zip: &mut Zip<'_>,
    entries: impl Iterator<Item = &'a (usize, String)>,
    kind: &str,
    cache: bool,
    verdicts: &mut HashMap<(usize, &'static str), bool>,
    budget: &mut u64,
) -> Result<(bool, bool), String> {
    let mut nonempty = false;
    let mut refreshing = true;
    for (index, name) in entries {
        let holds = holds_something(zip, *index, kind, verdicts, budget).ok_or_else(|| over_budget(name))?;
        nonempty |= holds;
        if cache && holds {
            refreshing &= holds_something(zip, *index, "refreshonload", verdicts, budget).ok_or_else(|| over_budget(name))?;
        }
    }
    Ok((nonempty, refreshing))
}

#[derive(Default)]
struct References {
    all: HashSet<String>,
    diagram_data: HashSet<String>,
}

fn referenced_ids<'a>(
    zip: &mut Zip<'_>,
    entries: impl Iterator<Item = &'a (usize, String)>,
    budget: &mut u64,
    scan_diagrams: bool,
) -> Result<Option<References>, String> {
    let mut refs = None::<References>;
    for (index, name) in entries {
        let xml = match read_zip_part_within(zip, *index, budget) {
            Ok(xml) => xml,
            Err(PartError::OverBudget) => return Err(over_budget(name)),
            Err(PartError::Unreadable) => return Ok(None),
        };
        let Ok(els) = xml_elements(&xml) else { return Ok(None) };
        let refs = refs.get_or_insert_with(References::default);
        refs.all.extend(els.into_iter().flat_map(|(_, a)| a.into_iter().map(|(_, v)| v)));
        if scan_diagrams {
            refs.diagram_data.extend(named_diagram_data(&xml).unwrap_or_default());
        }
    }
    Ok(refs)
}

fn named_diagram_data(xml: &[u8]) -> Result<HashSet<String>, quick_xml::Error> {
    use quick_xml::{NsReader, events::Event, name::ResolveResult};
    let mut reader = NsReader::from_reader(xml);
    let mut ids = HashSet::new();
    loop {
        let (ns, event) = reader.read_resolved_event()?;
        match event {
            Event::Start(e) | Event::Empty(e)
                if e.local_name().as_ref() == b"relIds"
                    && matches!(ns, ResolveResult::Bound(ns) if matches!(ns.as_ref(),
                    b"http://schemas.openxmlformats.org/drawingml/2006/diagram" | b"http://purl.oclc.org/ooxml/drawingml/diagram")) =>
            {
                for a in e.attributes() {
                    let a = a?;
                    let (ns, local) = reader.resolver().resolve_attribute(a.key);
                    if local.as_ref() == b"dm"
                        && matches!(ns, ResolveResult::Bound(ns) if matches!(ns.as_ref(),
                        b"http://schemas.openxmlformats.org/officeDocument/2006/relationships" | b"http://purl.oclc.org/ooxml/officeDocument/relationships"))
                    {
                        ids.insert(a.normalized_value(quick_xml::XmlVersion::Explicit1_0)?.into_owned());
                    }
                }
            }
            Event::Eof => return Ok(ids),
            _ => {}
        }
    }
}

/// [MS-ODRAWXML] CT_DataModelExtBlock names the Diagram Layout part; the Diagram Layout
/// part enumeration puts that relationship on the SpreadsheetML drawing, not the data part.
fn diagram_backlinks(xml: &[u8]) -> Result<HashSet<String>, quick_xml::Error> {
    use quick_xml::{NsReader, events::Event, name::ResolveResult};
    let mut reader = NsReader::from_reader(xml);
    let mut ids = HashSet::new();
    loop {
        let (ns, event) = reader.read_resolved_event()?;
        match event {
            Event::Start(e) | Event::Empty(e)
                if e.local_name().as_ref() == b"dataModelExt"
                    && matches!(ns, ResolveResult::Bound(ns) if ns.as_ref() == b"http://schemas.microsoft.com/office/drawing/2008/diagram") =>
            {
                for a in e.attributes() {
                    let a = a?;
                    if a.key.as_ref() == b"relId" {
                        ids.insert(a.normalized_value(quick_xml::XmlVersion::Explicit1_0)?.into_owned());
                    }
                }
            }
            Event::Eof => return Ok(ids),
            _ => {}
        }
    }
}

fn diagram_cache_ids<'a, I>(
    zip: &mut Zip<'_>,
    rels: &[Rel],
    named: &HashSet<String>,
    dir: &str,
    entries: impl Fn(&str) -> I,
    budget: &mut u64,
    cache: &mut HashMap<usize, HashSet<String>>,
) -> Result<HashSet<String>, String>
where
    I: Iterator<Item = &'a (usize, String)>,
{
    let mut ids = HashSet::new();
    for r in rels.iter().filter(|r| !r.external && r.kind.eq_ignore_ascii_case("diagramData") && named.contains(&r.id)) {
        let target = part_key(&resolve_target(dir, &r.target));
        for (index, name) in entries(&target) {
            if let std::collections::hash_map::Entry::Vacant(slot) = cache.entry(*index) {
                let ids = match read_zip_part_within(zip, *index, budget) {
                    Ok(xml) => diagram_backlinks(&xml).unwrap_or_default(),
                    Err(PartError::OverBudget) => return Err(over_budget(name)),
                    Err(PartError::Unreadable) => HashSet::new(),
                };
                slot.insert(ids);
            }
            ids.extend(cache[index].iter().cloned());
        }
    }
    Ok(ids)
}

/// Groups the relationships of the package by owner, following them from the package root, so the
/// relationships of parts nothing leads to (orphans, which Excel drops on save too) are not
/// counted. Relationships that carry nothing are left out, as a save may rightly drop them: a
/// link to a place in the workbook (`#Sheet1!A1`, written as a cell's `location`), a target
/// part with nothing in it or that the package doesn't hold, a relationship of an
/// [`EXPLICIT_OWNERS`] part that its XML never names, and a pivot cache of the workbook that no
/// pivot table reached from it uses (Excel deletes a cache with the last pivot table using it).
///
/// `Err` when a limit of `limits` stopped the check before every relationship was listed (the
/// message says which), never a tree that stops short: comparing one would take what wasn't
/// reached for kept or for lost.
pub(super) fn relationship_tree(bytes: &[u8], limits: Limits) -> Result<RelTree, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("not a zip package: {e}"))?;
    if zip.len() > limits.entries {
        return Err(stopped(format_args!("limit of {} package entries", limits.entries)));
    }
    let names = zip_names(&mut zip);
    let mut by_key = HashMap::new();
    let mut duplicates: HashMap<_, Vec<_>> = HashMap::new();
    for entry in &names {
        let key = part_key(&entry.1);
        match by_key.entry(key) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(entry);
            }
            std::collections::hash_map::Entry::Occupied(slot) => duplicates.entry(slot.key().clone()).or_default().push(entry),
        }
    }
    let entries = |key: &str| by_key.get(key).copied().into_iter().chain(duplicates.get(key).into_iter().flatten().copied());
    // Several relationships name the same part; each fresh check decompressed it again, so
    // repeated references to one highly compressible part multiplied the work. The verdict is
    // remembered per (part, named content) and the decompression the package can cause is
    // budgeted as a whole, the relationship parts included: many large rels parts would
    // otherwise each spend a full per-part allowance.
    let mut budget = limits.bytes;
    // Opportunistic proof of non-use; a large or unreadable sheet is not proof.
    let mut index_budget = limits.bytes.min(64 * 1024 * 1024);
    let mut verdicts: HashMap<(usize, &'static str), bool> = HashMap::new();
    let mut work = limits.relationships;
    let mut parsed: HashMap<String, Vec<Rel>> = HashMap::new();
    let mut backlink_cache = HashMap::<usize, HashSet<String>>::new();
    let mut tree = RelTree::default();
    let mut expanded: HashSet<(Vec<String>, String)> = HashSet::new();
    // Workbook pivot caches (owner, target), counted at the end when a pivot table uses them.
    let mut workbook_caches: Vec<(Vec<String>, String)> = Vec::new();
    let mut used_caches: HashSet<String> = HashSet::new();
    let mut queue = VecDeque::from([Pending { path: Vec::new(), source: String::new(), chain: Vec::new() }]);
    while let Some(Pending { path, source, mut chain }) = queue.pop_front() {
        let rels_key = rels_part_key(&source);
        // A part with no relationships has nothing to follow, however deep it is.
        if !by_key.contains_key(&rels_key) {
            continue;
        }
        if !expanded.insert((path.clone(), source.clone())) {
            continue;
        }
        if path.len() > limits.depth {
            return Err(stopped(format_args!("limit of {} owners deep", limits.depth)));
        }
        if expanded.len() > limits.owners {
            return Err(stopped(format_args!("limit of {} owners", limits.owners)));
        }
        if !parsed.contains_key(&rels_key) {
            let mut rels = Vec::new();
            for rels_name in entries(&rels_key) {
                match read_zip_part_within(&mut zip, rels_name.0, &mut budget) {
                    Ok(xml) => rels.extend(rels_in(&xml)),
                    Err(PartError::OverBudget) => return Err(over_budget(&rels_name.1)),
                    Err(PartError::Unreadable) => {}
                }
            }
            parsed.insert(rels_key.clone(), rels);
        }
        let rels = parsed.get(&rels_key).map(Vec::as_slice).unwrap_or_default();
        let Some(left) = work.checked_sub(rels.len()) else {
            return Err(stopped(format_args!("limit of {} relationships", limits.relationships)));
        };
        work = left;
        let in_workbook = path.len() == 1 && path.first().is_some_and(|s| s == "officedocument");
        let mut sheets = HashMap::new();
        if in_workbook {
            for workbook in entries(&source) {
                sheets.extend(sheet_names(&mut zip, workbook));
            }
        }
        let mut sheet_ids = None;
        let src_dir = part_dir(&source).to_string();
        let explicit_only = path.last().is_some_and(|seg| EXPLICIT_OWNERS.contains(&seg.as_str()));
        let has_diagram_cache =
            path.last().is_some_and(|s| s == "drawing") && rels.iter().any(|r| !r.external && r.kind.eq_ignore_ascii_case("diagramDrawing"));
        let referenced = if explicit_only { referenced_ids(&mut zip, entries(&source), &mut budget, has_diagram_cache)? } else { None };
        let diagram_ids = if has_diagram_cache && let Some(named) = &referenced {
            diagram_cache_ids(&mut zip, rels, &named.diagram_data, &src_dir, entries, &mut budget, &mut backlink_cache)?
        } else {
            HashSet::new()
        };
        let from_pivot_table = path.last().is_some_and(|seg| seg == "pivottable");
        chain.push(source);
        for rel in rels {
            if rel.kind.eq_ignore_ascii_case("hyperlink") && rel.target.starts_with('#') {
                continue;
            }
            if referenced.as_ref().is_some_and(|ids| !ids.all.contains(&rel.id))
                && !(rel.kind.eq_ignore_ascii_case("diagramDrawing") && !rel.external && diagram_ids.contains(&rel.id))
            {
                continue;
            }
            // A sheet relationship the workbook doesn't list in `<sheets>` is no sheet of it.
            if in_workbook && SHEET_KINDS.contains(&fold_kind(&rel.kind).as_str()) && !sheets.contains_key(&rel.id) {
                continue;
            }
            let resolved = (!rel.external).then(|| resolve_target(&src_dir, &rel.target).to_ascii_lowercase());
            let key = fold_kind(&rel.kind);
            // Part 1 §12.3.15 specifies the shared string table holds the strings used on
            // worksheets; §12.3.10 and §18.3.1.4 bind metadata through cm/vm. If no listed sheet
            // uses any index, rebuilding an empty SST or omitting metadata loses no cell data.
            let indexes = match key.as_str() {
                "sharedstrings" => Some("uses-shared-strings"),
                "sheetmetadata" => Some("uses-cell-metadata"),
                _ => None,
            };
            if in_workbook
                && resolved.is_some()
                && let Some(indexes) = indexes
                && sheet_ids
                    .get_or_insert_with(|| {
                        let mut workbook = entries(chain.last()?);
                        let (i, _) = workbook.next()?;
                        if workbook.next().is_some() || entries(&rels_key).count() != 1 {
                            return None;
                        }
                        let xml = read_zip_part_within(&mut zip, *i, &mut index_budget).ok()?;
                        complete_sheet_ids(&xml)
                    })
                    .as_ref()
                    .is_some_and(|ids| {
                        ids.iter().all(|id| {
                            let mut candidates = rels.iter().filter(|r| &r.id == id);
                            let Some(sheet) = candidates.next() else { return false };
                            if candidates.next().is_some() || sheet.external || !SHEET_KINDS.contains(&fold_kind(&sheet.kind).as_str()) {
                                return false;
                            }
                            let target = resolve_target(&src_dir, &sheet.target).to_ascii_lowercase();
                            let mut parts = entries(&target).peekable();
                            parts.peek().is_some()
                                && parts.all(|(i, _)| holds_something(&mut zip, *i, indexes, &mut verdicts, &mut index_budget) == Some(false))
                        })
                    })
            {
                continue;
            }
            let cache = key == "pivotcachedefinition";
            let refreshing = if let Some(target) = &resolved {
                let (nonempty, refreshing) = target_content(&mut zip, entries(target), &rel.kind, cache, &mut verdicts, &mut budget)?;
                if !nonempty {
                    continue;
                }
                refreshing
            } else {
                false
            };
            tree.labels.entry(key.clone()).or_insert_with(|| rel.kind.clone());
            if cache
                && from_pivot_table
                && let Some(resolved) = &resolved
            {
                used_caches.insert(resolved.clone());
            }
            match &resolved {
                Some(resolved) if cache && in_workbook => workbook_caches.push((path.clone(), resolved.clone())),
                _ => *tree.owners.entry(path.clone()).or_default().entry(key.clone()).or_default() += 1,
            }
            if let Some(resolved) = resolved {
                let segment = match sheets.get(&rel.id) {
                    Some(name) => format!("sheet \"{name}\""),
                    None => key,
                };
                let mut child = path.clone();
                child.push(segment);
                if cache {
                    tree.refreshing_caches.entry(child.clone()).and_modify(|all| *all &= refreshing).or_insert(refreshing);
                }
                tree.reached.insert(child.clone());
                if !chain.contains(&resolved) {
                    queue.push_back(Pending { path: child, source: resolved, chain: chain.clone() });
                }
            }
        }
    }
    for (owner, target) in workbook_caches {
        if used_caches.contains(&target) {
            *tree.owners.entry(owner).or_default().entry("pivotcachedefinition".to_string()).or_default() += 1;
        }
    }
    Ok(tree)
}

impl RelTree {
    /// `sheet "Data" > drawing`: the owner as a reader names it; `workbook` for the workbook part
    /// and nothing for the package itself.
    fn describe(&self, path: &[String]) -> String {
        let shown: Vec<&str> = path
            .iter()
            .map(|seg| match seg.as_str() {
                "officedocument" => "workbook",
                s => self.labels.get(s).map_or(s, String::as_str),
            })
            .collect();
        match shown.as_slice() {
            ["workbook", rest @ ..] if !rest.is_empty() => rest.join(" > "),
            all => all.join(" > "),
        }
    }
}

/// What `written` lost of the relationships in `source`, one line per owner and kind. A kind is
/// lost when it was present at an owner and isn't any more (for [`COUNTED_KINDS`], when there
/// are fewer). Owners that did not survive are not listed again: the relationship that led to
/// them is the loss.
pub(super) fn lost_relationships(source: &RelTree, written: &RelTree) -> Vec<String> {
    let mut out = Vec::new();
    for (path, kinds) in &source.owners {
        if !path.is_empty() && !written.reached.contains(path) {
            continue;
        }
        let kept = written.owners.get(path);
        for (key, &had) in kinds {
            if key == REBUILT_KIND || (key == "pivotcacherecords" && written.refreshing_caches.get(path) == Some(&true)) {
                continue;
            }
            let have = kept.and_then(|k| k.get(key)).copied().unwrap_or(0);
            let lost = if COUNTED_KINDS.contains(&key.as_str()) {
                had.saturating_sub(have)
            } else if have == 0 {
                had
            } else {
                0
            };
            if lost == 0 {
                continue;
            }
            let label = source.labels.get(key).map_or(key.as_str(), String::as_str);
            let owner = source.describe(path);
            let at = if owner.is_empty() { String::new() } else { format!(" in {owner}") };
            let how_many = if lost < had { format!(" ({lost} of {had})") } else { String::new() };
            out.push(format!("lost relationship {label}{at}{how_many}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    /// A package whose root points at `count` parts, each with a relationship part of `size` bytes
    /// that lists one external relationship.
    fn many_rels(count: usize, size: usize) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let open = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#;
        let kind = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom";
        let external = format!(r#"<Relationship Id="rId1" Type="{kind}" Target="https://example.com" TargetMode="External"/>"#);
        let tail = "</Relationships>";
        let mut root = String::from(open);
        for i in 0..count {
            root.push_str(&format!(r#"<Relationship Id="rId{i}" Type="{kind}" Target="xl/part{i}.xml"/>"#));
        }
        root.push_str(tail);
        z.start_file("_rels/.rels", opts).unwrap();
        z.write_all(root.as_bytes()).unwrap();
        let filler = " ".repeat(size.saturating_sub(open.len() + external.len() + tail.len()));
        for i in 0..count {
            z.start_file(format!("xl/part{i}.xml"), opts).unwrap();
            z.write_all(b"<part><child/></part>").unwrap();
            z.start_file(format!("xl/_rels/part{i}.xml.rels"), opts).unwrap();
            z.write_all(open.as_bytes()).unwrap();
            z.write_all(external.as_bytes()).unwrap();
            z.write_all(filler.as_bytes()).unwrap();
            z.write_all(tail.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    /// The relationships of `tree` of `kind` at `owner` (segments from the package root).
    fn count(tree: &RelTree, owner: &[&str], kind: &str) -> usize {
        let owner: Vec<String> = owner.iter().map(ToString::to_string).collect();
        tree.owners.get(&owner).and_then(|kinds| kinds.get(kind)).copied().unwrap_or(0)
    }

    fn part(name: &str, body: impl Into<String>) -> (String, String) {
        (name.to_string(), body.into())
    }

    /// A rels part listing `(kind, target)` relationships, the kinds under example.com.
    fn listing(rels: &[(&str, &str)]) -> String {
        let list: String = rels
            .iter()
            .enumerate()
            .map(|(i, (kind, target))| format!(r#"<Relationship Id="rId{i}" Type="http://example.com/relationships/{kind}" Target="{target}"/>"#))
            .collect();
        format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{list}</Relationships>"#)
    }

    /// A package whose root points at the workbook and at `targets`, and whose workbook has one
    /// `madeUp` relationship, which the check reads after the targets were looked at.
    fn with_targets(targets: &[(String, String)]) -> Vec<u8> {
        let mut root = vec![("officeDocument", "xl/workbook.xml")];
        root.extend(targets.iter().map(|(name, _)| ("target", name.as_str())));
        let mut parts = vec![
            part("_rels/.rels", listing(&root)),
            part("xl/workbook.xml", "<workbook><sheets/></workbook>"),
            part("xl/_rels/workbook.xml.rels", listing(&[("madeUp", "madeUp.xml")])),
            part("xl/madeUp.xml", "<madeUp><item/></madeUp>"),
        ];
        parts.extend(targets.iter().cloned());
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in &parts {
            z.start_file(name, opts).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn relationship_parts_count_against_the_decompression_budget() {
        // Each part fits the per-part allowance, but together they need more than the budget.
        let bytes = many_rels(8, 64 * 1024);
        let tight = Limits { bytes: 256 * 1024, ..Limits::default() };
        let why = relationship_tree(&bytes, tight).unwrap_err();
        assert!(why.ends_with("relationship check stopped at its decompression limit"), "{why}");
        let tree = relationship_tree(&bytes, Limits { bytes: 1024 * 1024, ..Limits::default() }).unwrap();
        assert_eq!(tree.labels.get("custom").map(String::as_str), Some("custom"));
        assert_eq!(tree.owners.values().filter_map(|kinds| kinds.get("custom")).sum::<usize>(), 16);
    }

    /// A check that reached one of its limits has listed only some of the relationships; it must
    /// say so and name the limit, whichever it was, and never hand the partial list back as the
    /// package's.
    #[test]
    fn a_check_that_reaches_a_limit_says_which() {
        let bytes = many_rels(8, 200);
        let default = Limits::default();
        assert!(relationship_tree(&bytes, default).is_ok());
        for (limits, at) in [
            (Limits { entries: 10, ..default }, "limit of 10 package entries"),
            (Limits { relationships: 10, ..default }, "limit of 10 relationships"),
            (Limits { owners: 5, ..default }, "limit of 5 owners"),
            (Limits { depth: 0, ..default }, "limit of 0 owners deep"),
            (Limits { bytes: 1000, ..default }, "decompression limit"),
        ] {
            let why = relationship_tree(&bytes, limits).unwrap_err();
            assert!(why.ends_with(&format!("relationship check stopped at its {at}")), "{limits:?}: {why}");
        }
    }

    /// A target costs what looking at it reads, not its size: whatever follows the element that
    /// decides what it holds is never read, so padding can't use the budget up before the
    /// relationship parts after it are.
    #[test]
    fn padding_after_the_element_that_decides_cannot_use_up_the_budget() {
        let padding = " ".repeat(1024 * 1024);
        let targets: Vec<_> = (1..=8).map(|i| part(&format!("xl/padded{i}.xml"), format!("<part><child/></part>{padding}"))).collect();
        let tree = relationship_tree(&with_targets(&targets), Limits { bytes: 256 * 1024, ..Limits::default() }).unwrap();
        assert_eq!(count(&tree, &[], "target"), 8);
        assert_eq!(count(&tree, &["officedocument"], "madeup"), 1);
    }

    /// What lies past the budget is unknown. It is not an empty part, which would be dropped from
    /// the relationships as holding nothing.
    #[test]
    fn a_target_whose_content_is_past_the_budget_is_unknown_not_empty() {
        let late = part("xl/late.xml", format!("{}<part><child/></part>", " ".repeat(100 * 1024)));
        let bytes = with_targets(&[late]);
        let why = relationship_tree(&bytes, Limits { bytes: 64 * 1024, ..Limits::default() }).unwrap_err();
        assert_eq!(why, "xl/late.xml: relationship check stopped at its decompression limit");
        let tree = relationship_tree(&bytes, Limits { bytes: 256 * 1024, ..Limits::default() }).unwrap();
        assert_eq!(count(&tree, &[], "target"), 1);
    }
}
