use std::fmt::Write as _;

use super::{
    CT_PIVOT_CACHE_DEF, CT_PIVOT_CACHE_REC, CT_PIVOT_TABLE, CellRef, DateSystem, EXT_GC_DATA_FIELD, EXT_X14_CACHE_ID, EXT_X14_DATA_FIELD,
    EXT_X14_FIELD, EXT_X14_TABLE, EXT_XPDL_TABLE, HashMap, Key, MAX_ITEMS, MAX_RECORD_CELLS, MAX_SOURCE_CELLS, MONTHS, NS_GC, NS_MAIN, NS_REL,
    NS_X14, NS_XPDL, Out, PivotDateGroup, PivotField, PivotFilter, PivotFunc, PivotLayout, PivotShowAs, PivotSort, PivotTable, PivotValue, RangeRef,
    Rels, VALUES_FIELD, Value, Workbook, XML_DECL, datetime_from_serial, esc_attr, func_caption, func_name, group_by_name, group_caption, iso, key,
    label, mdy, same,
};
use gridcraft_model::{FoundSource, NumFmt, PivotCacheKind, PivotCachedSource, PivotConsolidation, PivotSource, SavedSource};

#[derive(Clone, Default)]
struct Stats {
    blank: bool,
    text: bool,
    number: bool,
    non_int: bool,
    boolean: bool,
    error: bool,
    long: bool,
    min: f64,
    max: f64,
}

impl Stats {
    fn add(&mut self, v: &Value) {
        match v {
            Value::Empty => self.blank = true,
            Value::Number(n) => {
                if !self.number {
                    self.min = *n;
                    self.max = *n;
                }
                self.number = true;
                self.min = self.min.min(*n);
                self.max = self.max.max(*n);
                if n.fract() != 0.0 {
                    self.non_int = true;
                }
            }
            Value::Text(t) => {
                self.text = true;
                if t.chars().count() > 255 {
                    self.long = true;
                }
            }
            Value::Bool(_) => self.boolean = true,
            Value::Error(_) => self.error = true,
            Value::Array(_) => self.add(&v.scalar()),
        }
    }
    /// Excel counts booleans and errors as strings in the cache field flags.
    fn strings(&self) -> bool {
        self.text || self.boolean || self.error
    }
    /// Kinds for `containsMixedTypes`: strings (text, booleans, errors) and numbers.
    fn kinds(&self) -> usize {
        usize::from(self.strings()) + usize::from(self.number)
    }
}

#[derive(Clone)]
struct Group {
    by: PivotDateGroup,
    /// The database field the grouping applies to.
    base: usize,
    /// The next (coarser) grouping field of the same base.
    par: Option<usize>,
    start: f64,
    end: f64,
    /// Group item captions, including the `<start` and `>end` items.
    items: Vec<String>,
}

#[derive(Clone)]
struct CField {
    name: String,
    /// Column offset in the source (database fields only).
    col: Option<u32>,
    stats: Stats,
    /// Shared items (written when `itemized`).
    items: Vec<Value>,
    index: HashMap<Key, u32>,
    itemized: bool,
    group: Option<Group>,
    /// A calculated field's formula (without `=`); such fields aren't database fields.
    formula: Option<String>,
}

impl CField {
    /// Item captions the PivotTable's `<item x>` indices refer to.
    fn item_labels(&self) -> Vec<String> {
        match &self.group {
            Some(g) => g.items.clone(),
            None => self.items.iter().map(label).collect(),
        }
    }
}

/// A cache built from the source of one or more PivotTables.
#[derive(Clone)]
struct Cache {
    cache_id: Option<u32>,
    /// `cacheSource type`: `worksheet`, `consolidation` or `scenario`.
    source_type: &'static str,
    source_sheet: usize,
    source_range: RangeRef,
    fields: Vec<CField>,
    /// The `cacheSource` content.
    source_xml: String,
    records: Option<(u64, String)>,
    /// Fields slicers filter (written with items even off the axes).
    slicer_fields: Vec<usize>,
    /// The cache's id for slicer caches (`x14:pivotCacheDefinition pivotCacheId`).
    slicer_id: Option<u32>,
}

/// A PivotTable's pivot field → cache field map, by the pivot field's position in rows, then
/// columns.
type AxisMap = Vec<Option<usize>>;

/// What a slicer cache needs from a written PivotTable.
pub struct PivotSlicerInfo {
    /// The cache's `pivotCacheId`.
    pub cache_id: u32,
    pub fields: Vec<SlicerField>,
}

/// A cache field that a slicer filters.
pub struct SlicerField {
    pub name: String,
    /// The captions its item indices refer to.
    pub labels: Vec<String>,
    /// The items are date groups, in date order.
    pub grouped: bool,
}

/// Whether two PivotTables can share one `<pivotCacheDefinition>` part: same imported cache group,
/// same worksheet source range, and identical cache field definitions/shared items/groupings.
/// `axis_map` is per-PivotTable (`rowFields`/`colFields` indexing) and `records` is deterministic
/// from `(source_sheet, source_range, fields)`, so neither needs to be compared here.
fn cache_compatible(a: &Cache, b: &Cache) -> bool {
    a.cache_id == b.cache_id
        && a.source_type == b.source_type
        && a.slicer_id.is_some() == b.slicer_id.is_some()
        && a.source_sheet == b.source_sheet
        && a.source_range == b.source_range
        && a.source_xml == b.source_xml
        && a.fields.len() == b.fields.len()
        && a.fields.iter().zip(&b.fields).all(|(x, y)| {
            x.name == y.name
                && x.col == y.col
                && x.itemized == y.itemized
                && x.items == y.items
                && x.formula == y.formula
                && match (&x.group, &y.group) {
                    (None, None) => true,
                    (Some(g), Some(h)) => {
                        g.by == h.by && g.base == h.base && g.par == h.par && g.start == h.start && g.end == h.end && g.items == h.items
                    }
                    _ => false,
                }
        })
}
/// PivotTables being written; the tables themselves are finished after the styles part (their
/// value number formats need style number-format ids).
#[derive(Default)]
pub struct PivotWriter {
    /// (cache id, workbook-relative part name).
    caches: Vec<(u32, String)>,
    /// The caches written from model sources as `(part_num, cache_id, refresh_on_load, cache)`, which pending tables refer to.
    built: Vec<(u32, u32, bool, Cache)>,
    /// Original normalized cache part path → `(part_num, cache_id)` for preserved raw pivot caches.
    preserved_caches: HashMap<String, (u32, u32)>,
    /// PivotTables (sheet, index) whose shared cache an earlier table wrote: `(part_num, cache_id,
    /// index in built, axis map)`.
    shared: HashMap<(usize, usize), (u32, u32, usize, AxisMap)>,
    pending: Vec<Pending>,
    tables: u32,
    /// Slicer data of the caches that slicers filter, and (sheet, pivot index) → its index there
    /// for each PivotTable written with such a cache.
    infos: Vec<PivotSlicerInfo>,
    slicer_info: HashMap<(usize, usize), usize>,
    /// Caches of kept PivotTables written as the file had them: (cache id, part name), and (the
    /// source file's cache definition (normalized name), the source written into it, `None` for
    /// the file's) → its index there.
    kept: Vec<(u32, String)>,
    kept_by_source: HashMap<(String, Option<String>), usize>,
    /// Cache ids taken by kept pivot caches (PivotTables on another workbook).
    reserved: Vec<u32>,
    /// `<pivotCache>` entries of the kept caches.
    kept_entries: String,
    next_id: u32,
}

struct Pending {
    part: String,
    sheet: usize,
    idx: usize,
    cache_id: u32,
    /// Index in `PivotWriter::built`.
    cache: usize,
    axis_map: AxisMap,
}

impl PivotWriter {
    /// A writer whose caches don't reuse the kept caches' ids; `kept_entries` (their
    /// `<pivotCache>` elements) are listed with the written ones.
    pub fn new(reserved: Vec<u32>, kept_entries: String) -> PivotWriter {
        PivotWriter { reserved, kept_entries, ..PivotWriter::default() }
    }

    fn next_cache_id(&mut self) -> u32 {
        loop {
            self.next_id = self.next_id.saturating_add(1);
            if !self.reserved.contains(&self.next_id) || self.next_id == u32::MAX {
                return self.next_id;
            }
        }
    }

    /// Writes the caches of a sheet's PivotTables and adds the sheet's relationships to its
    /// PivotTable parts. A PivotTable is written from what its source stands for
    /// ([`Workbook::pivot_source`]), and its source so that reading the file binds it to that
    /// again ([`bound_source`]): one whose bound definition is gone with nothing of the same kind
    /// in its place is not written, nor one that can't be written so that it reads back; one
    /// whose definition was replaced is rebuilt from the replacement; the save says so. A
    /// PivotTable that is as it was read, still bound to the same definition, and whose parts
    /// were kept goes back as the file had it (unless slicers filter it), its source written
    /// anew only when the file's would no longer read back to it. Pivots whose source can't be
    /// resolved are not written. The PivotTables a slicer connects get one cache, written with
    /// the first of them.
    pub fn add_sheet(&mut self, wb: &Workbook, catalog: &Workbook, si: usize, out: &mut Out, rels: &mut Rels) {
        let Some(sheet) = wb.sheet(si) else { return };
        for (idx, pt) in sheet.pivots.iter().enumerate() {
            if let Some(cached) = &pt.cached {
                self.add_cached(wb, si, idx, cached, out, rels);
                continue;
            }
            if has_external_preserved(sheet, pt) && self.write_preserved(sheet, pt, out, rels) {
                continue;
            }
            let not_saved =
                |out: &mut Out, why: &str| out.warn(format!("PivotTable \"{}\" on sheet \"{}\" was not saved: {why}.", pt.name, sheet.name));
            let found = match wb.pivot_source(pt, si) {
                Ok(found) => found,
                Err(why) => {
                    not_saved(out, &why);
                    continue;
                }
            };
            let bound = bound_source(wb, catalog, pt, si, &found);
            if let BoundSource::Hidden(why) = bound {
                if let Some((was, now)) = &found.rebound {
                    not_saved(out, &format!("{was} was deleted, and {now}, which took its place, is not a range it can be built from: {why}"));
                } else {
                    not_saved(out, &format!("its source \"{}\" {why}", pt.source));
                }
                continue;
            }
            // Said once the PivotTable is written.
            let written = |out: &mut Out| {
                if let Some((was, now)) = &found.rebound {
                    out.warn(format!(
                        "PivotTable \"{}\" on sheet \"{}\" was rebuilt from a different source: {was} was deleted, and {now} took its place.",
                        pt.name, sheet.name
                    ));
                }
                if let BoundSource::Range { si: at, r, fallback: true } = &bound
                    && let Some(on) = wb.sheet(*at)
                {
                    out.warn(format!(
                        "PivotTable \"{}\" on sheet \"{}\": its source \"{}\" was saved as the range {}!{}, because the saved definitions would change its binding.",
                        pt.name,
                        sheet.name,
                        pt.source,
                        gridcraft_core::quote_sheet(&on.name),
                        r.a1()
                    ));
                }
            };
            if found.rebound.is_none()
                && out.slicers.cache_group(si, idx).is_none()
                && let Some(pp) = crate::passthrough::kept_pivot(sheet, pt)
                && self.add_kept(pp, pt, wb, si, &bound, out, rels)
            {
                written(out);
                continue;
            }
            let (n, cache_id, cache, axis_map) = match self.shared.remove(&(si, idx)) {
                Some(x) => x,
                None => {
                    let Some(x) = self.write_cache(wb, catalog, si, idx, out) else {
                        // Not rebuilt from the model: the raw parts kept for a source that can't be
                        // resolved here go back as the file had them.
                        if found.rebound.is_none() && self.write_preserved(sheet, pt, out, rels) {
                            written(out);
                            continue;
                        }
                        match &found.rebound {
                            Some((was, now)) => {
                                not_saved(out, &format!("{was} was deleted, and {now}, which took its place, is not a range it can be built from"))
                            }
                            // A source in another workbook names it (`[Book.xlsx]Sheet!…`): it
                            // isn't taken for a sheet or name of this one.
                            None => not_saved(out, &format!("its source \"{}\" can't be found in the workbook", pt.source)),
                        }
                        continue;
                    };
                    x
                }
            };
            written(out);
            self.tables += 1;
            let t = self.tables;
            rels.add("pivotTable", &format!("../pivotTables/pivotTable{t}.xml"));
            let mut tr = Rels::default();
            tr.add("pivotCacheDefinition", &format!("../pivotCache/pivotCacheDefinition{n}.xml"));
            out.part(&format!("xl/pivotTables/_rels/pivotTable{t}.xml.rels"), None, tr.xml().into_bytes());
            self.pending.push(Pending { part: format!("xl/pivotTables/pivotTable{t}.xml"), sheet: si, idx, cache_id, cache, axis_map });
        }
    }

    /// Writes a PivotTable whose source is external or unresolvable from its preserved raw XML
    /// parts, reusing an already-written preserved cache if another table shares it.
    fn write_preserved(&mut self, sheet: &gridcraft_model::Sheet, pt: &PivotTable, out: &mut Out, rels: &mut Rels) -> bool {
        let Some(p) = sheet.preserved.as_deref() else { return false };
        let Some(meta) = find_passthrough_meta(p, pt) else { return false };
        let table_key = crate::package::normalize(meta.table_part);
        let cache_key = crate::package::normalize(meta.cache_part);
        let Some(table_part) = p.parts.iter().find(|q| crate::package::normalize(&q.name) == table_key) else {
            return false;
        };
        let Some(cache_part) = p.parts.iter().find(|q| crate::package::normalize(&q.name) == cache_key) else {
            return false;
        };
        let (n, cache_id) = if let Some(&existing) = self.preserved_caches.get(&cache_key) {
            existing
        } else {
            let n = self.caches.len() as u32 + 1;
            let cache_id = self.next_cache_id();
            if !cache_part.rels.is_empty() {
                let mut rxml = format!("{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
                let mut wrote_any_rel = false;
                let mut wrote_records = false;
                let mut written_sub: HashMap<String, String> = HashMap::new();
                for r in &cache_part.rels {
                    let target = if r.external {
                        Some(r.target.clone())
                    } else {
                        let sub_key = crate::package::normalize(&r.target);
                        if let Some(existing) = written_sub.get(&sub_key) {
                            Some(existing.clone())
                        } else {
                            p.parts.iter().find(|q| crate::package::normalize(&q.name) == sub_key).map(|sub| {
                                let is_rec = r.rel_type.rsplit('/').next().is_some_and(|k| k.eq_ignore_ascii_case("pivotCacheRecords"));
                                let written_target = if is_rec && !wrote_records {
                                    wrote_records = true;
                                    let rec_file = format!("pivotCacheRecords{n}.xml");
                                    let rec_part = format!("xl/pivotCache/{rec_file}");
                                    let ct = if sub.content_type.is_empty() { CT_PIVOT_CACHE_REC } else { &sub.content_type };
                                    out.part(&rec_part, Some(ct), sub.data.to_vec());
                                    rec_file
                                } else {
                                    let claimed = out.kept.claim(&sub.name);
                                    let ct = if sub.content_type.is_empty() && is_rec { CT_PIVOT_CACHE_REC } else { &sub.content_type };
                                    out.part(&claimed, Some(ct), sub.data.to_vec());
                                    format!("/{claimed}")
                                };
                                written_sub.insert(sub_key, written_target.clone());
                                written_target
                            })
                        }
                    };
                    if let Some(target) = target {
                        let _ = write!(
                            rxml,
                            "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{}/>",
                            esc_attr(&r.id),
                            esc_attr(&r.rel_type),
                            esc_attr(&target),
                            if r.external { " TargetMode=\"External\"" } else { "" }
                        );
                        wrote_any_rel = true;
                    }
                }
                if wrote_any_rel {
                    rxml.push_str("</Relationships>");
                    out.part(&format!("xl/pivotCache/_rels/pivotCacheDefinition{n}.xml.rels"), None, rxml.into_bytes());
                }
            }
            let ct = if cache_part.content_type.is_empty() { CT_PIVOT_CACHE_DEF } else { &cache_part.content_type };
            out.part(&format!("xl/pivotCache/pivotCacheDefinition{n}.xml"), Some(ct), cache_part.data.to_vec());
            self.caches.push((cache_id, format!("pivotCache/pivotCacheDefinition{n}.xml")));
            self.preserved_caches.insert(cache_key, (n, cache_id));
            (n, cache_id)
        };
        self.tables += 1;
        let t = self.tables;
        rels.add("pivotTable", &format!("../pivotTables/pivotTable{t}.xml"));
        let cache_rel_target = format!("../pivotCache/pivotCacheDefinition{n}.xml");
        let mut tr_xml = format!("{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
        let mut has_cache_rel = false;
        for r in &table_part.rels {
            let is_cache = !r.external && r.rel_type.rsplit('/').next().is_some_and(|k| k.eq_ignore_ascii_case("pivotCacheDefinition"));
            if is_cache {
                let _ = write!(
                    tr_xml,
                    "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"/>",
                    esc_attr(&r.id),
                    esc_attr(&r.rel_type),
                    esc_attr(&cache_rel_target)
                );
                has_cache_rel = true;
            } else if r.external {
                let _ = write!(
                    tr_xml,
                    "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\" TargetMode=\"External\"/>",
                    esc_attr(&r.id),
                    esc_attr(&r.rel_type),
                    esc_attr(&r.target)
                );
            }
        }
        if !has_cache_rel {
            let mut tr = Rels::default();
            tr.add("pivotCacheDefinition", &cache_rel_target);
            tr_xml = tr.xml();
        } else {
            tr_xml.push_str("</Relationships>");
        }
        out.part(&format!("xl/pivotTables/_rels/pivotTable{t}.xml.rels"), None, tr_xml.into_bytes());
        let ct = if table_part.content_type.is_empty() { CT_PIVOT_TABLE } else { &table_part.content_type };
        let patched_table = rewrite_preserved_pivot_table(&table_part.data, pt, cache_id);
        out.part(&format!("xl/pivotTables/pivotTable{t}.xml"), Some(ct), patched_table);
        true
    }

    /// Writes a kept PivotTable `pp` (`pt` as it is now) as the file had it, and adds the sheet's
    /// relationship to it. Its cache's source is written as `bound` says when the file's would no
    /// longer read back to what it stands for. A cache written already is shared only while the
    /// source written for this PivotTable is the very same: a PivotTable whose kept cache needs
    /// another source gets a copy of it with that source and its own cache id. False, with a
    /// warning, when it can't be kept (nothing is written).
    #[allow(clippy::too_many_arguments)]
    fn add_kept(
        &mut self,
        pp: &gridcraft_model::PreservedPivot,
        pt: &PivotTable,
        wb: &Workbook,
        si: usize,
        bound: &BoundSource,
        out: &mut Out,
        rels: &mut Rels,
    ) -> bool {
        let sheet_name = wb.sheet(si).map_or("", |s| s.name.as_str());
        // A renamed PivotTable isn't written beside a PivotChart that still names it as it was.
        if !same(&pt.name, &pp.table.name) && pivot_named_elsewhere(wb, sheet_name, &pp.table.name) {
            out.warn(format!(
                "PivotTable \"{}\" on sheet \"{sheet_name}\" can't be saved as the file had it: a PivotChart still names it \"{}\".",
                pt.name, pp.table.name
            ));
            return false;
        }
        let source = match bound {
            BoundSource::Text | BoundSource::Hidden(_) => None,
            // The source as read: the kept cache holds the attributes it was read from.
            BoundSource::Name { original: true, .. } if pt.source.trim() == pp.table.source.trim() => None,
            b => source_attrs(wb, b),
        };
        let key = (pp.cache.clone(), source.clone());
        let written = self.kept_by_source.get(&key).and_then(|&i| self.kept.get(i)).cloned();
        let n = written.as_ref().map_or_else(|| self.next_cache_id(), |(n, _)| *n);
        let mut kept = match crate::passthrough::kept_pivot_out(pp, pt, n, written.is_none(), source.as_deref(), out) {
            Ok(k) => k,
            Err(why) => {
                let sheet = wb.sheet(si).map_or("", |s| s.name.as_str());
                out.warn(format!("PivotTable \"{}\" on sheet \"{sheet}\" can't be saved as the file had it: {why}.", pp.table.name));
                return false;
            }
        };
        let cache_part = match written {
            Some((_, part)) => part,
            None => {
                let Some(part) = crate::passthrough::write_pivot_cache(pp, &mut kept, out) else { return false };
                self.kept_by_source.insert(key, self.kept.len());
                self.kept.push((n, part.clone()));
                part
            }
        };
        self.tables += 1;
        let t = self.tables;
        rels.add("pivotTable", &format!("../pivotTables/pivotTable{t}.xml"));
        crate::passthrough::write_pivot_table(pp, &format!("xl/pivotTables/pivotTable{t}.xml"), kept, &cache_part, out);
        true
    }

    /// Writes PivotTable `idx` of sheet `si`, made from consolidation ranges or scenarios, from
    /// its modelled cache. A consolidation range that no longer resolves is refused, as for a worksheet source.
    fn add_cached(&mut self, wb: &Workbook, si: usize, idx: usize, cached: &PivotCachedSource, out: &mut Out, rels: &mut Rels) {
        let Some(sheet) = wb.sheet(si) else { return };
        let Some(pt) = sheet.pivots.get(idx) else { return };
        let (source_type, source_xml) = match &cached.kind {
            PivotCacheKind::Scenario => ("scenario", String::new()),
            PivotCacheKind::Consolidation(c) => match consolidation_xml(wb, si, c) {
                Ok(xml) => ("consolidation", xml),
                Err(text) => {
                    out.warn(format!(
                        "PivotTable \"{}\" on sheet \"{}\" was not saved: its source \"{text}\" can't be found in the workbook.",
                        pt.name, sheet.name
                    ));
                    return;
                }
            },
        };
        if cached.records.as_ref().is_some_and(|rs| {
            (rs.len() as u64).saturating_mul(cached.fields.len() as u64) > MAX_RECORD_CELLS || rs.iter().any(|r| r.len() != cached.fields.len())
        }) {
            out.warn(format!(
                "PivotTable \"{}\" on sheet \"{}\" was not saved: its records exceed the limit or don't match its fields.",
                pt.name, sheet.name
            ));
            return;
        }
        let cache = cached_cache(cached, pt, si, source_type, source_xml, wb.date_system);
        let axis_map: AxisMap = pt
            .rows
            .iter()
            .chain(&pt.columns)
            .map(|f| (f.date_group == PivotDateGroup::None).then(|| cache.fields.iter().position(|c| same(&c.name, &f.source_col))).flatten())
            .collect();
        let n = self.caches.len() as u32 + 1;
        let cache_id = self.next_cache_id();
        let rec_rid = cache.records.as_ref().map(|(count, xml)| {
            let mut r = Rels::default();
            let rid = r.add("pivotCacheRecords", &format!("pivotCacheRecords{n}.xml"));
            out.part(&format!("xl/pivotCache/_rels/pivotCacheDefinition{n}.xml.rels"), None, r.xml().into_bytes());
            let s = format!("{XML_DECL}<pivotCacheRecords xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\" count=\"{count}\">{xml}</pivotCacheRecords>");
            out.part(&format!("xl/pivotCache/pivotCacheRecords{n}.xml"), Some(CT_PIVOT_CACHE_REC), s.into_bytes());
            rid
        });
        let cache_part = format!("xl/pivotCache/pivotCacheDefinition{n}.xml");
        let xml = cache_xml(&cache, rec_rid.as_deref(), wb.date_system, false, Some((cached, &mut out.num_fmts)));
        out.part(&cache_part, Some(CT_PIVOT_CACHE_DEF), xml.into_bytes());
        self.caches.push((cache_id, format!("pivotCache/pivotCacheDefinition{n}.xml")));
        let b = self.built.len();
        self.built.push((n, cache_id, false, cache));
        self.tables += 1;
        let t = self.tables;
        rels.add("pivotTable", &format!("../pivotTables/pivotTable{t}.xml"));
        let mut tr = Rels::default();
        tr.add("pivotCacheDefinition", &format!("../pivotCache/pivotCacheDefinition{n}.xml"));
        out.part(&format!("xl/pivotTables/_rels/pivotTable{t}.xml.rels"), None, tr.xml().into_bytes());
        self.pending.push(Pending { part: format!("xl/pivotTables/pivotTable{t}.xml"), sheet: si, idx, cache_id, cache: b, axis_map });
    }

    /// Writes the cache of PivotTable `idx` on sheet `si` (shared with the PivotTables its
    /// slicers connect, which are recorded in `shared`); returns `(part_num, cache_id, index in
    /// built, the table's axis map)`.
    fn write_cache(&mut self, wb: &Workbook, catalog: &Workbook, si: usize, idx: usize, out: &mut Out) -> Option<(u32, u32, usize, AxisMap)> {
        let group = out.slicers.cache_group(si, idx).unwrap_or_else(|| vec![(si, idx)]);
        let members: Vec<((usize, usize), &PivotTable)> =
            group.iter().filter_map(|&(gs, gp)| Some(((gs, gp), wb.sheet(gs)?.pivots.get(gp)?))).collect();
        let slicer_fields = out.slicers.fields_for(si, idx);
        let tables: Vec<(&PivotTable, usize)> = members.iter().map(|((gs, _), pt)| (*pt, *gs)).collect();
        let (mut cache, maps) = build_cache(wb, catalog, &tables, &slicer_fields)?;
        // A refresh on open would recompute a Distinct Count field as Count (the file format has
        // no distinct count), so such a PivotTable opens showing the values on the sheet.
        let refresh_on_load = !members.iter().any(|(_, pt)| pt.values.iter().any(|v| v.func == PivotFunc::DistinctCount));
        if cache.slicer_fields.is_empty()
            && members.len() == 1
            && let Some((b, &(n, cache_id, _, _))) = self
                .built
                .iter()
                .enumerate()
                .find(|(_, (_, _, r, existing))| *r == refresh_on_load && existing.slicer_fields.is_empty() && cache_compatible(existing, &cache))
        {
            return Some((n, cache_id, b, maps.into_iter().next()?));
        }
        let n = self.caches.len() as u32 + 1;
        let cache_id = self.next_cache_id();
        if cache.slicer_id.is_some() || !cache.slicer_fields.is_empty() {
            cache.slicer_id = Some(cache_id);
        }
        if !cache.slicer_fields.is_empty() {
            let fields = cache
                .slicer_fields
                .iter()
                .filter_map(|&i| cache.fields.get(i))
                .map(|f| SlicerField { name: f.name.clone(), labels: f.item_labels(), grouped: f.group.is_some() })
                .collect();
            for (key, _) in &members {
                self.slicer_info.insert(*key, self.infos.len());
            }
            self.infos.push(PivotSlicerInfo { cache_id, fields });
        }
        let cache_part = format!("xl/pivotCache/pivotCacheDefinition{n}.xml");
        let rec_rid = if let Some((count, xml)) = &cache.records {
            let mut r = Rels::default();
            let rid = r.add("pivotCacheRecords", &format!("pivotCacheRecords{n}.xml"));
            out.part(&format!("xl/pivotCache/_rels/pivotCacheDefinition{n}.xml.rels"), None, r.xml().into_bytes());
            let s = format!("{XML_DECL}<pivotCacheRecords xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\" count=\"{count}\">{xml}</pivotCacheRecords>");
            out.part(&format!("xl/pivotCache/pivotCacheRecords{n}.xml"), Some(CT_PIVOT_CACHE_REC), s.into_bytes());
            Some(rid)
        } else {
            None
        };
        out.part(&cache_part, Some(CT_PIVOT_CACHE_DEF), cache_xml(&cache, rec_rid.as_deref(), wb.date_system, refresh_on_load, None).into_bytes());
        self.caches.push((cache_id, format!("pivotCache/pivotCacheDefinition{n}.xml")));
        let b = self.built.len();
        self.built.push((n, cache_id, refresh_on_load, cache));
        let mut mine = None;
        for ((key, _), map) in members.iter().zip(maps) {
            if *key == (si, idx) {
                mine = Some(map);
            } else {
                self.shared.insert(*key, (n, cache_id, b, map));
            }
        }
        Some((n, cache_id, b, mine?))
    }

    /// Slicer data of the PivotTable `idx` on sheet `si`, when it was written for a slicer.
    pub fn slicer_info(&self, si: usize, idx: usize) -> Option<&PivotSlicerInfo> {
        self.slicer_info.get(&(si, idx)).and_then(|&i| self.infos.get(i))
    }

    /// Adds the workbook relationships to the caches; returns the `<pivotCaches>` element (empty
    /// when there are none).
    pub fn workbook_xml(&self, wb_rels: &mut Rels) -> String {
        if self.caches.is_empty() && self.kept.is_empty() && self.kept_entries.is_empty() {
            return String::new();
        }
        let mut caches: Vec<(u32, String)> =
            self.caches.iter().cloned().chain(self.kept.iter().map(|(id, part)| (*id, format!("/{part}")))).collect();
        caches.sort_by_key(|(id, _)| *id);
        let mut s = String::from("<pivotCaches>");
        s.push_str(&self.kept_entries);
        for (id, target) in &caches {
            let rid = wb_rels.add("pivotCacheDefinition", target);
            let _ = write!(s, "<pivotCache cacheId=\"{id}\" r:id=\"{rid}\"/>");
        }
        s.push_str("</pivotCaches>");
        s
    }

    /// Number formats used by value fields (to be registered in the styles part).
    pub fn number_formats(&self, wb: &Workbook) -> Vec<String> {
        let mut v = Vec::new();
        for p in &self.pending {
            if let Some(pt) = wb.sheet(p.sheet).and_then(|s| s.pivots.get(p.idx)) {
                let fields = pt.rows.iter().chain(pt.columns.iter()).filter_map(|f| f.number_format.as_ref());
                for f in pt.values.iter().filter_map(|v| v.number_format.as_ref()).chain(fields) {
                    if f.builtin_id().is_none() && !v.iter().any(|s| s == f.as_str()) {
                        v.push(f.as_str().to_owned());
                    }
                }
            }
        }
        v
    }

    /// Writes the PivotTable parts. `fmt_id` maps a number format to its styles id.
    pub fn finish(self, wb: &Workbook, out: &mut Out, fmt_id: &dyn Fn(&NumFmt) -> Option<u32>) {
        for p in &self.pending {
            let Some(pt) = wb.sheet(p.sheet).and_then(|s| s.pivots.get(p.idx)) else { continue };
            let Some((_, _, _, cache)) = self.built.get(p.cache) else { continue };
            let xml = table_xml(pt, p.idx, p.cache_id, cache, &p.axis_map, fmt_id);
            out.part(&p.part, Some(CT_PIVOT_TABLE), xml.into_bytes());
        }
    }
}

/// How a save writes a PivotTable's source ([`bound_source`]).
#[derive(Clone, Debug, PartialEq)]
enum BoundSource {
    /// Not bound: from its text.
    Text,
    /// `worksheetSource name` (with `sheet`), which reads back to the definition. `original`: the
    /// source text as it is; `read_attrs`: supported attributes from that same input source.
    Name {
        name: String,
        sheet: Option<String>,
        original: bool,
        read_attrs: Option<gridcraft_model::WorksheetSourceAttrs>,
        data: Option<(usize, RangeRef)>,
    },
    /// The definition's range, `r` on the `si`th sheet: no name form reads back to it (another
    /// definition of the same name hides it).
    Range { si: usize, r: RangeRef, fallback: bool },
    /// No representation preserves the source.
    Hidden(&'static str),
}

/// Checks the source against the emitted catalog, while resolving the intended data in `wb`.
fn bound_source(wb: &Workbook, catalog: &Workbook, pt: &PivotTable, host: usize, found: &FoundSource<'_>) -> BoundSource {
    const CONFLICT: BoundSource = BoundSource::Hidden("cannot be represented by the saved definitions or as an equivalent range");
    let range = |si, r, fallback| {
        let Some(sheet) = catalog.sheet(si) else { return CONFLICT };
        let text = format!("{}!{}", gridcraft_core::quote_sheet(&sheet.name), crate::write::abs_range(&r));
        if catalog.bind_pivot_source(&text, host).0.is_none() && resolve_source(catalog, wb, &text, host, 0) == Some((si, r)) {
            BoundSource::Range { si, r, fallback }
        } else {
            CONFLICT
        }
    };
    let def = match found.source {
        PivotSource::Name { name, .. } => name.uid,
        PivotSource::Table { sheet, table } => wb.sheets[sheet].tables[table].uid,
        PivotSource::Text(text) => {
            if pt.binding.unresolved(text) {
                return if catalog.bind_pivot_source(text, host).0.is_some()
                    || wb.bind_pivot_source(text, host).0.is_some()
                    || resolve_source(wb, wb, text, host, 0).is_some()
                    || resolve_source(catalog, wb, text, host, 0).is_some()
                {
                    BoundSource::Hidden("was unresolved on import but would acquire a definition")
                } else {
                    BoundSource::Text
                };
            }
            // App-created sources use native text semantics, not the import binder.
            let Some((si, r)) = resolve_source(wb, wb, text, host, 0) else { return BoundSource::Text };
            let t = text.trim().trim_start_matches('=').trim();
            if wb.name(t, host).is_some_and(|n| n.scope.is_some()) && wb.table(t).is_none() {
                return range(si, r, false);
            }
            let binding = wb.bind_pivot_source(t, host);
            if binding.0.is_some() {
                let probe = PivotTable { source: t.into(), binding, ..Default::default() };
                if let Ok(named) = wb.pivot_source(&probe, host)
                    && bound_range(wb, wb, &named) == Some((si, r))
                {
                    let chosen = bound_source(wb, catalog, pt, host, &named);
                    if matches!(chosen, BoundSource::Name { .. }) {
                        return chosen;
                    }
                }
            }
            return range(si, r, false);
        }
    };
    let data = bound_range(wb, wb, found);
    // Binding identity alone is insufficient: the emitted name formula may find a different
    // dependency (a sanitized table, an omitted name, or a generated slicer cache name).
    let same_data = |b: &gridcraft_model::Binding| {
        let probe = PivotTable { source: b.text.clone(), binding: gridcraft_model::SourceBinding(Some(b.clone()), None), ..Default::default() };
        let Ok(projected) = catalog.pivot_source(&probe, host) else { return false };
        bound_range(catalog, wb, &projected) == data
            && (data.is_some()
                || match (&found.source, &projected.source) {
                    (PivotSource::Name { name: a, from: x }, PivotSource::Name { name: b, from: y }) => {
                        same_name_dependencies(wb, catalog, (a, *x), (b, *y), 0, &mut std::collections::HashSet::new())
                    }
                    _ => false,
                })
    };
    match catalog.saved_source(&pt.source, host, def, data.map(|(si, _)| si), same_data) {
        SavedSource::Name { name, sheet, original } => {
            let read_as = pt.binding.0.as_ref().and_then(|b| b.read_as.as_ref());
            let read_attrs = read_as.filter(|(text, _)| original && *text == pt.source).map(|(_, attrs)| attrs.clone());
            BoundSource::Name { name, sheet, original, read_attrs, data }
        }
        SavedSource::Range => data.map_or(CONFLICT, |(si, r)| range(si, r, true)),
    }
}

/// A kept cache can reference formulas that native refresh cannot evaluate (for example,
/// OFFSET). Preserve them only if their name and table dependencies survive the projection.
fn same_name_dependencies(
    wb: &Workbook,
    catalog: &Workbook,
    original: (&gridcraft_model::DefinedName, usize),
    projected: (&gridcraft_model::DefinedName, usize),
    depth: usize,
    seen: &mut std::collections::HashSet<(u64, usize)>,
) -> bool {
    use gridcraft_formula::Expr;

    let ((a, x), (b, y)) = (original, projected);
    if a.uid.get() != b.uid.get() || x != y || a.formula.trim_start_matches('=') != b.formula.trim_start_matches('=') {
        return false;
    }
    let key = (a.uid.get(), x);
    if !seen.insert(key) {
        return true;
    }
    if depth == 32 {
        return false;
    }
    let Ok(expr) = gridcraft_formula::parse(&a.formula) else { return false };
    fn lookup<'a>(book: &'a Workbook, text: &str, host: usize) -> Option<&'a gridcraft_model::DefinedName> {
        let (sheet, bare) = gridcraft_core::split_sheet(text);
        match sheet {
            Some(s) => book.sheet_index(&s).and_then(|i| book.name(bare, i)),
            None => book.name(bare, host),
        }
    }
    let table =
        |book: &Workbook, text: &str| book.table(text).map(|(s, t)| (s, book.sheets[s].tables[t].uid.get(), table_range(&book.sheets[s].tables[t])));
    let mut unchanged = true;
    expr.walk(&mut |expr| {
        if !unchanged {
            return;
        }
        let text = match expr {
            Expr::Name(text) | Expr::Call(text, _) => text,
            Expr::Struct(r) => {
                unchanged = table(wb, &r.table) == table(catalog, &r.table);
                return;
            }
            _ => return,
        };
        unchanged = table(wb, text) == table(catalog, text)
            && match (lookup(wb, text, x), lookup(catalog, text, y)) {
                (Some(a), Some(b)) => same_name_dependencies(wb, catalog, (a, a.scope.unwrap_or(x)), (b, b.scope.unwrap_or(y)), depth + 1, seen),
                (None, None) => true,
                _ => false,
            };
    });
    unchanged
}

/// The sheet and range (header row included) of the definition a bound source stands for.
fn bound_range(wb: &Workbook, cells: &Workbook, found: &FoundSource<'_>) -> Option<(usize, RangeRef)> {
    match found.source {
        PivotSource::Text(_) => None,
        PivotSource::Table { sheet, table } => Some((sheet, table_range(wb.sheet(sheet)?.tables.get(table)?)?)),
        PivotSource::Name { name, from } => resolve_source(wb, cells, &name.formula, from, 1),
    }
}

/// The attributes of the `worksheetSource` a bound source is written as; `None` for one written
/// from its text, or that can't be written.
fn source_attrs(wb: &Workbook, bound: &BoundSource) -> Option<String> {
    match bound {
        BoundSource::Name { read_attrs: Some(attrs), .. } => {
            let mut xml = format!("name=\"{}\"", esc_attr(&attrs.name));
            if let Some(sheet) = &attrs.sheet {
                let _ = write!(xml, " sheet=\"{}\"", esc_attr(sheet));
            }
            if let Some(reference) = &attrs.reference {
                let _ = write!(xml, " ref=\"{}\"", esc_attr(reference));
            }
            Some(xml)
        }
        BoundSource::Name { name, sheet: Some(sheet), .. } => {
            Some(format!("name=\"{}\" sheet=\"{}\"", esc_attr(name), esc_attr(&crate::xml::encode_xstring(sheet))))
        }
        BoundSource::Name { name, sheet: None, .. } => Some(format!("name=\"{}\"", esc_attr(name))),
        BoundSource::Range { si, r, .. } => Some(range_source_attrs(&wb.sheet(*si)?.name, *r)),
        BoundSource::Text | BoundSource::Hidden(_) => None,
    }
}

/// Resolves the source of `pt`, a PivotTable on the `host`th sheet, to (sheet, range including
/// the header row, worksheetSource XML): the definition it stands for
/// ([`Workbook::pivot_source`]), written as [`bound_source`] says, or its text when it is bound
/// to none.
fn resolve_pivot(wb: &Workbook, catalog: &Workbook, pt: &PivotTable, host: usize) -> Option<(usize, RangeRef, String)> {
    let found = wb.pivot_source(pt, host).ok()?;
    let bound = bound_source(wb, catalog, pt, host, &found);
    let (si, r) = match &bound {
        BoundSource::Range { si, r, .. } => (*si, *r),
        BoundSource::Name { data, .. } => (*data)?,
        BoundSource::Text | BoundSource::Hidden(_) => return None,
    };
    let attrs = source_attrs(wb, &bound)?;
    Some((si, r, format!("<worksheetSource {attrs}/>")))
}

/// The source range of table `tb` (header row included, totals row not); `None` for a table
/// without a header row.
fn table_range(tb: &gridcraft_model::Table) -> Option<RangeRef> {
    if !tb.header_row {
        return None;
    }
    let end_row = tb.range.end.row.saturating_sub(tb.totals_row as u32).max(tb.range.start.row);
    Some(RangeRef::new(tb.range.start, CellRef::new(end_row, tb.range.end.col)))
}

/// Resolves source text using native refresh's lookup rules, without formatting XML.
pub(crate) fn resolve_source(wb: &Workbook, cells: &Workbook, text: &str, default_sheet: usize, depth: u32) -> Option<(usize, RangeRef)> {
    let t = text.trim().trim_start_matches('=').trim();
    if t.is_empty() || depth > 4 {
        return None;
    }
    if let Some((si, ti)) = wb.table(t) {
        return Some((si, table_range(wb.sheet(si)?.tables.get(ti)?)?));
    }
    let (sheet, body) = gridcraft_core::split_sheet(t);
    if let Some(r) = RangeRef::parse(body) {
        let si = match &sheet {
            Some(n) => wb.sheet_index(n)?,
            None => default_sheet,
        };
        let r = if r.is_full_cols() || r.is_full_rows() { r.intersection(&cells.sheet(si)?.used_range()?)? } else { r };
        return Some((si, r));
    }
    match sheet {
        // `Data!rData`: the name of sheet `Data` only (`worksheetSource name sheet`), never a
        // same-named one of the workbook or of the PivotTable's sheet.
        Some(s) => {
            let scope = wb.sheet_index(&s)?;
            let n = wb.name_in_scope(body, Some(scope))?;
            resolve_source(wb, cells, &n.formula, scope, depth + 1)
        }
        None => {
            let n = wb.name(t, default_sheet)?;
            resolve_source(wb, cells, &n.formula, default_sheet, depth + 1)
        }
    }
}

fn range_source_attrs(sheet: &str, r: RangeRef) -> String {
    format!("ref=\"{}\" sheet=\"{}\"", r.a1(), esc_attr(&crate::xml::encode_xstring(sheet)))
}

struct PassthroughPivotMeta<'a> {
    pivot_id: u32,
    table_part: &'a str,
    cache_part: &'a str,
    external_source: bool,
    orig_source: &'a str,
}

fn parse_passthrough_meta(xml: &str) -> Option<PassthroughPivotMeta<'_>> {
    let mut it = xml.splitn(5, '\t');
    let pivot_id = it.next()?.parse::<u32>().ok()?;
    let table_part = it.next()?;
    let cache_part = it.next()?;
    let external_source = it.next()? == "1";
    let orig_source = it.next()?;
    Some(PassthroughPivotMeta { pivot_id, table_part, cache_part, external_source, orig_source })
}

fn find_passthrough_meta<'a>(p: &'a gridcraft_model::Preserved, pt: &PivotTable) -> Option<PassthroughPivotMeta<'a>> {
    p.elements
        .iter()
        .filter(|e| e.slot == crate::passthrough::SLOT_PIVOT_PASSTHROUGH)
        .filter_map(|e| parse_passthrough_meta(&e.xml))
        .find(|m| m.pivot_id == pt.id && m.orig_source == pt.source)
}

fn has_external_preserved(sheet: &gridcraft_model::Sheet, pt: &PivotTable) -> bool {
    sheet.preserved.as_deref().and_then(|p| find_passthrough_meta(p, pt)).is_some_and(|m| m.external_source)
}

/// Whether a PivotChart names the PivotTable `name` of sheet `sheet_name`: a chart of the model (a
/// kept chart part goes back only while its chart is as read) or a chart part kept as the file
/// had it (a kept chart sheet's).
fn pivot_named_elsewhere(wb: &Workbook, sheet_name: &str, name: &str) -> bool {
    let names_it = |link: &str| {
        let link = link.trim();
        let link = link.strip_prefix('[').and_then(|r| r.split_once(']')).map_or(link, |(_, rest)| rest);
        let (sheet, table) = gridcraft_core::split_sheet(link);
        same(table, name) && sheet.is_none_or(|s| same(&s, sheet_name))
    };
    let kept_link = |data: &[u8]| -> Option<String> {
        if !data.windows(b"pivotSource".len()).any(|w| w == b"pivotSource") {
            return None;
        }
        let root = crate::xml::parse(data).ok()?;
        Some(root.child("pivotSource")?.child("name")?.text.clone())
    };
    wb.sheets.iter().flat_map(|s| s.charts.iter()).filter_map(|c| c.pivot.as_deref()).any(names_it)
        || wb
            .sheets
            .iter()
            .filter_map(|s| s.preserved.as_deref())
            .chain(wb.preserved.as_deref())
            .flat_map(|p| p.parts.iter())
            .filter_map(|part| kept_link(&part.data))
            .any(|link| names_it(&link))
}

/// Rewrites a preserved `<pivotTableDefinition>` XML part via `craft_xml` so its `cacheId`,
/// `name`, and `<location ref="..."/>` stay in sync with the workbook model (e.g. after row
/// insertions, moves, or renames).
pub(crate) fn rewrite_preserved_pivot_table(data: &[u8], pt: &PivotTable, new_id: u32) -> Vec<u8> {
    let Ok(mut root) = craft_xml::parse(data) else {
        return data.to_vec();
    };
    if !root.is(craft_xml::Local("pivotTableDefinition")) {
        return data.to_vec();
    }
    root.set_attr("cacheId", new_id);
    if !pt.name.is_empty() {
        root.set_attr("name", &pt.name);
    }
    if let Some(loc_el) = root.child_mut(craft_xml::Local("location")) {
        let orig_loc = loc_el.attr("ref").and_then(|r| RangeRef::parse(&r.replace('$', "")));
        let new_loc = match (pt.last_range, orig_loc) {
            (Some(lr), Some(orig)) if lr.end.row < pt.anchor.row || lr.end.col < pt.anchor.col => {
                let dr = orig.end.row.saturating_sub(orig.start.row);
                let dc = orig.end.col.saturating_sub(orig.start.col);
                RangeRef::new(pt.anchor, CellRef::new(pt.anchor.row.saturating_add(dr), pt.anchor.col.saturating_add(dc)))
            }
            (Some(lr), _) => RangeRef::new(pt.anchor, CellRef::new(lr.end.row.max(pt.anchor.row), lr.end.col.max(pt.anchor.col))),
            (None, Some(orig)) => {
                let dr = orig.end.row.saturating_sub(orig.start.row);
                let dc = orig.end.col.saturating_sub(orig.start.col);
                RangeRef::new(pt.anchor, CellRef::new(pt.anchor.row.saturating_add(dr), pt.anchor.col.saturating_add(dc)))
            }
            (None, None) => RangeRef::new(pt.anchor, pt.anchor),
        };
        loc_el.set_attr("ref", new_loc.a1());
    }
    let mut out = String::with_capacity(data.len() + 32);
    out.push_str(XML_DECL);
    root.write_xml(&mut out);
    out.into_bytes()
}

fn header_text(v: &Value) -> String {
    match v {
        Value::Empty => String::new(),
        v => label(v).trim().to_string(),
    }
}

/// Whether a slicer on `field` of `pt` can be written: the PivotTable's cache can be built and its
/// source has the field.
pub(crate) fn slicer_field_ok(wb: &Workbook, catalog: &Workbook, pt: &PivotTable, pivot_sheet: usize, field: &str) -> bool {
    let Some((si, r, _)) = resolve_pivot(wb, catalog, pt, pivot_sheet) else { return false };
    let Some(sh) = wb.sheet(si) else { return false };
    r.count() <= MAX_SOURCE_CELLS && (r.start.col..=r.end.col).any(|c| same(&header_text(&sh.value(CellRef::new(r.start.row, c)).scalar()), field))
}

/// Whether the PivotTables `members` (sheet, index) can be written with one pivot cache, as the
/// PivotTables a slicer connects must be: they have the same source (written the same way) and
/// the same calculated fields (a cache's calculated fields are read back into each of its
/// tables), and a date-grouped field (which a cache groups for all its tables) has the same base
/// grouping (the finest level, on the axes or by the filters) in every table that uses it,
/// `slicer_fields` counting as used by all.
pub(crate) fn can_share(wb: &Workbook, catalog: &Workbook, members: &[(usize, usize)], slicer_fields: &[String]) -> bool {
    let pts: Vec<(&PivotTable, usize)> = members.iter().filter_map(|&(si, pi)| Some((wb.sheet(si)?.pivots.get(pi)?, si))).collect();
    if pts.len() != members.len() {
        return false;
    }
    let mut source: Option<(usize, RangeRef, String)> = None;
    for (pt, si) in &pts {
        let Some(here) = resolve_pivot(wb, catalog, pt, *si) else { return false };
        if source.as_ref().is_some_and(|x| *x != here) {
            return false;
        }
        source = Some(here);
    }
    // The base grouping a table gives a column (finest of its axis fields' and its filter's).
    let base = |pt: &PivotTable, col: &str| -> Option<PivotDateGroup> {
        let axis = pt.rows.iter().chain(pt.columns.iter()).filter(|f| same(&f.source_col, col)).map(|f| f.date_group);
        axis.chain(pt.filters.iter().filter(|f| same(&f.source_col, col)).map(|f| pt.filter_group(f))).min_by_key(|g| g.coarseness())
    };
    let uses = |pt: &PivotTable, col: &str| base(pt, col).is_some() || slicer_fields.iter().any(|f| same(f, col));
    for (pt, _) in &pts {
        let cols = pt.rows.iter().chain(pt.columns.iter()).map(|f| &f.source_col).chain(pt.filters.iter().map(|f| &f.source_col));
        for col in cols {
            let want = base(pt, col);
            if want.is_some_and(|g| g != PivotDateGroup::None) && pts.iter().any(|(o, _)| uses(o, col) && base(o, col) != want) {
                return false;
            }
        }
    }
    let formula = |f: &str| f.trim().trim_start_matches('=').trim().to_lowercase();
    let calc = |pt: &PivotTable| -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = pt.calculated_fields.iter().map(|cf| (cf.name.trim().to_lowercase(), formula(&cf.formula))).collect();
        v.sort();
        v.dedup_by(|a, b| a.0 == b.0);
        v
    };
    let first = pts.first().map(|(pt, _)| calc(pt)).unwrap_or_default();
    pts.iter().all(|(pt, _)| calc(pt) == first)
}

/// The cache of `tables` (PivotTable, its sheet), which [`can_share`] one, and each table's axis
/// map. `slicer_fields`: fields slicers filter, which need shared items.
fn build_cache(wb: &Workbook, catalog: &Workbook, tables: &[(&PivotTable, usize)], slicer_fields: &[String]) -> Option<(Cache, Vec<AxisMap>)> {
    let (first, pivot_sheet) = tables.first()?;
    let (si, r, source_xml) = resolve_pivot(wb, catalog, first, *pivot_sheet)?;
    if r.count() > MAX_SOURCE_CELLS {
        return None;
    }
    let sh = wb.sheet(si)?;
    let (mut fields, rows) = source_fields_and_rows(sh, r);
    let find = |fields: &[CField], name: &str| fields.iter().position(|f| f.col.is_some() && same(&f.name, name));

    // How dates are grouped, by the axis fields and the filters (a filtered field in no area keeps
    // its grouping): per base column, the base field takes the finest grouping and coarser ones
    // become extra (non-database) fields chained through `par`, as Excel lays them out.
    let used: Vec<(&str, PivotDateGroup)> = tables
        .iter()
        .flat_map(|(pt, _)| {
            let axis = pt.rows.iter().chain(pt.columns.iter()).map(|f| (f.source_col.as_str(), f.date_group));
            axis.chain(pt.filters.iter().map(|f| (f.source_col.as_str(), pt.filter_group(f))))
        })
        .collect();
    apply_date_groupings(&mut fields, &used, wb.date_system);
    let mut axis_maps: Vec<AxisMap> = Vec::with_capacity(tables.len());
    for (pt, _) in tables {
        let mut axis_map: AxisMap = Vec::with_capacity(pt.rows.len() + pt.columns.len());
        for pf in pt.rows.iter().chain(pt.columns.iter()) {
            let Some(b) = find(&fields, &pf.source_col) else {
                axis_map.push(None);
                continue;
            };
            let grouped = fields.iter().position(|f| f.group.as_ref().is_some_and(|g| g.base == b && g.by == pf.date_group));
            match grouped {
                Some(i) if pf.date_group != PivotDateGroup::None => axis_map.push(Some(i)),
                _ => {
                    if let Some(f) = fields.get_mut(b)
                        && f.group.is_none()
                    {
                        f.itemized = true;
                    }
                    axis_map.push(Some(b));
                }
            }
        }
        axis_maps.push(axis_map);
        // Page fields (filters not on an axis) need items too.
        for f in &pt.filters {
            let on_axis = pt.rows.iter().chain(pt.columns.iter()).any(|a| same(&a.source_col, &f.source_col));
            if !on_axis
                && let Some(i) = find(&fields, &f.source_col)
                && let Some(cf) = fields.get_mut(i)
            {
                cf.itemized = true;
            }
        }
    }
    let slicer_idx: Vec<usize> = slicer_fields.iter().filter_map(|n| find(&fields, n)).collect();
    for &i in &slicer_idx {
        if let Some(f) = fields.get_mut(i) {
            f.itemized = true;
        }
    }
    for f in fields.iter_mut() {
        if f.group.is_some() {
            f.itemized = false;
        } else if f.col.is_some() && (f.stats.text || f.stats.boolean || f.stats.error) {
            f.itemized = true;
        }
    }
    // Shared items, in order of first appearance.
    for &row in &rows {
        for f in fields.iter_mut().filter(|f| f.itemized) {
            let c = r.start.col + f.col.unwrap_or(0);
            let v = sh.value(CellRef::new(row, c)).scalar();
            let k = key(&v);
            if !f.index.contains_key(&k) && f.items.len() < MAX_ITEMS {
                f.index.insert(k, f.items.len() as u32);
                f.items.push(v);
            }
        }
    }
    // Records snapshot.
    let db_fields = fields.iter().filter(|f| f.col.is_some()).count() as u64;
    let records = if (rows.len() as u64).saturating_mul(db_fields) <= MAX_RECORD_CELLS {
        let mut s = String::new();
        for &row in &rows {
            s.push_str("<r>");
            for f in fields.iter().filter(|f| f.col.is_some()) {
                let c = r.start.col + f.col.unwrap_or(0);
                let v = sh.value(CellRef::new(row, c)).scalar();
                if f.itemized {
                    match f.index.get(&key(&v)) {
                        Some(i) => {
                            let _ = write!(s, "<x v=\"{i}\"/>");
                        }
                        None => s.push_str(&item_xml(&v, wb.date_system, false)),
                    }
                } else {
                    s.push_str(&item_xml(&v, wb.date_system, f.group.is_some()));
                }
            }
            s.push_str("</r>");
        }
        Some((rows.len() as u64, s))
    } else {
        None
    };
    // Calculated fields come after the database and grouping fields.
    for cf in tables.iter().flat_map(|(pt, _)| pt.calculated_fields.iter()) {
        let f = cf.formula.trim();
        let f = f.strip_prefix('=').unwrap_or(f).trim();
        if cf.name.trim().is_empty() || f.is_empty() || fields.iter().any(|x| same(&x.name, &cf.name)) {
            continue;
        }
        fields.push(CField {
            name: cf.name.clone(),
            col: None,
            stats: Stats::default(),
            items: vec![],
            index: HashMap::new(),
            itemized: false,
            group: None,
            formula: Some(f.to_string()),
        });
    }
    Some((
        Cache {
            cache_id: first.cache_id.0,
            source_type: "worksheet",
            source_sheet: si,
            source_range: r,
            fields,
            source_xml,
            records,
            slicer_fields: slicer_idx,
            slicer_id: tables.iter().any(|(pt, _)| pt.had_x14_cache_id.0).then_some(0),
        },
        axis_maps,
    ))
}

/// The `consolidation` element of `c`, the consolidation of a PivotTable on the `host`th sheet
/// (ECMA-376 Part 1 §18.10.1.21): each range as `ref` and `sheet`, or a defined name as `name`
/// (with `sheet` for a sheet's name). Err(the range's text) for a range that doesn't resolve.
fn consolidation_xml(wb: &Workbook, host: usize, c: &PivotConsolidation) -> Result<String, String> {
    let mut s = String::from("<consolidation");
    if !c.auto_page {
        s.push_str(" autoPage=\"0\"");
    }
    s.push('>');
    if !c.pages.is_empty() {
        let _ = write!(s, "<pages count=\"{}\">", c.pages.len());
        for page in &c.pages {
            let _ = write!(s, "<page count=\"{}\">", page.len());
            for item in page {
                let _ = write!(s, "<pageItem name=\"{}\"/>", cached_attr(item));
            }
            s.push_str("</page>");
        }
        s.push_str("</pages>");
    }
    let _ = write!(s, "<rangeSets count=\"{}\">", c.ranges.len());
    for r in &c.ranges {
        let text = r.source.trim().trim_start_matches('=').trim();
        if resolve_source(wb, wb, text, host, 0).is_none() {
            return Err(r.source.clone());
        }
        s.push_str("<rangeSet");
        for (k, item) in r.items.iter().enumerate() {
            if let Some(i) = item {
                let _ = write!(s, " i{}=\"{i}\"", k + 1);
            }
        }
        let (sheet, body) = gridcraft_core::split_sheet(text);
        match RangeRef::parse(&body.replace('$', "")) {
            Some(range) => {
                let sheet = sheet.map_or_else(|| wb.sheet(host).map_or(String::new(), |s| s.name.clone()), |s| s.to_string());
                let _ = write!(s, " ref=\"{}\" sheet=\"{}\"", range.a1(), cached_attr(&sheet));
            }
            None => {
                let _ = write!(s, " name=\"{}\"", cached_attr(body));
                if let Some(sheet) = sheet {
                    let _ = write!(s, " sheet=\"{}\"", cached_attr(&sheet));
                }
            }
        }
        s.push_str("/>");
    }
    s.push_str("</rangeSets></consolidation>");
    Ok(s)
}

/// The cache of a PivotTable `pt` on the `si`th sheet made from consolidation ranges or scenarios,
/// written from the model's cache `cached`: every field with its shared items in the model's
/// order, and the records (an `<x>` for a value that is one of its field's shared items).
fn cached_cache(cached: &PivotCachedSource, pt: &PivotTable, si: usize, source_type: &'static str, source_xml: String, sys: DateSystem) -> Cache {
    let mut fields: Vec<CField> = cached
        .fields
        .iter()
        .enumerate()
        .map(|(k, f)| {
            let mut stats = Stats::default();
            for v in &f.items {
                stats.add(v);
            }
            CField {
                name: f.name.clone(),
                col: Some(k as u32),
                stats,
                items: f.items.clone(),
                index: HashMap::new(),
                itemized: !f.items.is_empty(),
                group: None,
                formula: None,
            }
        })
        .collect();
    let records = cached.records.as_ref().filter(|_| cached.options.save_data != Some(false)).map(|records| {
        let index: Vec<_> = cached
            .fields
            .iter()
            .map(|f| {
                let mut idx = HashMap::new();
                for (i, v) in f.items.iter().enumerate() {
                    idx.entry(cached_key(v, f.item_dates.get(&i).map(AsRef::as_ref))).or_insert(i);
                }
                idx
            })
            .collect();
        let mut s = String::new();
        for (row, rec) in records.iter().enumerate() {
            let dates = cached.record_dates.get(&row);
            s.push_str("<r>");
            for (col, (v, f)) in rec.iter().zip(&mut fields).enumerate() {
                f.stats.add(v);
                let date = dates.and_then(|d| d.get(&col)).map(AsRef::as_ref);
                match index[col].get(&cached_key(v, date)) {
                    Some(i) => {
                        let _ = write!(s, "<x v=\"{i}\"/>");
                    }
                    None => write_cached_item(&mut s, v, date, sys),
                }
            }
            s.push_str("</r>");
        }
        (records.len() as u64, s)
    });
    Cache {
        cache_id: pt.cache_id.0,
        source_type,
        source_sheet: si,
        source_range: RangeRef::default(),
        fields,
        source_xml,
        records,
        slicer_fields: vec![],
        slicer_id: None,
    }
}

#[derive(PartialEq, Eq, Hash)]
enum CachedKey<'a> {
    Date(&'a str),
    Text(&'a str),
    Other(Key),
}

fn cached_key<'a>(v: &'a Value, date: Option<&'a str>) -> CachedKey<'a> {
    match (v, date) {
        (_, Some(date)) => CachedKey::Date(date),
        (Value::Text(t), _) => CachedKey::Text(t),
        _ => CachedKey::Other(key(v)),
    }
}

fn cached_attr(text: &str) -> String {
    esc_attr(&crate::xml::encode_xstring(text))
}

fn write_cached_item(s: &mut String, v: &Value, date: Option<&str>, sys: DateSystem) {
    if let Some(date) = date {
        let _ = write!(s, "<d v=\"{}\"/>", esc_attr(date));
    } else if let Value::Text(t) = v {
        let _ = write!(s, "<s v=\"{}\"/>", cached_attr(t));
    } else if let Value::Number(n) = v {
        let _ = write!(s, "<n v=\"{n}\"/>");
    } else {
        s.push_str(&item_xml(v, sys, false));
    }
}

fn group_items(sys: DateSystem, by: PivotDateGroup, start: f64, end: f64) -> Vec<String> {
    let mut v = vec![format!("<{}", mdy(sys, start))];
    match by {
        PivotDateGroup::Years => {
            let y0 = datetime_from_serial(sys, start).map(|d| d.year).unwrap_or(1900);
            let y1 = datetime_from_serial(sys, end - 1.0).map(|d| d.year).unwrap_or(y0).max(y0);
            for y in y0..=y1.min(y0 + 10_000) {
                v.push(y.to_string());
            }
        }
        PivotDateGroup::Quarters => v.extend((1..=4).map(|q| format!("Qtr{q}"))),
        PivotDateGroup::Months => v.extend(MONTHS.iter().map(ToString::to_string)),
        PivotDateGroup::Days | PivotDateGroup::None => {
            const DAYS: [u32; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            for (m, n) in MONTHS.iter().zip(DAYS) {
                for d in 1..=n {
                    v.push(format!("{d}-{m}"));
                }
            }
        }
    }
    v.push(format!(">{}", mdy(sys, end)));
    v
}

/// A cache value element (`<n>`, `<s>`, `<m>`…); `date` writes numbers as `<d>`.
fn item_xml(v: &Value, sys: DateSystem, date: bool) -> String {
    match v {
        Value::Empty => "<m/>".into(),
        Value::Number(n) => {
            if date && let Some(d) = iso(sys, *n) {
                return format!("<d v=\"{d}\"/>");
            }
            format!("<n v=\"{}\"/>", crate::xml::num(*n))
        }
        Value::Text(t) => format!("<s v=\"{}\"/>", esc_attr(t)),
        Value::Bool(b) => format!("<b v=\"{}\"/>", u8::from(*b)),
        Value::Error(e) => format!("<e v=\"{}\"/>", esc_attr(e.as_str())),
        Value::Array(_) => item_xml(&v.scalar(), sys, date),
    }
}

fn optional_bool(s: &mut String, name: &str, value: Option<bool>) {
    if let Some(v) = value {
        let _ = write!(s, " {name}=\"{}\"", u8::from(v));
    }
}

fn write_imported_shared_attrs(s: &mut String, st: &gridcraft_model::PivotSharedItems) {
    for (name, value) in [
        ("containsSemiMixedTypes", st.semi_mixed),
        ("containsNonDate", st.non_date),
        ("containsDate", st.date),
        ("containsString", st.string),
        ("containsBlank", st.blank),
        ("containsMixedTypes", st.mixed),
        ("containsNumber", st.number),
        ("containsInteger", st.integer),
        ("longText", st.long_text),
    ] {
        optional_bool(s, name, value);
    }
    for (name, value) in [("minValue", st.min_value), ("maxValue", st.max_value)] {
        if let Some(v) = value {
            let _ = write!(s, " {name}=\"{v}\"");
        }
    }
    for (name, value) in [("minDate", &st.min_date), ("maxDate", &st.max_date)] {
        if let Some(v) = value {
            let _ = write!(s, " {name}=\"{}\"", esc_attr(v));
        }
    }
}

fn write_cached_options(s: &mut String, cached: &PivotCachedSource, has_records: bool) {
    let o = &cached.options;
    optional_bool(s, "refreshOnLoad", o.refresh_on_load);
    optional_bool(s, "enableRefresh", o.enable_refresh);
    optional_bool(s, "invalid", o.invalid);
    optional_bool(s, "upgradeOnRefresh", o.upgrade_on_refresh);
    if let Some(limit) = o.missing_items_limit {
        let _ = write!(s, " missingItemsLimit=\"{limit}\"");
    }
    if has_records {
        optional_bool(s, "saveData", o.save_data);
    } else if let Some(count) = o.unsaved_record_count {
        let _ = write!(s, " recordCount=\"{count}\"");
    }
}

fn write_field_group(s: &mut String, g: &Group, sys: DateSystem) {
    s.push_str("<fieldGroup");
    if let Some(p) = g.par {
        let _ = write!(s, " par=\"{p}\"");
    }
    let _ = write!(s, " base=\"{}\">", g.base);
    let _ = write!(s, "<rangePr groupBy=\"{}\"", group_by_name(g.by));
    if let (Some(a), Some(b)) = (iso(sys, g.start), iso(sys, g.end)) {
        let _ = write!(s, " startDate=\"{a}\" endDate=\"{b}\"");
    }
    let _ = write!(s, "/><groupItems count=\"{}\">", g.items.len());
    for it in &g.items {
        let _ = write!(s, "<s v=\"{}\"/>", esc_attr(it));
    }
    s.push_str("</groupItems></fieldGroup>");
}

fn cache_xml(
    c: &Cache,
    records_rid: Option<&str>,
    sys: DateSystem,
    refresh_on_load: bool,
    mut cached: Option<(&PivotCachedSource, &mut crate::styles::NumFmts)>,
) -> String {
    let mut s = format!("{XML_DECL}<pivotCacheDefinition xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"");
    match (records_rid, &c.records) {
        (Some(rid), Some((count, _))) => {
            let _ = write!(s, " r:id=\"{rid}\" recordCount=\"{count}\"");
        }
        _ => s.push_str(" saveData=\"0\""),
    }
    if refresh_on_load {
        s.push_str(" refreshOnLoad=\"1\"");
    }
    if let Some((cached, _)) = &cached {
        write_cached_options(&mut s, cached, records_rid.is_some());
    }
    s.push_str(" refreshedBy=\"GridCraft\" createdVersion=\"6\" refreshedVersion=\"6\" minRefreshableVersion=\"3\">");
    if c.source_xml.is_empty() {
        let _ = write!(s, "<cacheSource type=\"{}\"/>", c.source_type);
    } else {
        let _ = write!(s, "<cacheSource type=\"{}\">{}</cacheSource>", c.source_type, c.source_xml);
    }
    let _ = write!(s, "<cacheFields count=\"{}\">", c.fields.len());
    for (i, f) in c.fields.iter().enumerate() {
        let mut cached_field = None;
        if let Some((cached, fmts)) = &mut cached
            && let Some(field) = cached.fields.get(i)
        {
            cached_field = Some(field);
            let _ = write!(s, "<cacheField name=\"{}\"", cached_attr(&f.name));
            if let Some(fmt) = &field.format {
                let id = fmt.builtin_id().unwrap_or_else(|| fmts.id(fmt.as_str()));
                let _ = write!(s, " numFmtId=\"{id}\"");
            }
            if field.shared.is_none() && field.items.is_empty() {
                s.push_str("/>");
                continue;
            }
        } else {
            let fmt = if f.group.is_some() { 14 } else { 0 };
            let _ = write!(s, "<cacheField name=\"{}\" numFmtId=\"{fmt}\"", esc_attr(&f.name));
        }
        if let Some(formula) = &f.formula {
            let _ = write!(s, " formula=\"{}\"", esc_attr(formula));
        }
        if f.col.is_none() {
            s.push_str(" databaseField=\"0\"");
        }
        s.push('>');
        let st = &f.stats;
        if f.col.is_some() {
            s.push_str("<sharedItems");
            if let Some(st) = cached_field.and_then(|f| f.shared.as_ref()) {
                write_imported_shared_attrs(&mut s, st);
            } else if let Some(g) = &f.group {
                s.push_str(" containsSemiMixedTypes=\"0\" containsNonDate=\"0\" containsDate=\"1\" containsString=\"0\"");
                if st.blank {
                    s.push_str(" containsBlank=\"1\"");
                }
                if let (Some(a), Some(b)) = (iso(sys, st.min), iso(sys, st.max)) {
                    let _ = write!(s, " minDate=\"{a}\" maxDate=\"{b}\"");
                }
                let _ = g;
            } else {
                if !st.strings() && !st.blank {
                    s.push_str(" containsSemiMixedTypes=\"0\"");
                }
                if !st.strings() {
                    s.push_str(" containsString=\"0\"");
                }
                if st.blank {
                    s.push_str(" containsBlank=\"1\"");
                }
                if st.kinds() > 1 {
                    s.push_str(" containsMixedTypes=\"1\"");
                }
                if st.number {
                    s.push_str(" containsNumber=\"1\"");
                    if !st.non_int {
                        s.push_str(" containsInteger=\"1\"");
                    }
                    let _ = write!(s, " minValue=\"{}\" maxValue=\"{}\"", crate::xml::num(st.min), crate::xml::num(st.max));
                }
                if st.long {
                    s.push_str(" longText=\"1\"");
                }
            }
            if f.itemized {
                let _ = write!(s, " count=\"{}\">", f.items.len());
                for (i, v) in f.items.iter().enumerate() {
                    if let Some(field) = cached_field {
                        write_cached_item(&mut s, v, field.item_dates.get(&i).map(AsRef::as_ref), sys);
                    } else {
                        s.push_str(&item_xml(v, sys, false));
                    }
                }
                s.push_str("</sharedItems>");
            } else {
                s.push_str("/>");
            }
        }
        if let Some(g) = &f.group {
            write_field_group(&mut s, g, sys);
        }
        s.push_str("</cacheField>");
    }
    s.push_str("</cacheFields>");
    if let Some(id) = c.slicer_id {
        let _ = write!(
            s,
            "<extLst><ext uri=\"{EXT_X14_CACHE_ID}\" xmlns:x14=\"{NS_X14}\"><x14:pivotCacheDefinition pivotCacheId=\"{id}\"/></ext></extLst>"
        );
    }
    s.push_str("</pivotCacheDefinition>");
    s
}

/// A field's `<items>` order (cache item indexes): its manual order when it isn't auto-sorted
/// (unlisted items after), else cache order.
fn written_order(labels: &[String], af: Option<&PivotField>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..labels.len()).collect();
    if let Some(af) = af.filter(|f| f.sort == PivotSort::None && !f.item_order.is_empty()) {
        let mut rank: HashMap<String, usize> = HashMap::with_capacity(af.item_order.len());
        for (r, o) in af.item_order.iter().enumerate() {
            rank.entry(o.to_lowercase()).or_insert(r);
        }
        order.sort_by_cached_key(|x| labels.get(*x).and_then(|l| rank.get(&l.to_lowercase()).copied()).unwrap_or(usize::MAX));
    }
    order
}

fn table_xml(pt: &PivotTable, idx: usize, cache_id: u32, c: &Cache, axis_map: &[Option<usize>], fmt_id: &dyn Fn(&NumFmt) -> Option<u32>) -> String {
    let find_db = |name: &str| c.fields.iter().position(|f| f.col.is_some() && same(&f.name, name));
    let row_idx: Vec<usize> = axis_map.iter().take(pt.rows.len()).filter_map(|x| *x).collect();
    let col_idx: Vec<usize> = axis_map.iter().skip(pt.rows.len()).filter_map(|x| *x).collect();
    // Filters go on the cache field holding their items: the axis field at the filter's date
    // level, else the field grouped at that level, else the base field. On a field in Rows or
    // Columns, or a hidden filter (a slicer's), they're hidden items; otherwise a page field.
    let mut hidden: HashMap<usize, &PivotFilter> = HashMap::new();
    let mut pages: Vec<(usize, &PivotFilter)> = Vec::new();
    for f in &pt.filters {
        let g = pt.filter_group(f);
        let mut axis = pt.rows.iter().chain(pt.columns.iter());
        let on_axis = axis.clone().any(|a| same(&a.source_col, &f.source_col));
        let level = axis.position(|a| same(&a.source_col, &f.source_col) && a.date_group == g).and_then(|p| axis_map.get(p).copied().flatten());
        let grouped = || {
            let b = find_db(&f.source_col)?;
            c.fields.iter().position(|cf| cf.group.as_ref().is_some_and(|gr| gr.base == b && gr.by == g))
        };
        let Some(i) = level.or_else(grouped).or_else(|| find_db(&f.source_col)) else { continue };
        if on_axis || f.hidden {
            hidden.insert(i, f);
        } else if !pages.iter().any(|(j, _)| *j == i) {
            pages.push((i, f));
            hidden.insert(i, f);
        }
    }
    let find_calc = |name: &str| c.fields.iter().position(|f| f.formula.is_some() && same(&f.name, name));
    let vals: Vec<(usize, &PivotValue)> =
        pt.values.iter().filter_map(|v| find_db(&v.source_col).or_else(|| find_calc(&v.source_col)).map(|i| (i, v))).collect();

    let compact = pt.layout == PivotLayout::Compact;
    let name = if pt.name.trim().is_empty() { format!("PivotTable{}", idx + 1) } else { pt.name.clone() };
    let mut s = format!(
        "{XML_DECL}<pivotTableDefinition xmlns=\"{NS_MAIN}\" name=\"{}\" cacheId=\"{cache_id}\" applyNumberFormats=\"0\" applyBorderFormats=\"0\" applyFontFormats=\"0\" applyPatternFormats=\"0\" applyAlignmentFormats=\"0\" applyWidthHeightFormats=\"1\" dataCaption=\"{}\"",
        esc_attr(&name),
        esc_attr(pt.data_caption.as_deref().unwrap_or("Values"))
    );
    if let Some(c) = &pt.grand_total_caption {
        let _ = write!(s, " grandTotalCaption=\"{}\"", esc_attr(c));
    }
    if let Some(c) = &pt.empty_caption {
        let _ = write!(s, " missingCaption=\"{}\"", esc_attr(c));
    }
    s.push_str(" updatedVersion=\"6\" minRefreshableVersion=\"3\" useAutoFormatting=\"1\" itemPrintTitles=\"1\" createdVersion=\"6\" indent=\"0\"");
    match pt.layout {
        PivotLayout::Compact => s.push_str(" outline=\"1\" outlineData=\"1\""),
        PivotLayout::Outline => s.push_str(" compact=\"0\" compactData=\"0\" outline=\"1\" outlineData=\"1\""),
        PivotLayout::Tabular => s.push_str(" compact=\"0\" compactData=\"0\""),
    }
    if pt.values_on_rows {
        s.push_str(" dataOnRows=\"1\"");
    }
    if !pt.show_headers {
        s.push_str(" showHeaders=\"0\"");
    }
    if !pt.enable_show_details {
        s.push_str(" enableDrill=\"0\"");
    }
    // `rowGrandTotals` is the grand total row below the report (Excel's "On for Columns"),
    // `colGrandTotals` the grand total column at its right ("On for Rows").
    if !pt.grand_totals_cols {
        s.push_str(" rowGrandTotals=\"0\"");
    }
    if !pt.grand_totals_rows {
        s.push_str(" colGrandTotals=\"0\"");
    }
    s.push_str(" multipleFieldFilters=\"0\"");
    if pt.classic_layout {
        s.push_str(" gridDropZones=\"1\"");
    }
    if let Some(c) = &pt.row_header_caption {
        let _ = write!(s, " rowHeaderCaption=\"{}\"", esc_attr(c));
    }
    if let Some(c) = &pt.col_header_caption {
        let _ = write!(s, " colHeaderCaption=\"{}\"", esc_attr(c));
    }
    s.push('>');

    // Location: the body (report filters sit above it).
    let a = pt.anchor;
    let end = pt.last_range.map(|r| r.end).unwrap_or(a);
    let loc = RangeRef::new(a, CellRef::new(end.row.max(a.row), end.col.max(a.col)));
    let k = vals.len();
    // Σ Values (two or more value fields): its index among the written fields of its axis.
    let (row_map, _) = axis_map.split_at(pt.rows.len().min(axis_map.len()));
    let values_at = |map: &[Option<usize>], n: usize| pt.values_position.map_or(n, |p| map.iter().take(p).filter(|x| x.is_some()).count());
    let row_values = (k > 1 && pt.values_on_rows).then(|| values_at(row_map, row_idx.len()));
    // In Columns Σ Values comes after the last field: the column layout doesn't place it elsewhere.
    let col_values = (k > 1 && !pt.values_on_rows).then_some(col_idx.len());
    // The engine shows the Values row and the classic caption row only with field headers on.
    let values_row =
        col_idx.is_empty() && !compact && pt.show_headers && ((col_values.is_some() && pt.show_values_row) || (k == 1 && pt.classic_layout));
    let first_data_row = if col_idx.is_empty() { 1 + usize::from(values_row) } else { 1 + col_idx.len() + usize::from(col_values.is_some()) };
    let row_levels = row_idx.len() + usize::from(row_values.is_some());
    let first_data_col = if row_levels == 0 && col_idx.is_empty() {
        0
    } else if compact {
        1
    } else {
        row_levels.max(1)
    };
    // Two or more value fields in Columns alone: Excel 365 adds a `Values` caption row
    // when field headers are shown. Page-filter layouts retain their classic header row
    // unless the table explicitly hides the Values row.
    let hide_values_row = col_values.is_some() && col_idx.is_empty() && (pages.is_empty() || !pt.show_values_row) && pt.show_headers;
    let first_header_row = usize::from(!hide_values_row);
    let _ = write!(
        s,
        "<location ref=\"{}\" firstHeaderRow=\"{first_header_row}\" firstDataRow=\"{first_data_row}\" firstDataCol=\"{first_data_col}\"",
        loc.a1()
    );
    if !pages.is_empty() {
        let _ = write!(s, " rowPageCount=\"{}\" colPageCount=\"1\"", pages.len());
    }
    s.push_str("/>");

    write_pivot_fields(&mut s, pt, c, axis_map, &row_idx, &col_idx, &pages, &vals, &hidden, fmt_id);
    axis_fields_xml(&mut s, "rowFields", &row_idx, row_values);
    axis_fields_xml(&mut s, "colFields", &col_idx, col_values);
    write_page_fields(&mut s, c, &pages);
    write_data_fields(&mut s, c, &vals, &row_idx, &col_idx, fmt_id);
    s.push_str("<pivotTableStyleInfo");
    if !pt.style.is_empty() {
        let _ = write!(s, " name=\"{}\"", esc_attr(&pt.style));
    }
    let o = pt.style_options;
    let _ = write!(
        s,
        " showRowHeaders=\"{}\" showColHeaders=\"{}\" showRowStripes=\"{}\" showColStripes=\"{}\" showLastColumn=\"{}\"/>",
        u8::from(o.show_row_headers),
        u8::from(o.show_col_headers),
        u8::from(o.show_row_stripes),
        u8::from(o.show_col_stripes),
        u8::from(o.show_last_column),
    );
    let overridden = pt.rows.iter().chain(&pt.columns).any(|f| f.subtotal.is_some_and(|own| own != pt.subtotals));
    if !pt.show_values_row || overridden {
        s.push_str("<extLst>");
        if !pt.show_values_row {
            let _ = write!(s, "<ext uri=\"{EXT_X14_TABLE}\" xmlns:x14=\"{NS_X14}\"><x14:pivotTableDefinition hideValuesRow=\"1\"/></ext>");
        }
        if overridden {
            let _ = write!(
                s,
                "<ext uri=\"{EXT_XPDL_TABLE}\" xmlns:xpdl=\"{NS_XPDL}\"><xpdl:pivotTableDefinition16 EnabledSubtotalsDefault=\"{}\"/></ext>",
                u8::from(pt.subtotals)
            );
        }
        s.push_str("</extLst>");
    }
    s.push_str("</pivotTableDefinition>");
    s
}

fn apply_date_groupings(fields: &mut Vec<CField>, used: &[(&str, PivotDateGroup)], date_system: DateSystem) {
    let find = |fields: &[CField], name: &str| fields.iter().position(|f| f.col.is_some() && same(&f.name, name));
    let groupable = |f: &CField| {
        let s = &f.stats;
        s.number
            && !s.text
            && !s.boolean
            && !s.error
            && datetime_from_serial(date_system, s.min).is_some()
            && datetime_from_serial(date_system, s.max).is_some()
    };
    // (base column field, groupings fine → coarse)
    let mut groupings: Vec<(usize, Vec<PivotDateGroup>)> = Vec::new();
    for &(col, by) in used {
        let Some(b) = find(fields, col) else { continue };
        if by == PivotDateGroup::None || !fields.get(b).is_some_and(groupable) {
            continue;
        }
        match groupings.iter_mut().find(|(x, _)| *x == b) {
            Some((_, v)) => {
                if !v.contains(&by) {
                    v.push(by);
                }
            }
            None => groupings.push((b, vec![by])),
        }
    }
    for (b, list) in groupings.iter_mut() {
        list.sort_by_key(|g| g.coarseness());
        let (min, max) = fields.get(*b).map(|f| (f.stats.min, f.stats.max)).unwrap_or((0.0, 0.0));
        let (start, end) = (min.floor(), max.floor() + 1.0);
        let make = |by: PivotDateGroup| Group { by, base: *b, par: None, start, end, items: group_items(date_system, by, start, end) };
        let mut prev = *b;
        for (k, by) in list.iter().enumerate() {
            if k == 0 {
                if let Some(f) = fields.get_mut(*b) {
                    f.group = Some(make(*by));
                }
                continue;
            }
            let new = fields.len();
            let caption = group_caption(*by);
            let mut n = caption.to_string();
            let mut i = 2;
            while fields.iter().any(|f| same(&f.name, &n)) {
                n = format!("{caption}{i}");
                i += 1;
            }
            if let Some(g) = fields.get_mut(prev).and_then(|f| f.group.as_mut()) {
                g.par = Some(new);
            }
            fields.push(CField {
                name: n,
                col: None,
                stats: Stats::default(),
                items: vec![],
                index: HashMap::new(),
                itemized: false,
                group: Some(make(*by)),
                formula: None,
            });
            prev = new;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_pivot_fields(
    s: &mut String,
    pt: &PivotTable,
    c: &Cache,
    axis_map: &[Option<usize>],
    row_idx: &[usize],
    col_idx: &[usize],
    pages: &[(usize, &PivotFilter)],
    vals: &[(usize, &PivotValue)],
    hidden: &HashMap<usize, &PivotFilter>,
    fmt_id: &dyn Fn(&NumFmt) -> Option<u32>,
) {
    let axis_field = |i: usize| -> Option<&PivotField> {
        let p = axis_map.iter().position(|x| *x == Some(i))?;
        pt.rows.iter().chain(pt.columns.iter()).nth(p)
    };
    let _ = write!(s, "<pivotFields count=\"{}\">", c.fields.len());
    for (i, f) in c.fields.iter().enumerate() {
        s.push_str("<pivotField");
        let axis = if row_idx.contains(&i) {
            Some("axisRow")
        } else if col_idx.contains(&i) {
            Some("axisCol")
        } else if pages.iter().any(|(j, _)| *j == i) {
            Some("axisPage")
        } else {
            None
        };
        if let Some(ax) = axis {
            let _ = write!(s, " axis=\"{ax}\"");
        }
        if vals.iter().any(|(j, _)| *j == i) {
            s.push_str(" dataField=\"1\"");
        }
        if f.formula.is_some() {
            s.push_str(" dragToRow=\"0\" dragToCol=\"0\" dragToPage=\"0\"");
        }
        match pt.layout {
            PivotLayout::Compact => {}
            PivotLayout::Outline => s.push_str(" compact=\"0\""),
            PivotLayout::Tabular => s.push_str(" compact=\"0\" outline=\"0\""),
        }
        if f.group.is_some() {
            s.push_str(" numFmtId=\"14\"");
        } else if let Some(id) = axis_field(i).and_then(|f| f.number_format.as_ref()).and_then(fmt_id) {
            let _ = write!(s, " numFmtId=\"{id}\"");
        }
        let filter = hidden.get(&i).copied();
        let labels = f.item_labels();
        let is_page = axis == Some("axisPage");
        // Hidden items; never hide every item (a field needs one visible item).
        let mut hide: Vec<bool> = match filter.and_then(|f| f.selected.as_ref()) {
            Some(sel) if !(is_page && sel.len() == 1) => labels.iter().map(|l| !sel.iter().any(|x| same(x, l))).collect(),
            _ => vec![false; labels.len()],
        };
        if !hide.is_empty() && hide.iter().all(|h| *h) {
            hide.iter_mut().for_each(|h| *h = false);
        }
        if is_page && hide.iter().any(|h| *h) {
            s.push_str(" multipleItemSelectionAllowed=\"1\"");
        }
        s.push_str(" showAll=\"0\"");
        let af = axis_field(i);
        if let Some(af) = af {
            match af.sort {
                PivotSort::Asc => s.push_str(" sortType=\"ascending\""),
                PivotSort::Desc => s.push_str(" sortType=\"descending\""),
                PivotSort::None => {}
            }
            if let Some(c) = &af.caption {
                let _ = write!(s, " name=\"{}\"", esc_attr(c));
            }
        }
        let subtotals = af.and_then(|f| f.subtotal).unwrap_or(pt.subtotals);
        if !subtotals {
            s.push_str(" defaultSubtotal=\"0\"");
        }
        if !pt.subtotals_top {
            s.push_str(" subtotalTop=\"0\"");
        }
        if axis.is_some() || ((f.itemized || f.group.is_some()) && (hidden.contains_key(&i) || c.slicer_fields.contains(&i))) {
            let collapsed: &[String] = af.map(|f| f.collapsed_items.as_slice()).unwrap_or(&[]);
            let captions: &[(String, String)] = af.map(|f| f.item_captions.as_slice()).unwrap_or(&[]);
            // Items in display order: the manual order (unlisted items after), else cache order.
            let order = written_order(&labels, af);
            let count = labels.len() + usize::from(subtotals);
            let _ = write!(s, "><items count=\"{count}\">");
            for x in order {
                let Some(l) = labels.get(x) else { continue };
                let _ = write!(s, "<item");
                if let Some((_, n)) = captions.iter().find(|(il, _)| same(il, l)) {
                    let _ = write!(s, " n=\"{}\"", esc_attr(n));
                }
                let _ = write!(s, " x=\"{x}\"");
                if hide.get(x).copied().unwrap_or(false) {
                    s.push_str(" h=\"1\"");
                }
                if collapsed.iter().any(|cl| same(cl, l)) {
                    s.push_str(" sd=\"0\"");
                }
                s.push_str("/>");
            }
            if subtotals {
                s.push_str("<item t=\"default\"/>");
            }
            s.push_str("</items>");
            // Sort by a value field: the scope references the Values field's data item, then
            // the other axis's items it takes the values from (index into their `<items>`), as
            // the engine resolves them: outer field first, up to the first field it doesn't
            // name; none when it names an item that isn't there (the grand total).
            write_auto_sort_scope(s, pt, c, axis_map, vals, af);
            if af.is_some_and(|f| f.repeat_labels) {
                let _ =
                    write!(s, "<extLst><ext uri=\"{EXT_X14_FIELD}\" xmlns:x14=\"{NS_X14}\"><x14:pivotField fillDownLabels=\"1\"/></ext></extLst>");
            }
            s.push_str("</pivotField>");
        } else {
            s.push_str("/>");
        }
    }
    s.push_str("</pivotFields>");
}

fn write_auto_sort_scope(
    s: &mut String,
    pt: &PivotTable,
    c: &Cache,
    axis_map: &[Option<usize>],
    vals: &[(usize, &PivotValue)],
    af: Option<&PivotField>,
) {
    let Some(d) =
        af.filter(|f| f.sort != PivotSort::None).and_then(|f| f.sort_by.as_deref()).and_then(|n| vals.iter().position(|(_, v)| same(&v.name, n)))
    else {
        return;
    };
    let mut refs = vec![(VALUES_FIELD.to_string(), d)];
    if let Some(af) = af {
        let on_rows = pt.rows.iter().any(|r| std::ptr::eq(r, af));
        let (others, base) = if on_rows { (&pt.columns, pt.rows.len()) } else { (&pt.rows, 0) };
        for (q, o) in others.iter().enumerate() {
            // A field without a source column isn't on the axis (the engine skips it too).
            let Some(j) = axis_map.get(base + q).copied().flatten() else { continue };
            let Some(e) = af.sort_scope.iter().find(|e| e.is_of(o)) else { break };
            let labels = c.fields.get(j).map(CField::item_labels).unwrap_or_default();
            match written_order(&labels, Some(o)).iter().position(|x| labels.get(*x).is_some_and(|l| same(l, &e.item))) {
                Some(pos) => refs.push((j.to_string(), pos)),
                None => {
                    refs.truncate(1);
                    break;
                }
            }
        }
    }
    let _ = write!(s, "<autoSortScope><pivotArea dataOnly=\"0\" outline=\"0\" fieldPosition=\"0\"><references count=\"{}\">", refs.len());
    for (field, x) in &refs {
        let _ = write!(s, "<reference field=\"{field}\" count=\"1\" selected=\"0\"><x v=\"{x}\"/></reference>");
    }
    s.push_str("</references></pivotArea></autoSortScope>");
}

fn write_page_fields(s: &mut String, c: &Cache, pages: &[(usize, &PivotFilter)]) {
    if pages.is_empty() {
        return;
    }
    let _ = write!(s, "<pageFields count=\"{}\">", pages.len());
    for (i, f) in pages {
        let _ = write!(s, "<pageField fld=\"{i}\"");
        if let Some(sel) = &f.selected
            && sel.len() == 1
            && let Some(one) = sel.first()
            && let Some(x) = c.fields.get(*i).and_then(|cf| cf.item_labels().iter().position(|l| same(l, one)))
        {
            let _ = write!(s, " item=\"{x}\"");
        }
        s.push_str(" hier=\"-1\"/>");
    }
    s.push_str("</pageFields>");
}

fn write_data_fields(
    s: &mut String,
    c: &Cache,
    vals: &[(usize, &PivotValue)],
    row_idx: &[usize],
    col_idx: &[usize],
    fmt_id: &dyn Fn(&NumFmt) -> Option<u32>,
) {
    if vals.is_empty() {
        return;
    }
    let _ = write!(s, "<dataFields count=\"{}\">", vals.len());
    let mut used: Vec<String> = Vec::new();
    for (i, v) in vals {
        let base = if v.name.trim().is_empty() {
            format!("{} of {}", func_caption(v.func), c.fields.get(*i).map(|f| f.name.as_str()).unwrap_or(""))
        } else {
            v.name.clone()
        };
        let mut n = base.clone();
        let mut j = 2;
        while used.iter().any(|u| same(u, &n)) {
            n = format!("{base}{j}");
            j += 1;
        }
        used.push(n.clone());
        let _ = write!(s, "<dataField name=\"{}\" fld=\"{i}\"", esc_attr(&n));
        if v.func != PivotFunc::Sum {
            let _ = write!(s, " subtotal=\"{}\"", func_name(v.func));
        }
        let base_field = row_idx.first().or(col_idx.first()).copied().unwrap_or(0);
        match v.show_as {
            PivotShowAs::Normal => s.push_str(" baseField=\"0\" baseItem=\"0\""),
            PivotShowAs::PercentOfGrandTotal => s.push_str(" showDataAs=\"percentOfTotal\" baseField=\"0\" baseItem=\"0\""),
            PivotShowAs::PercentOfColumnTotal => s.push_str(" showDataAs=\"percentOfCol\" baseField=\"0\" baseItem=\"0\""),
            PivotShowAs::PercentOfRowTotal => s.push_str(" showDataAs=\"percentOfRow\" baseField=\"0\" baseItem=\"0\""),
            PivotShowAs::RunningTotal => {
                let _ = write!(s, " showDataAs=\"runTotal\" baseField=\"{base_field}\" baseItem=\"0\"");
            }
            PivotShowAs::Rank => {
                let _ = write!(s, " baseField=\"{base_field}\" baseItem=\"0\"");
            }
        }
        if let Some(id) = v.number_format.as_ref().and_then(fmt_id) {
            let _ = write!(s, " numFmtId=\"{id}\"");
        }
        let mut ext = String::new();
        if v.show_as == PivotShowAs::Rank {
            let _ = write!(ext, "<ext uri=\"{EXT_X14_DATA_FIELD}\" xmlns:x14=\"{NS_X14}\"><x14:dataField pivotShowAs=\"rankDescending\"/></ext>");
        }
        if v.func == PivotFunc::DistinctCount {
            let _ = write!(ext, "<ext uri=\"{EXT_GC_DATA_FIELD}\" xmlns:gc=\"{NS_GC}\"><gc:summary func=\"distinctCount\"/></ext>");
        }
        if ext.is_empty() {
            s.push_str("/>");
        } else {
            let _ = write!(s, "><extLst>{ext}</extLst></dataField>");
        }
    }
    s.push_str("</dataFields>");
}

fn source_fields_and_rows(sh: &gridcraft_model::Sheet, r: RangeRef) -> (Vec<CField>, Vec<u32>) {
    let mut fields: Vec<CField> = Vec::new();
    // Lower-case names taken, and the next suffix for each header (linear for repeated headers).
    let mut taken = std::collections::HashSet::new();
    let mut next_suffix: HashMap<String, usize> = HashMap::new();
    for (k, c) in (r.start.col..=r.end.col).enumerate() {
        let mut h = header_text(&sh.value(CellRef::new(r.start.row, c)).scalar());
        if h.is_empty() {
            h = format!("Column{}", k + 1);
        }
        let mut n = h.clone();
        let mut i = next_suffix.get(&h.to_lowercase()).copied().unwrap_or(2);
        while taken.contains(&n.to_lowercase()) {
            n = format!("{h}{i}");
            i += 1;
        }
        next_suffix.insert(h.to_lowercase(), i);
        taken.insert(n.to_lowercase());
        fields.push(CField {
            name: n,
            col: Some(k as u32),
            stats: Stats::default(),
            items: vec![],
            index: HashMap::new(),
            itemized: false,
            group: None,
            formula: None,
        });
    }

    // Records (rows that aren't entirely blank), read once.
    let mut rows: Vec<u32> = Vec::new();
    if r.end.row > r.start.row {
        for row in r.start.row + 1..=r.end.row {
            let blank = (r.start.col..=r.end.col).all(|c| sh.value(CellRef::new(row, c)).scalar().is_empty());
            if !blank {
                rows.push(row);
            }
        }
    }
    for &row in &rows {
        for f in fields.iter_mut() {
            let c = r.start.col + f.col.unwrap_or(0);
            f.stats.add(&sh.value(CellRef::new(row, c)).scalar());
        }
    }
    (fields, rows)
}

/// `<rowFields>`/`<colFields>`: the axis's cache field indices, with Σ Values (`-2`) at `values_at`.
fn axis_fields_xml(s: &mut String, tag: &str, idx: &[usize], values_at: Option<usize>) {
    let n = idx.len() + usize::from(values_at.is_some());
    if n == 0 {
        return;
    }
    let _ = write!(s, "<{tag} count=\"{n}\">");
    for (j, i) in idx.iter().enumerate() {
        if values_at == Some(j) {
            s.push_str("<field x=\"-2\"/>");
        }
        let _ = write!(s, "<field x=\"{i}\"/>");
    }
    if values_at.is_some_and(|p| p >= idx.len()) {
        s.push_str("<field x=\"-2\"/>");
    }
    let _ = write!(s, "</{tag}>");
}

// ================================================================ reading
